use std::f32::consts::PI;

/// 16-dimensional perceptual acoustic feature vector aligned with the Python
/// training pipeline (`models/train_and_export_suite.py::extract_rust_aligned_features`).
#[derive(Clone, Debug, Default)]
pub struct AudioFeatures {
    // 16 Neural Reasoning Inputs (exact order)
    pub log_rms_norm: f32,
    pub crest_norm: f32,
    pub zcr_norm: f32,
    pub centroid_norm: f32,
    pub spectral_flux: f32,
    pub sub_bass_ratio: f32,    // < 120 Hz
    pub warmth_mud_ratio: f32,  // 120 - 350 Hz
    pub low_mid_ratio: f32,     // 350 - 900 Hz
    pub vocal_core_ratio: f32,  // 900 - 3500 Hz
    pub sibilance_ratio: f32,   // 3500 - 8500 Hz
    pub high_air_ratio: f32,    // > 8500 Hz
    pub stereo_width: f32,
    pub phase_corr: f32,
    pub hum_ratio: f32,         // 50/60 Hz mains hum tonal peak ratio
    pub noise_floor_ratio: f32, // Stationary background noise floor vs RMS
    pub tonal_clarity: f32,

    // Raw physical quantities for diagnostics & legacy consumers
    pub rms_level: f32,
    pub peak_level: f32,
    pub crest_factor: f32,
    pub spectral_centroid: f32,
    pub mid_vocal_ratio: f32,
    pub zero_crossing_rate: f32,
}

impl AudioFeatures {
    #[inline]
    pub fn to_vec16(&self) -> [f32; 16] {
        [
            self.log_rms_norm,
            self.crest_norm,
            self.zcr_norm,
            self.centroid_norm,
            self.spectral_flux,
            self.sub_bass_ratio,
            self.warmth_mud_ratio,
            self.low_mid_ratio,
            self.vocal_core_ratio,
            self.sibilance_ratio,
            self.high_air_ratio,
            self.stereo_width,
            self.phase_corr,
            self.hum_ratio,
            self.noise_floor_ratio,
            self.tonal_clarity,
        ]
    }
}

pub struct FeatureExtractor {
    sample_rate: f32,
}

impl FeatureExtractor {
    pub fn new(sample_rate: f32) -> Self {
        Self { sample_rate }
    }

    #[inline]
    fn lp_alpha(&self, fc: f32) -> f32 {
        (2.0 * PI * fc / self.sample_rate).clamp(0.001, 0.99)
    }

    /// Zero-allocation feature extraction from interleaved stereo frames.
    pub fn extract(&self, buffer: &[f32]) -> AudioFeatures {
        let n_frames = buffer.len() / 2;
        if n_frames < 16 {
            return AudioFeatures::default();
        }

        let a120 = self.lp_alpha(120.0);
        let a350 = self.lp_alpha(350.0);
        let a900 = self.lp_alpha(900.0);
        let a3500 = self.lp_alpha(3500.0);
        let a8500 = self.lp_alpha(8500.0);

        let mut lp120_l = 0.0f32; let mut lp120_r = 0.0f32;
        let mut lp350_l = 0.0f32; let mut lp350_r = 0.0f32;
        let mut lp900_l = 0.0f32; let mut lp900_r = 0.0f32;
        let mut lp3500_l = 0.0f32; let mut lp3500_r = 0.0f32;
        let mut lp8500_l = 0.0f32; let mut lp8500_r = 0.0f32;

        let mut e_sub = 0.0f32;
        let mut e_warm = 0.0f32;
        let mut e_lmid = 0.0f32;
        let mut e_voc = 0.0f32;
        let mut e_sib = 0.0f32;
        let mut e_air = 0.0f32;

        let mut sum_sq = 0.0f32;
        let mut diff_sq = 0.0f32;
        let mut d2_sq = 0.0f32;
        let mut peak = 0.0f32;
        let mut mid_sq = 0.0f32;
        let mut side_sq = 0.0f32;
        let mut l_sq = 0.0f32;
        let mut r_sq = 0.0f32;
        let mut lr_dot = 0.0f32;
        let mut zcr_count = 0usize;

        let mut prev_l = buffer[0];
        let mut prev_r = buffer[1];
        let mut prev_dl = 0.0f32;
        let mut prev_sign = (0.5 * (buffer[0] + buffer[1])) >= 0.0;

        // Track 8 chunk energies for spectral flux and minimum-energy noise floor estimation
        let mut chunk_energies = [0.0f32; 8];
        let chunk_len = (n_frames / 8).max(1);

        // Single-pass Goertzel oscillators for 50 Hz and 60 Hz mains hum
        let c50 = (2.0 * PI * 50.0 / self.sample_rate).cos();
        let s50 = (2.0 * PI * 50.0 / self.sample_rate).sin();
        let c60 = (2.0 * PI * 60.0 / self.sample_rate).cos();
        let s60 = (2.0 * PI * 60.0 / self.sample_rate).sin();
        let (mut g50_re, mut g50_im) = (0.0f32, 0.0f32);
        let (mut g60_re, mut g60_im) = (0.0f32, 0.0f32);
        let (mut rot50_re, mut rot50_im) = (1.0f32, 0.0f32);
        let (mut rot60_re, mut rot60_im) = (1.0f32, 0.0f32);

        for i in 0..n_frames {
            let l = buffer[i * 2];
            let r = buffer[i * 2 + 1];
            let mono = 0.5 * (l + r);
            let side = 0.5 * (l - r);

            let abs_max = l.abs().max(r.abs());
            if abs_max > peak {
                peak = abs_max;
            }

            let fe = 0.5 * (l * l + r * r);
            sum_sq += fe;
            mid_sq += mono * mono;
            side_sq += side * side;
            l_sq += l * l;
            r_sq += r * r;
            lr_dot += l * r;

            let cidx = (i / chunk_len).min(7);
            chunk_energies[cidx] += fe;

            if i > 0 {
                let dl = l - prev_l;
                let dr = r - prev_r;
                diff_sq += 0.5 * (dl * dl + dr * dr);
                if i > 1 {
                    let d2 = dl - prev_dl;
                    d2_sq += d2 * d2;
                }
                prev_dl = dl;
            }
            prev_l = l;
            prev_r = r;

            let cur_sign = mono >= 0.0;
            if cur_sign != prev_sign {
                zcr_count += 1;
                prev_sign = cur_sign;
            }

            // Recursive phasor correlation for 50 & 60 Hz (zero trig calls inside loop)
            g50_re += mono * rot50_re;
            g50_im += mono * rot50_im;
            let nr50 = rot50_re * c50 - rot50_im * s50;
            let ni50 = rot50_re * s50 + rot50_im * c50;
            rot50_re = nr50;
            rot50_im = ni50;

            g60_re += mono * rot60_re;
            g60_im += mono * rot60_im;
            let nr60 = rot60_re * c60 - rot60_im * s60;
            let ni60 = rot60_re * s60 + rot60_im * c60;
            rot60_re = nr60;
            rot60_im = ni60;

            // Parallel 1-pole band energies aligned with Python extractor
            lp120_l += a120 * (l - lp120_l); lp120_r += a120 * (r - lp120_r);
            lp350_l += a350 * (l - lp350_l); lp350_r += a350 * (r - lp350_r);
            lp900_l += a900 * (l - lp900_l); lp900_r += a900 * (r - lp900_r);
            lp3500_l += a3500 * (l - lp3500_l); lp3500_r += a3500 * (r - lp3500_r);
            lp8500_l += a8500 * (l - lp8500_l); lp8500_r += a8500 * (r - lp8500_r);

            e_sub += 0.5 * (lp120_l * lp120_l + lp120_r * lp120_r);
            let wl = lp350_l - lp120_l; let wr = lp350_r - lp120_r;
            e_warm += 0.5 * (wl * wl + wr * wr);
            let ll = lp900_l - lp350_l; let lr = lp900_r - lp350_r;
            e_lmid += 0.5 * (ll * ll + lr * lr);
            let vl = lp3500_l - lp900_l; let vr = lp3500_r - lp900_r;
            e_voc += 0.5 * (vl * vl + vr * vr);
            let sl = lp8500_l - lp3500_l; let sr_s = lp8500_r - lp3500_r;
            e_sib += 0.5 * (sl * sl + sr_s * sr_s);
            let al = l - lp8500_l; let ar = r - lp8500_r;
            e_air += 0.5 * (al * al + ar * ar);
        }

        let t_f = n_frames as f32;
        let denom_sq = sum_sq.max(1e-7);
        let rms = (denom_sq / t_f).sqrt().max(1e-6);
        let crest = (peak / rms).clamp(1.0, 20.0);

        let log_rms_norm = ((20.0 * rms.log10() + 60.0) / 60.0).clamp(0.0, 1.0);
        let crest_norm = ((crest - 1.0) / 10.0).clamp(0.0, 1.0);

        let zcr = zcr_count as f32 / t_f;
        let zcr_norm = (zcr * 2.5).clamp(0.0, 1.0);

        let centroid_hz = ((diff_sq / denom_sq).sqrt() * (self.sample_rate / (2.0 * PI))).clamp(40.0, 18000.0);
        let centroid_norm = (centroid_hz / 8000.0).clamp(0.0, 1.0);

        // Normalize 8 chunk energies to mean power
        let mut mean_chunk = 0.0f32;
        let mut min_chunk = f32::MAX;
        for c in &mut chunk_energies {
            *c /= chunk_len as f32;
            mean_chunk += *c;
            if *c < min_chunk { min_chunk = *c; }
        }
        mean_chunk = (mean_chunk / 8.0).max(1e-8);
        let mut flux_acc = 0.0f32;
        for w in chunk_energies.windows(2) {
            flux_acc += (w[1] - w[0]).abs();
        }
        let spectral_flux = ((flux_acc / 7.0) / mean_chunk * 0.8).clamp(0.0, 1.0);
        let noise_floor_ratio = (min_chunk.max(1e-8).sqrt() / rms).clamp(0.0, 1.0);

        let sub_bass_ratio = (e_sub / denom_sq).clamp(0.0, 1.0);
        let warmth_mud_ratio = (e_warm / denom_sq).clamp(0.0, 1.0);
        let low_mid_ratio = (e_lmid / denom_sq).clamp(0.0, 1.0);
        let vocal_core_ratio = (e_voc / denom_sq).clamp(0.0, 1.0);
        let sibilance_ratio = (e_sib / denom_sq).clamp(0.0, 1.0);
        let high_air_ratio = (e_air / denom_sq).clamp(0.0, 1.0);

        let mid_e = mid_sq.max(1e-7);
        let side_e = side_sq.max(1e-7);
        let stereo_width = (side_e / (mid_e + side_e) * 2.0).clamp(0.0, 1.0);
        let corr = lr_dot / (l_sq * r_sq).sqrt().max(1e-7);
        let phase_corr = (0.5 + 0.5 * corr).clamp(0.0, 1.0);

        let p50 = (g50_re * g50_re + g50_im * g50_im) * (2.0 / (t_f * t_f));
        let p60 = (g60_re * g60_re + g60_im * g60_im) * (2.0 / (t_f * t_f));
        let hum_ratio = (p50.max(p60) / (rms * rms + 1e-6)).clamp(0.0, 1.0);

        let dl_mean = diff_sq / (t_f - 1.0).max(1.0);
        let d2_mean = d2_sq / (t_f - 2.0).max(1.0);
        let curvature = d2_mean / (dl_mean + 1e-6);
        let tonal_clarity = (1.0 - curvature / 4.0).clamp(0.0, 1.0);

        AudioFeatures {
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
            rms_level: rms,
            peak_level: peak,
            crest_factor: crest,
            spectral_centroid: centroid_hz,
            mid_vocal_ratio: (low_mid_ratio + vocal_core_ratio).clamp(0.0, 1.0),
            zero_crossing_rate: zcr,
        }
    }
}
