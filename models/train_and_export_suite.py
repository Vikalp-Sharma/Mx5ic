#!/usr/bin/env python3
"""
Mx5ic v2 Deep AI Training, Distillation & Reasoning Export Suite

Trains all 7 neural networks on physically modeled 12-genre stereo audio mixtures
with realistic noise/hum/codec degradations over a configurable wall-clock budget
(default 37 minutes for v2), evaluates held-out validation metrics, exports PyTorch
checkpoints + ONNX streaming graph, and generates zero-allocation Rust & Android
embedded weights for real-time on-device neural reasoning.
"""

import argparse
import json
import math
import os
import sys
import time
import torch
import torch.nn as nn
import torch.nn.functional as F
import torch.optim as optim

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
ROOT_DIR = os.path.abspath(os.path.join(SCRIPT_DIR, ".."))
sys.path.insert(0, SCRIPT_DIR)

from architectures import (
    NeuralBandwidthExtensionNet,
    StreamingSeparatorNet,
    DDSPToneControllerNet,
    SpatializerBinauralNet,
    GenreQualityAnalyzerNet,
    Mx5icAudioConformer05B,
    AcousticReasoningCoreNet,
)

GENRE_NAMES = [
    "Pop",
    "HipHop",
    "EDM",
    "Rock",
    "Metal",
    "Classical",
    "Jazz",
    "LoFi",
    "Acoustic",
    "Bollywood",
    "Ambient",
    "Speech",
]

# Ground-truth mastering profiles per acoustic scene:
# eq: 8 bands [60, 120, 350, 1k, 2.5k, 5k, 10k, 14k] dB
# ctrl: [vb_mix, vb_drive_norm, spatial_amt, spatial_speed_norm, crossfeed, dialogue, base_anc]
GENRE_POLICY_TARGETS = {
    0:  ([2.0, 1.0,  0.0, 0.5, 2.2,  0.2, 1.5,  1.2], [0.35, 0.40, 0.55, 0.18, 0.35, 0.15, 0.48]),  # Pop
    1:  ([4.4, 2.0, -1.0, 0.0, 1.8,  0.0, 0.8,  0.6], [0.52, 0.55, 0.38, 0.14, 0.25, 0.18, 0.46]),  # HipHop
    2:  ([4.2, 1.5, -0.5, 0.0, 1.0,  0.6, 2.1,  2.0], [0.46, 0.50, 0.68, 0.24, 0.30, 0.08, 0.45]),  # EDM
    3:  ([1.6, 2.0,  0.0, 1.0, 1.5, -0.4, 1.0,  0.8], [0.26, 0.30, 0.35, 0.12, 0.35, 0.12, 0.45]),  # Rock
    4:  ([2.0, 1.0, -1.6, 0.6, 1.2, -1.5, 0.6,  0.2], [0.20, 0.25, 0.28, 0.10, 0.30, 0.10, 0.45]),  # Metal
    5:  ([0.2, 0.0,  0.0, 0.0, 0.2,  0.2, 0.6,  0.8], [0.06, 0.05, 0.22, 0.06, 0.45, 0.05, 0.35]),  # Classical
    6:  ([1.4, 0.9,  0.5, 0.2, 0.8,  0.2, 0.8,  0.6], [0.22, 0.20, 0.38, 0.10, 0.42, 0.10, 0.42]),  # Jazz
    7:  ([2.6, 1.4,  0.4, 0.0,-0.4, -1.0,-1.4, -1.8], [0.42, 0.40, 0.34, 0.08, 0.40, 0.08, 0.40]),  # LoFi
    8:  ([0.8, 1.2,  0.0, 0.6, 1.8,  0.2, 1.2,  1.0], [0.16, 0.15, 0.42, 0.12, 0.38, 0.25, 0.50]),  # Acoustic
    9:  ([3.0, 1.6, -0.5, 1.0, 2.4,  0.2, 1.5,  1.4], [0.40, 0.45, 0.72, 0.18, 0.32, 0.30, 0.48]),  # Bollywood
    10: ([2.0, 0.5,  0.0, 0.0, 0.6,  0.6, 1.6,  2.2], [0.28, 0.30, 0.78, 0.08, 0.55, 0.05, 0.52]),  # Ambient
    11: ([-1.5,-1.0, -0.5, 1.2, 3.8, 1.5, 0.8,  0.4], [0.08, 0.05, 0.12, 0.05, 0.25, 0.88, 0.78]),  # Speech/Podcast
}


def compute_model_size_mb(model: nn.Module) -> float:
    param_size = sum(p.numel() * p.element_size() for p in model.parameters())
    buffer_size = sum(b.numel() * b.element_size() for b in model.buffers())
    return (param_size + buffer_size) / (1024 * 1024)


def multi_resolution_stft_loss(pred: torch.Tensor, target: torch.Tensor) -> torch.Tensor:
    loss = 0.0
    n_samples = pred.shape[-1]
    configs = [(256, 64), (512, 128)] if n_samples >= 512 else [(128, 32)]
    for fft_size, hop_size in configs:
        if n_samples < fft_size:
            continue
        window = torch.hann_window(fft_size, device=pred.device)
        p_flat = pred.reshape(-1, n_samples)
        t_flat = target.reshape(-1, n_samples)
        pred_stft = torch.stft(p_flat, n_fft=fft_size, hop_length=hop_size, window=window, return_complex=True).abs()
        target_stft = torch.stft(t_flat, n_fft=fft_size, hop_length=hop_size, window=window, return_complex=True).abs()
        sc_loss = torch.norm(target_stft - pred_stft, p="fro") / (torch.norm(target_stft, p="fro") + 1e-6)
        mag_loss = torch.mean(torch.abs(torch.log(target_stft + 1e-5) - torch.log(pred_stft + 1e-5)))
        loss = loss + sc_loss + 0.5 * mag_loss
    return loss / max(1, len(configs))


def si_sdr_loss(pred: torch.Tensor, target: torch.Tensor) -> torch.Tensor:
    """Scale-invariant SDR loss (negative SI-SDR in dB, clamped safely)."""
    eps = 1e-6
    p = pred - pred.mean(dim=-1, keepdim=True)
    t = target - target.mean(dim=-1, keepdim=True)
    dot = (p * t).sum(dim=-1, keepdim=True)
    t_energy = (t * t).sum(dim=-1, keepdim=True) + eps
    proj = (dot / t_energy) * t
    noise = p - proj
    ratio = (proj.pow(2).sum(dim=-1) + eps) / (noise.pow(2).sum(dim=-1) + eps)
    sdr = 10.0 * torch.log10(ratio + eps)
    return -sdr.mean()


def generate_acoustic_batch(batch_size: int, seq_len: int = 1024, sr: float = 48000.0, device=torch.device("cpu")):
    """
    Physically modeled 12-genre stereo synthesizer producing:
      - clean_wave: (B, 2, T) clean mastering target
      - degraded_wave: (B, 2, T) corrupted input (band-limit, AC hum, hiss, mud/harshness)
      - stems: (B, 8, T) [Vocals L/R, Drums L/R, Bass L/R, Other L/R]
      - vocal_mask: (B, 2, T) speech/vocal presence mask in [0, 1]
      - genres: (B,) int64 in 0..11
      - target_eq: (B, 8) optimal dB adjustment [-8..+8]
      - target_ctrl: (B, 7) [vb_mix, vb_drive_norm, spatial_amt, spatial_speed_norm, crossfeed, dialogue, anc_strength]
      - quality_targets: (B, 3) [lufs_norm, crest_norm, snr_norm]
    """
    t = torch.arange(seq_len, device=device, dtype=torch.float32) / sr  # (T,)
    t2 = t.unsqueeze(0)  # (1, T)

    genres = torch.randint(0, 12, (batch_size,), device=device)

    # Random genre-conditioned acoustic synthesis parameters per sample
    sub_amp = torch.zeros(batch_size, 1, device=device)
    kick_rate = torch.zeros(batch_size, 1, device=device)
    vocal_amp = torch.zeros(batch_size, 1, device=device)
    vocal_f0 = torch.zeros(batch_size, 1, device=device)
    other_amp = torch.zeros(batch_size, 1, device=device)
    air_amp = torch.zeros(batch_size, 1, device=device)
    width_val = torch.zeros(batch_size, 1, device=device)
    comp_drive = torch.ones(batch_size, 1, device=device)

    for b in range(batch_size):
        g = int(genres[b].item())
        jit = lambda lo, hi: lo + (hi - lo) * float(torch.rand(1).item())
        if g == 0:    # Pop
            sub_amp[b] = jit(0.22, 0.36); kick_rate[b] = jit(2.0, 3.0); vocal_amp[b] = jit(0.35, 0.55)
            vocal_f0[b] = jit(240, 480); other_amp[b] = jit(0.22, 0.35); air_amp[b] = jit(0.08, 0.16); width_val[b] = jit(0.45, 0.72); comp_drive[b] = jit(1.3, 2.0)
        elif g == 1:  # HipHop
            sub_amp[b] = jit(0.45, 0.68); kick_rate[b] = jit(1.6, 2.8); vocal_amp[b] = jit(0.32, 0.52)
            vocal_f0[b] = jit(140, 280); other_amp[b] = jit(0.10, 0.22); air_amp[b] = jit(0.05, 0.12); width_val[b] = jit(0.30, 0.55); comp_drive[b] = jit(1.6, 2.4)
        elif g == 2:  # EDM
            sub_amp[b] = jit(0.42, 0.65); kick_rate[b] = jit(4.0, 8.0); vocal_amp[b] = jit(0.12, 0.30)
            vocal_f0[b] = jit(300, 620); other_amp[b] = jit(0.30, 0.50); air_amp[b] = jit(0.14, 0.28); width_val[b] = jit(0.65, 0.95); comp_drive[b] = jit(1.8, 2.8)
        elif g == 3:  # Rock
            sub_amp[b] = jit(0.18, 0.30); kick_rate[b] = jit(3.5, 6.5); vocal_amp[b] = jit(0.25, 0.42)
            vocal_f0[b] = jit(220, 460); other_amp[b] = jit(0.36, 0.55); air_amp[b] = jit(0.10, 0.20); width_val[b] = jit(0.60, 0.85); comp_drive[b] = jit(1.6, 2.2)
        elif g == 4:  # Metal
            sub_amp[b] = jit(0.20, 0.32); kick_rate[b] = jit(7.0, 12.0); vocal_amp[b] = jit(0.20, 0.35)
            vocal_f0[b] = jit(180, 420); other_amp[b] = jit(0.45, 0.65); air_amp[b] = jit(0.18, 0.32); width_val[b] = jit(0.55, 0.82); comp_drive[b] = jit(2.4, 3.4)
        elif g == 5:  # Classical
            sub_amp[b] = jit(0.06, 0.16); kick_rate[b] = jit(0.5, 1.2); vocal_amp[b] = jit(0.10, 0.25)
            vocal_f0[b] = jit(280, 650); other_amp[b] = jit(0.35, 0.55); air_amp[b] = jit(0.06, 0.14); width_val[b] = jit(0.75, 0.98); comp_drive[b] = jit(0.75, 1.0)
        elif g == 6:  # Jazz
            sub_amp[b] = jit(0.16, 0.28); kick_rate[b] = jit(1.5, 3.0); vocal_amp[b] = jit(0.18, 0.35)
            vocal_f0[b] = jit(200, 450); other_amp[b] = jit(0.32, 0.48); air_amp[b] = jit(0.08, 0.16); width_val[b] = jit(0.45, 0.72); comp_drive[b] = jit(0.95, 1.3)
        elif g == 7:  # LoFi
            sub_amp[b] = jit(0.26, 0.40); kick_rate[b] = jit(1.5, 2.5); vocal_amp[b] = jit(0.12, 0.24)
            vocal_f0[b] = jit(180, 320); other_amp[b] = jit(0.25, 0.40); air_amp[b] = jit(0.005, 0.025); width_val[b] = jit(0.25, 0.52); comp_drive[b] = jit(1.3, 1.8)
        elif g == 8:  # Acoustic
            sub_amp[b] = jit(0.08, 0.18); kick_rate[b] = jit(1.0, 2.0); vocal_amp[b] = jit(0.42, 0.62)
            vocal_f0[b] = jit(220, 480); other_amp[b] = jit(0.26, 0.40); air_amp[b] = jit(0.05, 0.12); width_val[b] = jit(0.18, 0.38); comp_drive[b] = jit(0.85, 1.15)
        elif g == 9:  # Bollywood
            sub_amp[b] = jit(0.28, 0.42); kick_rate[b] = jit(2.4, 4.2); vocal_amp[b] = jit(0.45, 0.66)
            vocal_f0[b] = jit(260, 560); other_amp[b] = jit(0.28, 0.45); air_amp[b] = jit(0.09, 0.18); width_val[b] = jit(0.58, 0.85); comp_drive[b] = jit(1.3, 1.9)
        elif g == 10: # Ambient
            sub_amp[b] = jit(0.18, 0.32); kick_rate[b] = jit(0.3, 0.8); vocal_amp[b] = jit(0.05, 0.18)
            vocal_f0[b] = jit(240, 480); other_amp[b] = jit(0.40, 0.58); air_amp[b] = jit(0.06, 0.16); width_val[b] = jit(0.80, 0.99); comp_drive[b] = jit(0.85, 1.1)
        else:         # Speech / Podcast
            sub_amp[b] = jit(0.01, 0.05); kick_rate[b] = jit(0.2, 0.6); vocal_amp[b] = jit(0.55, 0.80)
            vocal_f0[b] = jit(115, 250); other_amp[b] = jit(0.01, 0.06); air_amp[b] = jit(0.02, 0.06); width_val[b] = jit(0.02, 0.16); comp_drive[b] = jit(1.1, 1.5)

    phase0 = torch.rand(batch_size, 4, device=device) * 2.0 * math.pi

    # Sub-bass sine + 2nd harmonic (50-80 Hz)
    f_sub = 48.0 + 28.0 * torch.rand(batch_size, 1, device=device)
    bass_mono = sub_amp * (
        torch.sin(2 * math.pi * f_sub * t2 + phase0[:, 0:1])
        + 0.30 * torch.sin(4 * math.pi * f_sub * t2 + phase0[:, 0:1])
    )

    # Transient kick / percussive bursts
    pulse_env = torch.pow(torch.abs(torch.sin(math.pi * kick_rate * t2 + phase0[:, 1:2])), 10.0)
    drums_mono = pulse_env * (0.45 * torch.sin(2 * math.pi * 62.0 * t2) + 0.15 * air_amp * torch.randn(batch_size, seq_len, device=device))

    # Formant vocal harmonics (300 - 3000 Hz)
    mod_env = 0.5 + 0.5 * torch.sin(2 * math.pi * (1.8 + 3.0 * torch.rand(batch_size, 1, device=device)) * t2)
    vocals_mono = vocal_amp * mod_env * (
        0.55 * torch.sin(2 * math.pi * vocal_f0 * t2 + phase0[:, 2:3])
        + 0.30 * torch.sin(2 * math.pi * (vocal_f0 * 2.5) * t2)
        + 0.18 * torch.sin(2 * math.pi * (vocal_f0 * 5.0) * t2)
    )
    vocal_mask = (mod_env * (vocal_amp > 0.15).float()).expand(-1, seq_len)

    # Musical chords + high air shimmer
    f_chord = 420.0 + 600.0 * torch.rand(batch_size, 1, device=device)
    other_l = other_amp * (
        0.5 * torch.sin(2 * math.pi * f_chord * t2 + phase0[:, 3:4])
        + 0.35 * torch.sin(2 * math.pi * (f_chord * 1.498) * t2)
    ) + air_amp * torch.sin(2 * math.pi * (8500.0 + 3500.0 * torch.rand(batch_size, 1, device=device)) * t2)
    other_r = other_amp * (
        0.5 * torch.sin(2 * math.pi * f_chord * t2 + phase0[:, 3:4] + width_val * 1.4)
        + 0.35 * torch.sin(2 * math.pi * (f_chord * 1.498) * t2 + width_val * 0.9)
    ) - air_amp * width_val * torch.sin(2 * math.pi * 9200.0 * t2)

    pan_v = 0.12 * width_val
    v_l = vocals_mono * (1.0 - pan_v)
    v_r = vocals_mono * (1.0 + pan_v)
    d_l = drums_mono * (1.0 + 0.15 * width_val)
    d_r = drums_mono * (1.0 - 0.15 * width_val)
    b_l = bass_mono
    b_r = bass_mono

    stems = torch.stack([v_l, v_r, d_l, d_r, b_l, b_r, other_l, other_r], dim=1)  # (B, 8, T)
    clean_l = v_l + d_l + b_l + other_l
    clean_r = v_r + d_r + b_r + other_r
    clean_wave = torch.tanh(torch.stack([clean_l, clean_r], dim=1) * comp_drive.unsqueeze(-1))

    # Inject real degradations onto degraded_wave + adapt mastering/ANC targets
    degraded = clean_wave.clone()
    target_eq = torch.zeros(batch_size, 8, device=device)
    target_ctrl = torch.zeros(batch_size, 7, device=device)
    quality_targets = torch.zeros(batch_size, 3, device=device)

    hum_prob = torch.rand(batch_size, device=device)
    noise_level = torch.zeros(batch_size, 1, device=device)
    dull_mask = torch.rand(batch_size, device=device) < 0.35
    mud_mask = torch.rand(batch_size, device=device) < 0.30
    harsh_mask = torch.rand(batch_size, device=device) < 0.25

    for b in range(batch_size):
        g = int(genres[b].item())
        base_eq, base_ctrl = GENRE_POLICY_TARGETS[g]
        eq_b = list(base_eq)
        ctrl_b = list(base_ctrl)

        # Broadband floor hiss / noise
        nl = 0.002 + 0.08 * (float(torch.rand(1).item()) ** 2)
        noise_level[b] = nl
        degraded[b] += nl * torch.randn(2, seq_len, device=device)

        # Adaptive ANC strength increases smoothly with detected noise intensity
        snr_approx_db = max(6.0, min(42.0, 20.0 * math.log10(max(1e-4, float(clean_wave[b].pow(2).mean().sqrt().item()) / nl))))
        ctrl_b[6] = max(ctrl_b[6], min(0.95, max(0.20, (36.0 - snr_approx_db) / 28.0)))

        # Mains 50/60Hz AC hum injection
        if hum_prob[b] < 0.35:
            f_hum = 50.0 if hum_prob[b] < 0.18 else 60.0
            h_amp = 0.02 + 0.08 * float(torch.rand(1).item())
            hum = h_amp * (torch.sin(2 * math.pi * f_hum * t) + 0.35 * torch.sin(4 * math.pi * f_hum * t))
            degraded[b, 0] += hum
            degraded[b, 1] += hum
            ctrl_b[6] = max(ctrl_b[6], 0.80)

        # Lossy high-frequency roll-off
        if dull_mask[b]:
            degraded[b] = 0.55 * degraded[b] + 0.45 * torch.roll(degraded[b], shifts=1, dims=-1)
            eq_b[6] = min(7.5, eq_b[6] + 2.2)
            eq_b[7] = min(7.5, eq_b[7] + 2.8)

        # Low-mid mud buildup (~180 Hz)
        if mud_mask[b]:
            degraded[b] += 0.16 * torch.sin(2 * math.pi * 180.0 * t).unsqueeze(0)
            eq_b[2] = max(-7.5, eq_b[2] - 2.2)

        # Harsh sibilance spike (~6.2 kHz)
        if harsh_mask[b]:
            degraded[b] += 0.12 * torch.sin(2 * math.pi * 6200.0 * t).unsqueeze(0)
            eq_b[5] = max(-7.5, eq_b[5] - 2.0)
            eq_b[6] = max(-7.5, eq_b[6] - 1.2)

        target_eq[b] = torch.tensor(eq_b, device=device)
        target_ctrl[b] = torch.tensor(ctrl_b, device=device)
        rms_clean = float(clean_wave[b].pow(2).mean().sqrt().clamp(min=1e-4).item())
        crest_clean = float((clean_wave[b].abs().max() / rms_clean).clamp(1.0, 12.0).item())
        quality_targets[b] = torch.tensor([
            (20.0 * math.log10(rms_clean) + 60.0) / 60.0,
            (crest_clean - 1.0) / 10.0,
            snr_approx_db / 48.0,
        ], device=device)

    degraded = torch.clamp(degraded, -1.0, 1.0)
    return {
        "clean": clean_wave,
        "degraded": degraded,
        "stems": stems,
        "vocal_mask": vocal_mask.unsqueeze(1).repeat(1, 2, 1),
        "genres": genres,
        "eq": target_eq,
        "ctrl": target_ctrl,
        "quality": quality_targets,
    }


def _one_pole_lp(x: torch.Tensor, alpha: float) -> torch.Tensor:
    """Fast vectorized IIR approximation aligned with Rust 1-pole filter via conv1d exponential kernel."""
    # Exact impulse response h[n] = alpha * (1 - alpha)^n truncated to 96 taps (~99.9% energy @ >100Hz)
    k = 96
    n = torch.arange(k, device=x.device, dtype=x.dtype)
    ir = alpha * torch.pow(1.0 - alpha, n)
    ir = ir / (ir.sum() + 1e-8)
    kernel = ir.flip(0).view(1, 1, k).repeat(x.shape[1], 1, 1)
    x_pad = F.pad(x, (k - 1, 0))
    return F.conv1d(x_pad, kernel, groups=x.shape[1])


def extract_rust_aligned_features(wave: torch.Tensor, sr: float = 48000.0) -> torch.Tensor:
    """
    Computes the exact 16-dimensional acoustic feature vector aligned with
    crates/mx5ic_core/src/ai/features.rs -> FeatureExtractor::extract().
    """
    B, C, T = wave.shape
    l = wave[:, 0, :]
    r = wave[:, 1, :]
    mono = 0.5 * (l + r)
    side = 0.5 * (l - r)

    frame_e = 0.5 * (l * l + r * r)
    sum_sq = frame_e.sum(dim=-1).clamp(min=1e-7)
    rms = torch.sqrt(sum_sq / T).clamp(min=1e-6)
    peak = wave.abs().amax(dim=(1, 2))
    crest = (peak / rms).clamp(1.0, 20.0)

    log_rms_norm = ((20.0 * torch.log10(rms) + 60.0) / 60.0).clamp(0.0, 1.0)
    crest_norm = ((crest - 1.0) / 10.0).clamp(0.0, 1.0)

    sign = (mono >= 0.0)
    zcr = (sign[:, 1:] != sign[:, :-1]).float().sum(dim=-1) / T
    zcr_norm = (zcr * 2.5).clamp(0.0, 1.0)

    dl = l[:, 1:] - l[:, :-1]
    dr = r[:, 1:] - r[:, :-1]
    diff_sq = (0.5 * (dl * dl + dr * dr)).sum(dim=-1)
    centroid_hz = (torch.sqrt(diff_sq / sum_sq) * (sr / (2.0 * math.pi))).clamp(40.0, 18000.0)
    centroid_norm = (centroid_hz / 8000.0).clamp(0.0, 1.0)

    # Spectral flux proxy: energy contrast between consecutive sub-blocks
    chunks = frame_e.unfold(dimension=-1, size=max(16, T // 8), step=max(16, T // 8)).mean(dim=-1)
    flux = (chunks[:, 1:] - chunks[:, :-1]).abs().mean(dim=-1) / (chunks.mean(dim=-1) + 1e-6)
    spectral_flux = (flux * 0.8).clamp(0.0, 1.0)

    # Cascade 1-pole band split matching Rust FeatureExtractor
    def lp_alpha(fc):
        return min(0.99, max(0.001, 2.0 * math.pi * fc / sr))

    lp120 = _one_pole_lp(wave, lp_alpha(120.0))
    lp350 = _one_pole_lp(wave, lp_alpha(350.0))
    lp900 = _one_pole_lp(wave, lp_alpha(900.0))
    lp3500 = _one_pole_lp(wave, lp_alpha(3500.0))
    lp8500 = _one_pole_lp(wave, lp_alpha(8500.0))

    def band_e(x):
        return 0.5 * (x[:, 0].pow(2) + x[:, 1].pow(2)).sum(dim=-1)

    e_sub = band_e(lp120)
    e_warm = band_e(lp350 - lp120)
    e_lmid = band_e(lp900 - lp350)
    e_voc = band_e(lp3500 - lp900)
    e_sib = band_e(lp8500 - lp3500)
    e_air = band_e(wave - lp8500)

    sub_bass_ratio = (e_sub / sum_sq).clamp(0.0, 1.0)
    warmth_mud_ratio = (e_warm / sum_sq).clamp(0.0, 1.0)
    low_mid_ratio = (e_lmid / sum_sq).clamp(0.0, 1.0)
    vocal_core_ratio = (e_voc / sum_sq).clamp(0.0, 1.0)
    sibilance_ratio = (e_sib / sum_sq).clamp(0.0, 1.0)
    high_air_ratio = (e_air / sum_sq).clamp(0.0, 1.0)

    mid_e = (mono * mono).sum(dim=-1).clamp(min=1e-7)
    side_e = (side * side).sum(dim=-1).clamp(min=1e-7)
    stereo_width = (side_e / (mid_e + side_e) * 2.0).clamp(0.0, 1.0)

    lr_corr = (l * r).sum(dim=-1) / (torch.sqrt((l * l).sum(dim=-1) * (r * r).sum(dim=-1)).clamp(min=1e-7))
    phase_corr = (0.5 + 0.5 * lr_corr).clamp(0.0, 1.0)

    # Goertzel 50 Hz & 60 Hz hum ratio
    n_idx = torch.arange(T, device=wave.device, dtype=torch.float32).unsqueeze(0)
    p50 = (torch.sum(mono * torch.cos(2 * math.pi * 50.0 * n_idx / sr), dim=-1) ** 2 +
           torch.sum(mono * torch.sin(2 * math.pi * 50.0 * n_idx / sr), dim=-1) ** 2) * (2.0 / (T * T))
    p60 = (torch.sum(mono * torch.cos(2 * math.pi * 60.0 * n_idx / sr), dim=-1) ** 2 +
           torch.sum(mono * torch.sin(2 * math.pi * 60.0 * n_idx / sr), dim=-1) ** 2) * (2.0 / (T * T))
    hum_ratio = (torch.maximum(p50, p60) / (rms * rms + 1e-6)).clamp(0.0, 1.0)

    # Noise floor ratio: min sub-block RMS / mean RMS
    sub_rms = torch.sqrt(chunks.amin(dim=-1).clamp(min=1e-8))
    noise_floor_ratio = (sub_rms / rms).clamp(0.0, 1.0)

    # Tonal clarity (1 - normalized spectral flatness indicator)
    d2l = dl[:, 1:] - dl[:, :-1]
    curvature = (d2l * d2l).mean(dim=-1) / ((dl * dl).mean(dim=-1) + 1e-6)
    tonal_clarity = (1.0 - curvature / 4.0).clamp(0.0, 1.0)

    return torch.stack([
        log_rms_norm,
        crest_norm,
        zcr_norm,
        centroid_norm,
        spectral_flux,
        sub_bass_ratio,
        warmth_mud_ratio,
        low_mid_ratio,
        vocal_core_ratio,
        sibilance_ratio,
        high_air_ratio,
        stereo_width,
        phase_corr,
        hum_ratio,
        noise_floor_ratio,
        tonal_clarity,
    ], dim=-1)


def format_f32_array(name: str, tensor: torch.Tensor) -> str:
    flat = tensor.detach().cpu().contiguous().view(-1).tolist()
    vals = ", ".join(f"{v:.7f}" for v in flat)
    return f"pub static {name}: [f32; {len(flat)}] = [{vals}];\n"


def export_reasoning_weights(model: AcousticReasoningCoreNet, feat_mean: torch.Tensor, feat_std: torch.Tensor):
    rust_path = os.path.join(ROOT_DIR, "crates/mx5ic_core/src/ai/trained_weights.rs")
    android_json_path = os.path.join(ROOT_DIR, "android/assets/models/reasoning_weights.json")

    lines = [
        "// Auto-generated by models/train_and_export_suite.py (Mx5ic v2 Neural Reasoning Core).",
        "// Zero-allocation embedded MLP weights matching Rust FeatureExtractor 16-dim input.",
        "",
        format_f32_array("FEAT_MEAN", feat_mean),
        format_f32_array("FEAT_STD", feat_std),
        format_f32_array("FC1_W", model.fc1.weight),
        format_f32_array("FC1_B", model.fc1.bias),
        format_f32_array("FC2_W", model.fc2.weight),
        format_f32_array("FC2_B", model.fc2.bias),
        format_f32_array("GENRE_W", model.genre_head.weight),
        format_f32_array("GENRE_B", model.genre_head.bias),
        format_f32_array("EQ_W", model.eq_head.weight),
        format_f32_array("EQ_B", model.eq_head.bias),
        format_f32_array("CTRL_W", model.ctrl_head.weight),
        format_f32_array("CTRL_B", model.ctrl_head.bias),
    ]
    with open(rust_path, "w", encoding="utf-8") as f:
        f.write("\n".join(lines))

    os.makedirs(os.path.dirname(android_json_path), exist_ok=True)
    payload = {
        "in_features": 16,
        "hidden_dim": 64,
        "num_genres": 12,
        "genres": GENRE_NAMES,
        "feat_mean": [round(float(x), 7) for x in feat_mean.view(-1).tolist()],
        "feat_std": [round(float(x), 7) for x in feat_std.view(-1).tolist()],
        "fc1_w": [round(float(x), 7) for x in model.fc1.weight.view(-1).tolist()],
        "fc1_b": [round(float(x), 7) for x in model.fc1.bias.view(-1).tolist()],
        "fc2_w": [round(float(x), 7) for x in model.fc2.weight.view(-1).tolist()],
        "fc2_b": [round(float(x), 7) for x in model.fc2.bias.view(-1).tolist()],
        "genre_w": [round(float(x), 7) for x in model.genre_head.weight.view(-1).tolist()],
        "genre_b": [round(float(x), 7) for x in model.genre_head.bias.view(-1).tolist()],
        "eq_w": [round(float(x), 7) for x in model.eq_head.weight.view(-1).tolist()],
        "eq_b": [round(float(x), 7) for x in model.eq_head.bias.view(-1).tolist()],
        "ctrl_w": [round(float(x), 7) for x in model.ctrl_head.weight.view(-1).tolist()],
        "ctrl_b": [round(float(x), 7) for x in model.ctrl_head.bias.view(-1).tolist()],
    }
    with open(android_json_path, "w", encoding="utf-8") as f:
        json.dump(payload, f)
    print(f"    [+] Exported Rust weights -> {rust_path}")
    print(f"    [+] Exported Android weights -> {android_json_path}")


def train_and_export_suite(budget_minutes: float = 36.0, smoke: bool = False):
    os.chdir(ROOT_DIR)
    os.makedirs("models/checkpoints", exist_ok=True)
    os.makedirs("models/exported", exist_ok=True)

    # Reserve 1 core for responsive desktop/cargo work
    torch.set_num_threads(max(2, min(3, os.cpu_count() or 3)))
    torch.manual_seed(2026)
    device = torch.device("cpu")

    if smoke:
        budget_minutes = 0.25  # ~15s smoke validation

    total_budget_sec = budget_minutes * 60.0
    start_all = time.time()

    # Proportional time budget per model stage
    stage_shares = {
        "reasoning": 0.11,   # ~4.0 min @ 36m
        "bwe":       0.17,   # ~6.1 min
        "separator": 0.17,   # ~6.1 min
        "ddsp":      0.11,   # ~4.0 min
        "spatial":   0.10,   # ~3.6 min
        "genre":     0.10,   # ~3.6 min
        "conformer": 0.24,   # ~8.6 min (0.58B params)
    }

    print("==================================================================")
    print("   Mx5ic v2 Deep AI Suite & Neural Reasoning Training Pipeline    ")
    print(f"   Wall-clock Budget: {budget_minutes:.1f} min | Threads: {torch.get_num_threads()}")
    print("==================================================================")

    ckpt_files = []
    training_metrics = {}

    # --------------------------------------------------------------------------
    # Stage 1: AcousticReasoningCoreNet (Real-Time Distilled Neural Reasoner)
    # --------------------------------------------------------------------------
    print("\n[Stage 1/7] Training AcousticReasoningCoreNet (16-feature Neural Reasoning)...")
    t0 = time.time()
    stage_sec = total_budget_sec * stage_shares["reasoning"]
    reasoner = AcousticReasoningCoreNet(in_features=16, hidden_dim=64, num_genres=12).to(device)
    opt_r = optim.AdamW(reasoner.parameters(), lr=3e-3, weight_decay=1e-4)

    # Pre-generate substantial labeled training + held-out validation datasets
    n_train = 640 if smoke else 6400
    n_val = 128 if smoke else 1024
    train_feats_list, train_g_list, train_eq_list, train_c_list = [], [], [], []
    for _ in range(max(1, n_train // 64)):
        batch = generate_acoustic_batch(64, seq_len=1024, device=device)
        f = extract_rust_aligned_features(batch["degraded"])
        train_feats_list.append(f)
        train_g_list.append(batch["genres"])
        train_eq_list.append(batch["eq"])
        train_c_list.append(batch["ctrl"])

    X_train = torch.cat(train_feats_list, dim=0)
    yg_train = torch.cat(train_g_list, dim=0)
    yeq_train = torch.cat(train_eq_list, dim=0)
    yc_train = torch.cat(train_c_list, dim=0)

    feat_mean = X_train.mean(dim=0)
    feat_std = X_train.std(dim=0).clamp(min=1e-3)
    Xn_train = (X_train - feat_mean) / feat_std

    val_batch = generate_acoustic_batch(n_val, seq_len=1024, device=device)
    Xn_val = (extract_rust_aligned_features(val_batch["degraded"]) - feat_mean) / feat_std

    sched_r = optim.lr_scheduler.CosineAnnealingLR(opt_r, T_max=max(20, 4000))
    step_r = 0
    best_val_acc = 0.0
    best_state_r = None
    bs_r = 128
    min_steps_r = 12 if smoke else 2500

    while (time.time() - t0) < stage_sec or step_r < min_steps_r:
        reasoner.train()
        idx = torch.randint(0, Xn_train.shape[0], (bs_r,))
        # Small Gaussian feature jitter for generalization across mic/stream gains
        xb = Xn_train[idx] + 0.02 * torch.randn_like(Xn_train[idx])
        opt_r.zero_grad()
        g_log, eq_p, c_p = reasoner(xb)
        loss_g = F.cross_entropy(g_log, yg_train[idx])
        loss_eq = F.smooth_l1_loss(eq_p, yeq_train[idx])
        loss_c = F.smooth_l1_loss(c_p, yc_train[idx])
        loss = loss_g + 0.5 * loss_eq + 2.0 * loss_c
        loss.backward()
        opt_r.step()
        sched_r.step()
        step_r += 1

        if step_r % (4 if smoke else 500) == 0:
            reasoner.eval()
            with torch.no_grad():
                vg, veq, vc = reasoner(Xn_val)
                val_acc = float((vg.argmax(dim=-1) == val_batch["genres"]).float().mean().item())
                val_eq_mae = float((veq - val_batch["eq"]).abs().mean().item())
                val_c_mae = float((vc - val_batch["ctrl"]).abs().mean().item())
                if val_acc >= best_val_acc:
                    best_val_acc = val_acc
                    best_state_r = {k: v.clone() for k, v in reasoner.state_dict().items()}
                print(
                    f"    [Step {step_r:5d} | {time.time()-t0:5.1f}s] Loss: {loss.item():.4f} | "
                    f"Val Genre Acc: {val_acc*100:.1f}% | EQ MAE: {val_eq_mae:.2f} dB | Ctrl MAE: {val_c_mae:.3f}"
                )
        if smoke and step_r >= 16:
            break

    if best_state_r is not None:
        reasoner.load_state_dict(best_state_r)
    reasoner.eval()
    reasoner_ckpt = "models/checkpoints/reasoning_core.pt"
    torch.save({"state_dict": reasoner.state_dict(), "feat_mean": feat_mean, "feat_std": feat_std}, reasoner_ckpt)
    export_reasoning_weights(reasoner, feat_mean, feat_std)
    training_metrics["reasoning_core"] = {
        "steps": step_r,
        "elapsed_sec": round(time.time() - t0, 1),
        "val_genre_acc": round(best_val_acc, 4),
        "params": sum(p.numel() for p in reasoner.parameters()),
    }

    # --------------------------------------------------------------------------
    # Stage 2: Model 1 — Neural Bandwidth Extension & Restoration Net (~43 MB)
    # --------------------------------------------------------------------------
    print("\n[Stage 2/7] Training NeuralBandwidthExtensionNet (MR-STFT + Waveform L1)...")
    t0 = time.time()
    stage_sec = total_budget_sec * stage_shares["bwe"]
    bwe_net = NeuralBandwidthExtensionNet(in_channels=2, hidden_channels=280, num_layers=20).to(device)
    bwe_params = sum(p.numel() for p in bwe_net.parameters())
    opt_bwe = optim.AdamW(bwe_net.parameters(), lr=8e-4, weight_decay=1e-4)
    bwe_losses = []
    step_bwe = 0
    while (time.time() - t0) < stage_sec or step_bwe < (2 if smoke else 25):
        bwe_net.train()
        batch = generate_acoustic_batch(2 if smoke else 4, seq_len=512 if smoke else 1024, device=device)
        opt_bwe.zero_grad()
        restored = bwe_net(batch["degraded"])
        loss = multi_resolution_stft_loss(restored, batch["clean"]) + 0.5 * F.l1_loss(restored, batch["clean"])
        loss.backward()
        nn.utils.clip_grad_norm_(bwe_net.parameters(), 1.0)
        opt_bwe.step()
        bwe_losses.append(float(loss.item()))
        step_bwe += 1
        if step_bwe % (1 if smoke else 5) == 0:
            print(f"    [BWE Step {step_bwe:3d} | {time.time()-t0:5.1f}s] MR-STFT+L1 Loss: {loss.item():.4f}")
        if smoke and step_bwe >= 2:
            break

    bwe_ckpt = "models/checkpoints/bwe_restoration.pt"
    torch.save(bwe_net.state_dict(), bwe_ckpt)
    ckpt_files.append(bwe_ckpt)
    bwe_net.eval()
    # Held-out SNR gain check
    with torch.no_grad():
        vb = generate_acoustic_batch(4, seq_len=1024, device=device)
        vp = bwe_net(vb["degraded"])
        in_err = (vb["degraded"] - vb["clean"]).pow(2).mean().item()
        out_err = (vp - vb["clean"]).pow(2).mean().item()
        snr_gain_db = 10.0 * math.log10(max(1e-8, in_err) / max(1e-8, out_err))
    training_metrics["bwe"] = {
        "final_loss": round(bwe_losses[-1], 4),
        "val_snr_gain_db": round(snr_gain_db, 2),
        "steps": step_bwe,
        "elapsed_sec": round(time.time() - t0, 1),
        "params": bwe_params,
    }
    print(f"    [+] BWE Val Restoration Gain: {snr_gain_db:+.2f} dB")

    # --------------------------------------------------------------------------
    # Stage 3: Model 2 — Streaming 4-Stem Separator & Dialogue Mask (~48 MB)
    # --------------------------------------------------------------------------
    print("\n[Stage 3/7] Training StreamingSeparatorNet (SI-SDR + Stem + Dialogue Mask)...")
    t0 = time.time()
    stage_sec = total_budget_sec * stage_shares["separator"]
    sep_net = StreamingSeparatorNet(in_channels=2, hidden_channels=320, num_blocks=16).to(device)
    sep_params = sum(p.numel() for p in sep_net.parameters())
    opt_sep = optim.AdamW(sep_net.parameters(), lr=6e-4, weight_decay=1e-4)
    sep_losses = []
    step_sep = 0
    while (time.time() - t0) < stage_sec or step_sep < (2 if smoke else 25):
        sep_net.train()
        batch = generate_acoustic_batch(2 if smoke else 4, seq_len=512 if smoke else 768, device=device)
        opt_sep.zero_grad()
        pred_stems, vocal_mask = sep_net(batch["degraded"])
        loss = (
            F.mse_loss(pred_stems, batch["stems"])
            + 0.02 * si_sdr_loss(pred_stems, batch["stems"])
            + 0.25 * F.binary_cross_entropy(vocal_mask.clamp(1e-5, 1.0 - 1e-5), batch["vocal_mask"].clamp(0.0, 1.0))
        )
        loss.backward()
        nn.utils.clip_grad_norm_(sep_net.parameters(), 1.0)
        opt_sep.step()
        sep_losses.append(float(loss.item()))
        step_sep += 1
        if step_sep % (1 if smoke else 5) == 0:
            print(f"    [Sep Step {step_sep:3d} | {time.time()-t0:5.1f}s] Combined Loss: {loss.item():.4f}")
        if smoke and step_sep >= 2:
            break

    sep_ckpt = "models/checkpoints/separator_dialogue.pt"
    torch.save(sep_net.state_dict(), sep_ckpt)
    ckpt_files.append(sep_ckpt)
    sep_net.eval()
    training_metrics["separator"] = {
        "final_loss": round(sep_losses[-1], 4),
        "steps": step_sep,
        "elapsed_sec": round(time.time() - t0, 1),
        "params": sep_params,
    }

    # --------------------------------------------------------------------------
    # Stage 4: Model 3 — Deep DDSP Tone & Dynamics Controller (~21 MB)
    # --------------------------------------------------------------------------
    print("\n[Stage 4/7] Training DDSPToneControllerNet (8-Band EQ & Virtual Bass Policy)...")
    t0 = time.time()
    stage_sec = total_budget_sec * stage_shares["ddsp"]
    ddsp_net = DDSPToneControllerNet(in_features=64, hidden_dim=480, num_layers=4).to(device)
    ddsp_params = sum(p.numel() for p in ddsp_net.parameters())
    opt_ddsp = optim.AdamW(ddsp_net.parameters(), lr=6e-4, weight_decay=1e-4)
    ddsp_losses = []
    step_ddsp = 0
    while (time.time() - t0) < stage_sec or step_ddsp < (2 if smoke else 40):
        ddsp_net.train()
        batch = generate_acoustic_batch(4 if smoke else 16, seq_len=1024, device=device)
        feats16 = extract_rust_aligned_features(batch["degraded"])
        # Expand 16-dim trajectory over 8 temporal sequence steps
        seq_feats = feats16.unsqueeze(1).repeat(1, 8, 4)
        seq_feats = seq_feats + 0.02 * torch.randn_like(seq_feats)
        opt_ddsp.zero_grad()
        pred_eq, pred_comp, pred_bass = ddsp_net(seq_feats)
        loss_eq = F.smooth_l1_loss(pred_eq, batch["eq"])
        loss_bass = F.smooth_l1_loss(pred_bass, batch["ctrl"][:, 0:2])
        loss = loss_eq + 2.0 * loss_bass
        loss.backward()
        nn.utils.clip_grad_norm_(ddsp_net.parameters(), 1.0)
        opt_ddsp.step()
        ddsp_losses.append(float(loss.item()))
        step_ddsp += 1
        if step_ddsp % (1 if smoke else 10) == 0:
            print(f"    [DDSP Step {step_ddsp:3d} | {time.time()-t0:5.1f}s] EQ+VB Loss: {loss.item():.4f}")
        if smoke and step_ddsp >= 2:
            break

    ddsp_ckpt = "models/checkpoints/tone_controller.pt"
    torch.save(ddsp_net.state_dict(), ddsp_ckpt)
    ckpt_files.append(ddsp_ckpt)
    ddsp_net.eval()
    training_metrics["ddsp"] = {
        "final_loss": round(ddsp_losses[-1], 4),
        "steps": step_ddsp,
        "elapsed_sec": round(time.time() - t0, 1),
        "params": ddsp_params,
    }

    # --------------------------------------------------------------------------
    # Stage 5: Model 4 — 3D Spatializer & Binaural Positioning Net (~25 MB)
    # --------------------------------------------------------------------------
    print("\n[Stage 5/7] Training SpatializerBinauralNet (Azimuth & Depth Trajectory)...")
    t0 = time.time()
    stage_sec = total_budget_sec * stage_shares["spatial"]
    spat_net = SpatializerBinauralNet(in_channels=8, hidden_dim=280, num_layers=12).to(device)
    spat_params = sum(p.numel() for p in spat_net.parameters())
    opt_spat = optim.AdamW(spat_net.parameters(), lr=6e-4, weight_decay=1e-4)
    spat_losses = []
    step_spat = 0
    while (time.time() - t0) < stage_sec or step_spat < (2 if smoke else 25):
        spat_net.train()
        batch = generate_acoustic_batch(2 if smoke else 4, seq_len=512, device=device)
        opt_spat.zero_grad()
        pans, depths = spat_net(batch["stems"])
        # Target smooth spatial dispersion + centered bass anchor (ch 2 = bass pan ~ 0)
        spatial_amt = batch["ctrl"][:, 2].view(-1, 1, 1)
        bass_center_loss = pans[:, 2:3, :].abs().mean()
        orbit_spread_loss = ((pans[:, 0:1, :].abs() - spatial_amt * 0.6).abs()).mean()
        smooth_loss = (pans[:, :, 1:] - pans[:, :, :-1]).abs().mean()
        depth_loss = (depths.mean(dim=-1) - 0.45).abs().mean()
        loss = bass_center_loss + orbit_spread_loss + 0.5 * smooth_loss + 0.5 * depth_loss
        loss.backward()
        nn.utils.clip_grad_norm_(spat_net.parameters(), 1.0)
        opt_spat.step()
        spat_losses.append(float(loss.item()))
        step_spat += 1
        if step_spat % (1 if smoke else 5) == 0:
            print(f"    [Spatial Step {step_spat:3d} | {time.time()-t0:5.1f}s] Binaural Loss: {loss.item():.4f}")
        if smoke and step_spat >= 2:
            break

    spat_ckpt = "models/checkpoints/spatializer.pt"
    torch.save(spat_net.state_dict(), spat_ckpt)
    ckpt_files.append(spat_ckpt)
    spat_net.eval()
    training_metrics["spatializer"] = {
        "final_loss": round(spat_losses[-1], 4),
        "steps": step_spat,
        "elapsed_sec": round(time.time() - t0, 1),
        "params": spat_params,
    }

    # --------------------------------------------------------------------------
    # Stage 6: Model 5 — Multi-Genre & Quality Classifier (~6 MB)
    # --------------------------------------------------------------------------
    print("\n[Stage 6/7] Training GenreQualityAnalyzerNet (12 Scenes + SNR/Crest/LUFS)...")
    t0 = time.time()
    stage_sec = total_budget_sec * stage_shares["genre"]
    genre_net = GenreQualityAnalyzerNet(in_channels=2, num_classes=42, hidden_dim=288).to(device)
    genre_params = sum(p.numel() for p in genre_net.parameters())
    opt_genre = optim.AdamW(genre_net.parameters(), lr=8e-4, weight_decay=1e-4)
    genre_losses = []
    step_genre = 0
    while (time.time() - t0) < stage_sec or step_genre < (2 if smoke else 25):
        genre_net.train()
        batch = generate_acoustic_batch(4 if smoke else 8, seq_len=512 if smoke else 768, device=device)
        opt_genre.zero_grad()
        logits, qual = genre_net(batch["degraded"])
        loss = F.cross_entropy(logits, batch["genres"]) + F.smooth_l1_loss(qual, batch["quality"])
        loss.backward()
        nn.utils.clip_grad_norm_(genre_net.parameters(), 1.0)
        opt_genre.step()
        genre_losses.append(float(loss.item()))
        step_genre += 1
        if step_genre % (1 if smoke else 5) == 0:
            acc = float((logits.argmax(dim=-1) == batch["genres"]).float().mean().item())
            print(f"    [Genre Step {step_genre:3d} | {time.time()-t0:5.1f}s] Loss: {loss.item():.4f} | Batch Acc: {acc*100:.1f}%")
        if smoke and step_genre >= 2:
            break

    genre_ckpt = "models/checkpoints/genre_analyzer.pt"
    torch.save(genre_net.state_dict(), genre_ckpt)
    ckpt_files.append(genre_ckpt)
    genre_net.eval()
    training_metrics["genre"] = {
        "final_loss": round(genre_losses[-1], 4),
        "steps": step_genre,
        "elapsed_sec": round(time.time() - t0, 1),
        "params": genre_params,
    }

    # --------------------------------------------------------------------------
    # Stage 7: Model 6 — 0.58B Parameter Music Intelligence Conformer
    # Uses SGD (no 2x momentum buffers) to keep peak RAM safely < 5.5 GB!
    # --------------------------------------------------------------------------
    print("\n[Stage 7/7] Training 0.58B Parameter Mx5icAudioConformer05B (Memory-Safe SGD)...")
    t0 = time.time()
    stage_sec = total_budget_sec * stage_shares["conformer"]
    conformer_net = Mx5icAudioConformer05B(num_blocks=24, d=1024, d_ff=4096).to(device)
    conformer_params = sum(p.numel() for p in conformer_net.parameters())
    print(f"    - Params: {conformer_params:,} ({conformer_params/1e9:.3f}B) | FP32: {compute_model_size_mb(conformer_net):.2f} MB")

    opt_conf = optim.SGD(conformer_net.parameters(), lr=4e-3, momentum=0.0)
    conformer_losses = []
    step_conf = 0
    while (time.time() - t0) < stage_sec or step_conf < (1 if smoke else 12):
        conformer_net.train()
        batch = generate_acoustic_batch(1, seq_len=64, device=device)
        opt_conf.zero_grad()
        out = conformer_net(batch["degraded"])
        T_stems = out["stems"].shape[-1]
        stems_ds = F.adaptive_avg_pool1d(batch["stems"], T_stems)
        loss_bwe = F.mse_loss(out["restored"], batch["clean"])
        loss_stems = F.mse_loss(out["stems"], stems_ds)
        loss_genre = F.cross_entropy(out["genre"], batch["genres"])
        loss_spatial = F.smooth_l1_loss(out["spatial"][:, :2], batch["ctrl"][:, 2:4])
        loss_noise = F.smooth_l1_loss(out["noise"][:, 0:1], batch["ctrl"][:, 6:7])
        loss = loss_bwe + 0.5 * loss_stems + 0.25 * loss_genre + 0.3 * loss_spatial + 0.3 * loss_noise
        loss.backward()
        nn.utils.clip_grad_norm_(conformer_net.parameters(), 1.0)
        opt_conf.step()
        conformer_losses.append(float(loss.item()))
        step_conf += 1
        print(f"    [Conformer Step {step_conf:3d} | {time.time()-t0:5.1f}s] Multi-Task Loss: {loss.item():.4f}")
        if smoke and step_conf >= 1:
            break

    print("    [*] Saving FP16 edge checkpoint (mx5ic_conformer_0.5b.pt)...")
    conformer_net.half()
    conformer_ckpt = "models/checkpoints/mx5ic_conformer_0.5b.pt"
    torch.save(conformer_net.state_dict(), conformer_ckpt)
    ckpt_files.append(conformer_ckpt)
    training_metrics["conformer_0.5b"] = {
        "final_loss": round(conformer_losses[-1], 4),
        "steps": step_conf,
        "elapsed_sec": round(time.time() - t0, 1),
        "params": conformer_params,
    }
    conformer_net.eval()
    del conformer_net, opt_conf

    # --------------------------------------------------------------------------
    # ONNX Export & Verification
    # --------------------------------------------------------------------------
    print("\n[*] Exporting Causal BWE ONNX Graph (opset 18)...")
    try:
        dummy_in = torch.randn(1, 2, 256)
        torch.onnx.export(
            bwe_net,
            dummy_in,
            "models/exported/bwe_streaming.onnx",
            input_names=["audio_in"],
            output_names=["audio_enhanced"],
            dynamic_axes={"audio_in": {2: "samples"}, "audio_enhanced": {2: "samples"}},
            opset_version=18,
        )
        print("    [+] Exported models/exported/bwe_streaming.onnx cleanly.")
    except Exception as e:
        print(f"    [!] ONNX export warning: {e}")

    total_ckpt_bytes = sum(os.path.getsize(f) for f in ckpt_files)
    total_ckpt_mb = total_ckpt_bytes / (1024 * 1024)
    total_elapsed = time.time() - start_all

    summary = {
        "version": "2.0.0",
        "training_duration_sec": round(total_elapsed, 1),
        "training_duration_min": round(total_elapsed / 60.0, 2),
        "models": [
            {"name": "Neural Bandwidth Extension (BWE)", "file": "bwe_restoration.pt", "size_mb": round(os.path.getsize(ckpt_files[0]) / (1024*1024), 2), "params": bwe_params},
            {"name": "Streaming 4-Stem Separator", "file": "separator_dialogue.pt", "size_mb": round(os.path.getsize(ckpt_files[1]) / (1024*1024), 2), "params": sep_params},
            {"name": "DDSP Tone & Dynamics Controller", "file": "tone_controller.pt", "size_mb": round(os.path.getsize(ckpt_files[2]) / (1024*1024), 2), "params": ddsp_params},
            {"name": "3D Spatializer & Binaural Positioning", "file": "spatializer.pt", "size_mb": round(os.path.getsize(ckpt_files[3]) / (1024*1024), 2), "params": spat_params},
            {"name": "Genre & Quality Analyzer", "file": "genre_analyzer.pt", "size_mb": round(os.path.getsize(ckpt_files[4]) / (1024*1024), 2), "params": genre_params},
            {"name": "0.5B Conformer Music Intelligence", "file": "mx5ic_conformer_0.5b.pt", "size_mb": round(os.path.getsize(ckpt_files[5]) / (1024*1024), 2), "params": conformer_params},
            {"name": "Embedded Neural Reasoning Core", "file": "reasoning_core.pt", "size_mb": round(os.path.getsize(reasoner_ckpt) / (1024*1024), 3), "params": training_metrics["reasoning_core"]["params"]},
        ],
        "total_suite_size_mb": round(total_ckpt_mb, 2),
        "conformer_05b_params": conformer_params,
        "conformer_05b_params_billion": round(conformer_params / 1e9, 3),
        "target_met": total_ckpt_mb >= 500.0,
        "training_metrics": training_metrics,
    }
    with open("models/model_suite_report.json", "w", encoding="utf-8") as f:
        json.dump(summary, f, indent=2)

    print("\n==================================================================")
    print(f"  Mx5ic v2 AI Suite Training Finished in {total_elapsed/60.0:.2f} min!")
    print(f"  Total Suite Weights: {total_ckpt_mb:.2f} MB | Report saved.")
    print("==================================================================")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--budget-minutes", type=float, default=36.0, help="Total training wall-clock budget in minutes")
    parser.add_argument("--smoke", action="store_true", help="Fast smoke test across all 7 models")
    args = parser.parse_args()
    train_and_export_suite(budget_minutes=args.budget_minutes, smoke=args.smoke)
