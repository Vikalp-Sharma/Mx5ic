use crate::ai::features::AudioFeatures;
use crate::ai::trained_weights as w;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MusicGenre {
    Pop,
    HipHop,
    EDM,
    Rock,
    Metal,
    Classical,
    Jazz,
    LoFi,
    Acoustic,
    Bollywood,
    Ambient,
    Speech,
}

impl MusicGenre {
    pub const ALL: [MusicGenre; 12] = [
        MusicGenre::Pop,
        MusicGenre::HipHop,
        MusicGenre::EDM,
        MusicGenre::Rock,
        MusicGenre::Metal,
        MusicGenre::Classical,
        MusicGenre::Jazz,
        MusicGenre::LoFi,
        MusicGenre::Acoustic,
        MusicGenre::Bollywood,
        MusicGenre::Ambient,
        MusicGenre::Speech,
    ];

    pub fn from_index(idx: usize) -> Self {
        Self::ALL[idx % Self::ALL.len()]
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            MusicGenre::Pop => "Modern Pop",
            MusicGenre::HipHop => "Hip-Hop / Rap",
            MusicGenre::EDM => "Electronic / Dance",
            MusicGenre::Rock => "Rock / Alternative",
            MusicGenre::Metal => "Heavy Metal",
            MusicGenre::Classical => "Classical / Orchestral",
            MusicGenre::Jazz => "Jazz / Soul",
            MusicGenre::LoFi => "Lo-Fi Beats",
            MusicGenre::Acoustic => "Acoustic / Folk",
            MusicGenre::Bollywood => "Bollywood / Indian Pop",
            MusicGenre::Ambient => "Ambient / Cinematic",
            MusicGenre::Speech => "Speech / Podcast",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct InstrumentPresence {
    pub lead_vocals: bool,
    pub background_harmonies: bool,
    pub sub_bass: bool,
    pub kick_drum: bool,
    pub acoustic_or_electric_guitar: bool,
    pub synthesizer_layers: bool,
    pub acoustic_strings: bool,
}

#[derive(Clone, Debug, Default)]
pub struct AiReasoningTrace {
    pub step1_scene: String,
    pub step2_noise: String,
    pub step3_tonal: String,
    pub step4_spatial: String,
    pub rationale: String,
}

#[derive(Clone, Debug)]
pub struct MusicUnderstanding {
    pub primary_genre: MusicGenre,
    pub secondary_genre: MusicGenre,
    pub genre_confidence: f32,
    pub instruments: InstrumentPresence,
    pub vocal_presence: f32,
    pub vocal_clarity_score: f32,
    pub bass_state: &'static str,
    pub treble_state: &'static str,
    pub hum_detected: bool,
    pub noise_floor_state: &'static str,
    pub recommended_anc_db: f32,
    pub neural_eq_db: [f32; 8],
    pub neural_ctrl: [f32; 7],
    pub reasoning: AiReasoningTrace,
}

#[derive(Clone, Debug)]
pub struct AdaptiveDecision {
    pub eq_target_db: [f32; 8],
    pub virtual_bass_mix: f32,
    pub virtual_bass_drive: f32,
    pub spatial_orbit_amount: f32,
    pub spatial_orbit_speed_hz: f32,
    pub crossfeed_amount: f32,
    pub dialogue_boost_amount: f32,
    pub anc_reduction_db: f32,
    pub engage_de_hum: bool,
}

#[inline]
fn gelu(x: f32) -> f32 {
    // Exact tanh approximation of Gaussian Error Linear Unit
    0.5 * x * (1.0 + (0.79788456 * (x + 0.044715 * x * x * x)).tanh())
}

#[inline]
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x.clamp(-20.0, 20.0)).exp())
}

pub struct MusicIntelligenceEngine {
    _sample_rate: f32,
}

impl MusicIntelligenceEngine {
    pub fn new(sample_rate: f32) -> Self {
        Self { _sample_rate: sample_rate }
    }

    /// Runs the embedded distilled neural reasoning MLP (trained in Python on PyTorch
    /// across 12 acoustic scenes + noisy/hum/lossy corruptions) and builds a structured
    /// multi-step reasoning trace over observed physical audio metrics.
    pub fn analyze(&self, feat: &AudioFeatures) -> MusicUnderstanding {
        let raw = feat.to_vec16();

        // Normalize with training-set Z-score statistics
        let mut x_norm = [0.0f32; 16];
        for i in 0..16 {
            x_norm[i] = ((raw[i] - w::FEAT_MEAN[i]) / w::FEAT_STD[i].max(1e-3)).clamp(-6.0, 6.0);
        }

        // Layer 1: 16 -> 64 + GELU
        let mut h1 = [0.0f32; 64];
        for o in 0..64 {
            let mut acc = w::FC1_B[o];
            let base = o * 16;
            for i in 0..16 {
                acc += w::FC1_W[base + i] * x_norm[i];
            }
            h1[o] = gelu(acc);
        }

        // Layer 2 (Residual): h1 + GELU(FC2(h1))
        let mut h2 = [0.0f32; 64];
        for o in 0..64 {
            let mut acc = w::FC2_B[o];
            let base = o * 64;
            for i in 0..64 {
                acc += w::FC2_W[base + i] * h1[i];
            }
            h2[o] = h1[o] + gelu(acc);
        }

        // Genre head (12 logits -> Softmax posterior)
        let mut logits = [0.0f32; 12];
        let mut max_l = f32::NEG_INFINITY;
        for c in 0..12 {
            let mut acc = w::GENRE_B[c];
            let base = c * 64;
            for i in 0..64 {
                acc += w::GENRE_W[base + i] * h2[i];
            }
            logits[c] = acc;
            if acc > max_l { max_l = acc; }
        }
        let mut probs = [0.0f32; 12];
        let mut exp_sum = 0.0f32;
        for c in 0..12 {
            probs[c] = (logits[c] - max_l).exp();
            exp_sum += probs[c];
        }
        let mut best_c = 0usize;
        let mut second_c = 1usize;
        for c in 0..12 {
            probs[c] /= exp_sum.max(1e-8);
            if probs[c] > probs[best_c] {
                second_c = best_c;
                best_c = c;
            } else if c != best_c && probs[c] > probs[second_c] {
                second_c = c;
            }
        }

        // EQ head (8 bands clamped in [-8, +8] dB)
        let mut neural_eq_db = [0.0f32; 8];
        for b in 0..8 {
            let mut acc = w::EQ_B[b];
            let base = b * 64;
            for i in 0..64 {
                acc += w::EQ_W[base + i] * h2[i];
            }
            neural_eq_db[b] = acc.tanh() * 8.0;
        }

        // Control & ANC policy head (7 sigmoid parameters)
        let mut neural_ctrl = [0.0f32; 7];
        for k in 0..7 {
            let mut acc = w::CTRL_B[k];
            let base = k * 64;
            for i in 0..64 {
                acc += w::CTRL_W[base + i] * h2[i];
            }
            neural_ctrl[k] = sigmoid(acc);
        }

        // Blend neural prediction with deterministic physics confidence guardrails
        let mut primary_genre = MusicGenre::from_index(best_c);
        let secondary_genre = MusicGenre::from_index(second_c);
        let mut confidence = probs[best_c].clamp(0.35, 0.99);

        // Physics consistency boost on clear extreme signatures (sub-bass heavy drop or pure speech)
        if feat.sub_bass_ratio > 0.45 && (primary_genre == MusicGenre::Classical || primary_genre == MusicGenre::Speech) {
            primary_genre = if feat.high_air_ratio > 0.04 || feat.spectral_centroid > 2200.0 {
                MusicGenre::EDM
            } else {
                MusicGenre::HipHop
            };
            confidence = 0.86;
        }

        let has_vocals = feat.vocal_core_ratio > 0.22 || primary_genre == MusicGenre::Speech || primary_genre == MusicGenre::Pop;
        let has_bg_harmonies = has_vocals && feat.stereo_width > 0.55;
        let has_sub_bass = feat.sub_bass_ratio > 0.18;
        let has_kick = feat.crest_factor > 3.0 || feat.spectral_flux > 0.30;
        let has_guitar = (primary_genre == MusicGenre::Rock || primary_genre == MusicGenre::Metal || primary_genre == MusicGenre::Acoustic)
            && feat.spectral_centroid > 1300.0;
        let has_synths = (primary_genre == MusicGenre::EDM || primary_genre == MusicGenre::Pop || primary_genre == MusicGenre::Ambient)
            && feat.high_air_ratio > 0.03;
        let has_strings = primary_genre == MusicGenre::Classical || primary_genre == MusicGenre::Bollywood;

        let instruments = InstrumentPresence {
            lead_vocals: has_vocals,
            background_harmonies: has_bg_harmonies,
            sub_bass: has_sub_bass,
            kick_drum: has_kick,
            acoustic_or_electric_guitar: has_guitar,
            synthesizer_layers: has_synths,
            acoustic_strings: has_strings,
        };

        let bass_state = if feat.sub_bass_ratio < 0.14 {
            "Weak"
        } else if feat.warmth_mud_ratio > 0.36 || (feat.sub_bass_ratio > 0.55 && feat.crest_factor < 2.5) {
            "Muddy"
        } else if feat.sub_bass_ratio > 0.34 {
            "Heavy"
        } else {
            "Balanced"
        };

        let treble_state = if feat.high_air_ratio < 0.035 && feat.sibilance_ratio < 0.06 {
            "Dull"
        } else if feat.sibilance_ratio > 0.30 || (feat.high_air_ratio > 0.32 && feat.spectral_centroid > 4500.0) {
            "Harsh"
        } else {
            "Balanced"
        };

        let hum_detected = feat.hum_ratio > 0.20 && feat.sub_bass_ratio < 0.42 && feat.spectral_flux < 0.22;
        let noise_floor_state = if hum_detected {
            "50/60Hz Hum Detected"
        } else if feat.noise_floor_ratio > 0.45 && feat.tonal_clarity < 0.45 {
            "Stationary Hiss"
        } else if feat.noise_floor_ratio > 0.28 {
            "Moderate Floor"
        } else {
            "Clean Studio"
        };

        let recommended_anc_db = if hum_detected {
            28.0
        } else {
            (10.0 + neural_ctrl[6] * 22.0).clamp(10.0, 32.0)
        };

        let vocal_presence = if has_vocals {
            ((feat.vocal_core_ratio + feat.low_mid_ratio) * 1.45).clamp(0.35, 1.0)
        } else {
            0.12
        };
        let vocal_clarity = (feat.spectral_centroid / 3800.0 * feat.tonal_clarity.max(0.4)).clamp(0.2, 0.98);

        // Structured 4-step Chain-of-Thought Reasoning Trace
        let step1_scene = format!(
            "Scene: {} ({:.0}%, 2nd: {})",
            primary_genre.as_str(),
            confidence * 100.0,
            secondary_genre.as_str()
        );
        let step2_noise = format!(
            "Noise: {} -> ANC -{:.0} dB{}",
            noise_floor_state,
            recommended_anc_db,
            if hum_detected { " + De-Hum" } else { "" }
        );
        let step3_tonal = format!(
            "Tone: Bass {}, Treble {} | Sub {:+.1} / Air {:+.1} dB",
            bass_state, treble_state, neural_eq_db[0], neural_eq_db[7]
        );
        let step4_spatial = format!(
            "Stage: Orbit {:.0}% @ {:.2}Hz | XF {:.0}% | Dial {:.0}%",
            neural_ctrl[2] * 100.0,
            0.15 + neural_ctrl[3] * 1.2,
            neural_ctrl[4] * 100.0,
            neural_ctrl[5] * 100.0
        );
        let rationale = format!(
            "{} ({:.0}%) | ANC -{:.0}dB | Bass:{} | Orbit {:.0}%",
            primary_genre.as_str(),
            confidence * 100.0,
            recommended_anc_db,
            bass_state,
            neural_ctrl[2] * 100.0
        );

        MusicUnderstanding {
            primary_genre,
            secondary_genre,
            genre_confidence: confidence,
            instruments,
            vocal_presence,
            vocal_clarity_score: vocal_clarity,
            bass_state,
            treble_state,
            hum_detected,
            noise_floor_state,
            recommended_anc_db,
            neural_eq_db,
            neural_ctrl,
            reasoning: AiReasoningTrace {
                step1_scene,
                step2_noise,
                step3_tonal,
                step4_spatial,
                rationale,
            },
        }
    }

    /// Translate neural reasoning understanding + physics guardrails into smooth DSP targets.
    pub fn decide(&self, und: &MusicUnderstanding) -> AdaptiveDecision {
        let mut eq = und.neural_eq_db;
        let mut vb_mix = und.neural_ctrl[0].clamp(0.05, 0.85);
        let mut vb_drive = (1.0 + und.neural_ctrl[1] * 2.8).clamp(1.0, 3.8);
        let mut spatial_orbit = und.neural_ctrl[2].clamp(0.10, 0.90);
        let spatial_speed = (0.15 + und.neural_ctrl[3] * 1.25).clamp(0.12, 1.5);
        let crossfeed = und.neural_ctrl[4].clamp(0.15, 0.75);
        let mut dialogue_boost = und.neural_ctrl[5].clamp(0.0, 0.95);

        // Physics-grounded safety refinements on top of neural targets
        if und.bass_state == "Weak" && und.primary_genre != MusicGenre::Speech {
            eq[0] = (eq[0] + 1.5).min(7.5);
            vb_mix = (vb_mix + 0.12).min(0.80);
        } else if und.bass_state == "Muddy" {
            eq[1] = (eq[1] - 1.8).max(-7.5);
            eq[2] = (eq[2] - 1.5).max(-7.5);
            vb_drive = (vb_drive - 0.4).max(1.0);
        }

        if und.treble_state == "Dull" {
            eq[6] = (eq[6] + 1.5).min(7.5);
            eq[7] = (eq[7] + 2.0).min(7.5);
        } else if und.treble_state == "Harsh" {
            eq[5] = (eq[5] - 1.8).max(-7.5);
            eq[6] = (eq[6] - 1.2).max(-7.5);
        }

        if und.primary_genre == MusicGenre::EDM || und.primary_genre == MusicGenre::HipHop {
            vb_mix = vb_mix.max(0.35);
            spatial_orbit = spatial_orbit.max(0.35);
        } else if und.primary_genre == MusicGenre::Speech {
            dialogue_boost = dialogue_boost.max(0.60);
            spatial_orbit = spatial_orbit.min(0.25);
        }

        AdaptiveDecision {
            eq_target_db: eq,
            virtual_bass_mix: vb_mix,
            virtual_bass_drive: vb_drive,
            spatial_orbit_amount: spatial_orbit,
            spatial_orbit_speed_hz: spatial_speed,
            crossfeed_amount: crossfeed,
            dialogue_boost_amount: dialogue_boost,
            anc_reduction_db: und.recommended_anc_db,
            engage_de_hum: und.hum_detected,
        }
    }
}
