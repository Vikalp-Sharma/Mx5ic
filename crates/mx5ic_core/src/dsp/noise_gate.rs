use crate::dsp::biquad::{Biquad, FilterType};

pub const NUM_ANC_BANDS: usize = 6;
const BAND_SPLITS_HZ: [f32; NUM_ANC_BANDS - 1] = [120.0, 350.0, 900.0, 2400.0, 6000.0];

/// Operating strength preset for Spectral Noise Cancellation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AncMode {
    Off,
    Light,      // -12 dB gentle de-hiss, transparent audiophile preservation
    Adaptive,   // -22 dB adaptive spectral Wiener modulated by AI diagnostics
    DeepStudio, // -32 dB aggressive isolation + auto 50/60 Hz mains de-hum
}

impl AncMode {
    pub fn from_index(idx: u8) -> Self {
        match idx % 4 {
            0 => Self::Off,
            1 => Self::Light,
            2 => Self::Adaptive,
            _ => Self::DeepStudio,
        }
    }

    pub fn to_index(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Light => 1,
            Self::Adaptive => 2,
            Self::DeepStudio => 3,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "ANC Off",
            Self::Light => "Light (-12 dB)",
            Self::Adaptive => "Adaptive AI (-22 dB)",
            Self::DeepStudio => "Deep Studio (-32 dB)",
        }
    }

    pub fn default_reduction_db(self) -> f32 {
        match self {
            Self::Off => 0.0,
            Self::Light => 12.0,
            Self::Adaptive => 22.0,
            Self::DeepStudio => 32.0,
        }
    }
}

/// Multi-Band Complementary Spectral Wiener Noise Cancellation & De-Hum Shield.
/// Strictly zero heap allocations and zero inner-loop transcendentals (linear-domain fast paths).
#[derive(Debug, Clone)]
pub struct AdaptiveNoiseGate {
    sample_rate: f32,
    pub mode: AncMode,
    pub enabled: bool,
    pub de_hum_enabled: bool,
    pub threshold_db: f32,
    pub reduction_db: f32,

    // Precomputed linear thresholds & floor gains (updated only on control change)
    thresh_lin: f32,
    thresh_high_lin: f32,
    min_gain_lin: f32,
    min_gain_vocal_lin: f32,

    rumble_l: Biquad,
    rumble_r: Biquad,
    hum_50_l: Biquad,
    hum_50_r: Biquad,
    hum_60_l: Biquad,
    hum_60_r: Biquad,
    hum_100_l: Biquad,
    hum_100_r: Biquad,
    hum_120_l: Biquad,
    hum_120_r: Biquad,
    dehiss_l: Biquad,
    dehiss_r: Biquad,

    split_alphas: [f32; NUM_ANC_BANDS - 1],
    lp_state_l: [f32; NUM_ANC_BANDS - 1],
    lp_state_r: [f32; NUM_ANC_BANDS - 1],

    band_env: [f32; NUM_ANC_BANDS],
    band_floor: [f32; NUM_ANC_BANDS],
    band_gain: [f32; NUM_ANC_BANDS],
    band_attack: [f32; NUM_ANC_BANDS],
    band_release: [f32; NUM_ANC_BANDS],
}

impl AdaptiveNoiseGate {
    pub fn new(sample_rate: f32) -> Self {
        let mut rumble_l = Biquad::new();
        let mut rumble_r = Biquad::new();
        rumble_l.set_params(FilterType::HighPass, sample_rate, 24.0, 0.0, 0.707);
        rumble_r.set_params(FilterType::HighPass, sample_rate, 24.0, 0.0, 0.707);

        let mut hum_50_l = Biquad::new();
        let mut hum_50_r = Biquad::new();
        let mut hum_60_l = Biquad::new();
        let mut hum_60_r = Biquad::new();
        let mut hum_100_l = Biquad::new();
        let mut hum_100_r = Biquad::new();
        let mut hum_120_l = Biquad::new();
        let mut hum_120_r = Biquad::new();
        hum_50_l.set_params(FilterType::Notch, sample_rate, 50.0, 0.0, 8.5);
        hum_50_r.set_params(FilterType::Notch, sample_rate, 50.0, 0.0, 8.5);
        hum_60_l.set_params(FilterType::Notch, sample_rate, 60.0, 0.0, 8.5);
        hum_60_r.set_params(FilterType::Notch, sample_rate, 60.0, 0.0, 8.5);
        hum_100_l.set_params(FilterType::Notch, sample_rate, 100.0, 0.0, 10.0);
        hum_100_r.set_params(FilterType::Notch, sample_rate, 100.0, 0.0, 10.0);
        hum_120_l.set_params(FilterType::Notch, sample_rate, 120.0, 0.0, 10.0);
        hum_120_r.set_params(FilterType::Notch, sample_rate, 120.0, 0.0, 10.0);

        let mut dehiss_l = Biquad::new();
        let mut dehiss_r = Biquad::new();
        dehiss_l.set_params(FilterType::HighShelf, sample_rate, 8500.0, -4.0, 0.707);
        dehiss_r.set_params(FilterType::HighShelf, sample_rate, 8500.0, -4.0, 0.707);

        let mut split_alphas = [0.0f32; NUM_ANC_BANDS - 1];
        for (i, &fc) in BAND_SPLITS_HZ.iter().enumerate() {
            let w = (2.0 * std::f32::consts::PI * fc / sample_rate).clamp(0.001, 1.5);
            split_alphas[i] = w / (1.0 + w);
        }

        let attack_times = [0.0030, 0.0025, 0.0018, 0.0014, 0.0010, 0.0008];
        let release_times = [0.0700, 0.0600, 0.0480, 0.0420, 0.0360, 0.0300];
        let mut band_attack = [0.0f32; NUM_ANC_BANDS];
        let mut band_release = [0.0f32; NUM_ANC_BANDS];
        for b in 0..NUM_ANC_BANDS {
            band_attack[b] = (-1.0 / (attack_times[b] * sample_rate)).exp();
            band_release[b] = (-1.0 / (release_times[b] * sample_rate)).exp();
        }

        let mut gate = Self {
            sample_rate,
            mode: AncMode::Adaptive,
            enabled: true,
            de_hum_enabled: false,
            threshold_db: -54.0,
            reduction_db: 22.0,
            thresh_lin: 0.001995,
            thresh_high_lin: 0.002985,
            min_gain_lin: 0.07943,
            min_gain_vocal_lin: 0.138,
            rumble_l,
            rumble_r,
            hum_50_l,
            hum_50_r,
            hum_60_l,
            hum_60_r,
            hum_100_l,
            hum_100_r,
            hum_120_l,
            hum_120_r,
            dehiss_l,
            dehiss_r,
            split_alphas,
            lp_state_l: [0.0; NUM_ANC_BANDS - 1],
            lp_state_r: [0.0; NUM_ANC_BANDS - 1],
            band_env: [0.0; NUM_ANC_BANDS],
            band_floor: [0.0008; NUM_ANC_BANDS],
            band_gain: [1.0; NUM_ANC_BANDS],
            band_attack,
            band_release,
        };
        gate.refresh_cached_gains();
        gate
    }

    #[inline]
    fn refresh_cached_gains(&mut self) {
        let th = 10.0f32.powf(self.threshold_db / 20.0);
        self.thresh_lin = th;
        self.thresh_high_lin = th * 1.496; // +3.5 dB bias for HF hiss bands
        let red = self.reduction_db.clamp(0.0, 40.0);
        self.min_gain_lin = 10.0f32.powf(-red / 20.0);
        self.min_gain_vocal_lin = 10.0f32.powf(-(red * 0.78) / 20.0);
    }

    pub fn set_mode(&mut self, mode: AncMode) {
        self.mode = mode;
        match mode {
            AncMode::Off => {
                self.enabled = false;
                self.reduction_db = 0.0;
            }
            AncMode::Light => {
                self.enabled = true;
                self.reduction_db = 12.0;
                self.threshold_db = -56.0;
            }
            AncMode::Adaptive => {
                self.enabled = true;
                self.reduction_db = 22.0;
                self.threshold_db = -53.0;
            }
            AncMode::DeepStudio => {
                self.enabled = true;
                self.reduction_db = 32.0;
                self.threshold_db = -48.0;
                self.de_hum_enabled = true;
            }
        }
        self.refresh_cached_gains();
    }

    #[inline(always)]
    pub fn process_stereo(&mut self, in_l: f32, in_r: f32) -> (f32, f32) {
        if !self.enabled || self.mode == AncMode::Off || self.reduction_db <= 0.05 {
            return (in_l, in_r);
        }

        // 1. Subsonic rumble block (< 24 Hz)
        let mut x_l = self.rumble_l.process(in_l);
        let mut x_r = self.rumble_r.process(in_r);

        // 2. Narrow-Q mains hum removal (50/60/100/120 Hz)
        if self.de_hum_enabled {
            x_l = self.hum_120_l.process(self.hum_100_l.process(self.hum_60_l.process(self.hum_50_l.process(x_l))));
            x_r = self.hum_120_r.process(self.hum_100_r.process(self.hum_60_r.process(self.hum_50_r.process(x_r))));
        }

        // 3. Exact unity-reconstructing 6-band complementary split
        let mut bands_l = [0.0f32; NUM_ANC_BANDS];
        let mut bands_r = [0.0f32; NUM_ANC_BANDS];
        let mut rem_l = x_l;
        let mut rem_r = x_r;
        for b in 0..(NUM_ANC_BANDS - 1) {
            let a = self.split_alphas[b];
            self.lp_state_l[b] += a * (rem_l - self.lp_state_l[b]);
            self.lp_state_r[b] += a * (rem_r - self.lp_state_r[b]);
            bands_l[b] = self.lp_state_l[b];
            bands_r[b] = self.lp_state_r[b];
            rem_l -= bands_l[b];
            rem_r -= bands_r[b];
        }
        bands_l[NUM_ANC_BANDS - 1] = rem_l;
        bands_r[NUM_ANC_BANDS - 1] = rem_r;

        let mut acc_l = 0.0f32;
        let mut acc_r = 0.0f32;

        // Fast linear soft-knee transition bounds: [-5.5 dB .. +5.5 dB] = [0.5309x .. 1.8836x]
        const KNEE_LO: f32 = 0.53088;
        const KNEE_HI: f32 = 1.88365;
        const INV_KNEE_SPAN: f32 = 1.0 / (KNEE_HI - KNEE_LO);

        for b in 0..NUM_ANC_BANDS {
            let peak = bands_l[b].abs().max(bands_r[b].abs());
            if peak > self.band_env[b] {
                self.band_env[b] = self.band_attack[b] * self.band_env[b] + (1.0 - self.band_attack[b]) * peak;
            } else {
                self.band_env[b] = self.band_release[b] * self.band_env[b] + (1.0 - self.band_release[b]) * peak;
            }

            let env = self.band_env[b];
            if env > 1e-6 {
                if env < self.band_floor[b] {
                    self.band_floor[b] = 0.992 * self.band_floor[b] + 0.008 * env;
                } else if env < self.band_floor[b] * 2.2 {
                    self.band_floor[b] = 0.99985 * self.band_floor[b] + 0.00015 * env;
                } else {
                    self.band_floor[b] *= 0.99998;
                }
            }

            let base_thresh = if b >= 4 { self.thresh_high_lin } else { self.thresh_lin };
            let adaptive_thresh = (self.band_floor[b] * 1.8836).max(base_thresh); // floor + 5.5 dB
            let band_min_gain = if b == 3 { self.min_gain_vocal_lin } else { self.min_gain_lin };

            let lo = adaptive_thresh * KNEE_LO;
            let hi = adaptive_thresh * KNEE_HI;

            let target_gain = if env >= hi {
                if env > adaptive_thresh * 5.0 {
                    1.0f32
                } else {
                    let ratio = env / self.band_floor[b].max(1e-5);
                    let snr_lin = ratio * ratio;
                    (snr_lin / (snr_lin + 0.35)).clamp(0.95, 1.0)
                }
            } else if env <= lo {
                band_min_gain
            } else {
                let x = ((env - lo) / adaptive_thresh.max(1e-6)) * INV_KNEE_SPAN;
                let factor = x * x * (3.0 - 2.0 * x);
                band_min_gain + factor * (1.0 - band_min_gain)
            };

            self.band_gain[b] = 0.84 * self.band_gain[b] + 0.16 * target_gain;
            acc_l += bands_l[b] * self.band_gain[b];
            acc_r += bands_r[b] * self.band_gain[b];
        }

        if self.band_gain[NUM_ANC_BANDS - 1] < 0.70 {
            let hl = self.dehiss_l.process(acc_l);
            let hr = self.dehiss_r.process(acc_r);
            (hl, hr)
        } else {
            (acc_l, acc_r)
        }
    }

    pub fn set_threshold_db(&mut self, thresh: f32) {
        self.threshold_db = thresh.clamp(-80.0, -18.0);
        self.refresh_cached_gains();
    }

    pub fn set_reduction_db(&mut self, red: f32) {
        let clamped = red.clamp(0.0, 40.0);
        if (clamped - self.reduction_db).abs() > 0.05 {
            self.reduction_db = clamped;
            self.refresh_cached_gains();
        }
    }

    /// Computes instantaneous spectral ANC reduction (dB) lazily on telemetry ticks (not per sample).
    pub fn current_reduction_db(&self) -> f32 {
        if !self.enabled || self.mode == AncMode::Off {
            return 0.0;
        }
        let sum: f32 = self.band_gain.iter().sum();
        let avg_gain = (sum / NUM_ANC_BANDS as f32).clamp(1e-4, 1.0);
        -20.0 * avg_gain.log10()
    }

    /// Computes estimated SNR (dB) lazily on telemetry ticks.
    pub fn estimated_snr_db(&self) -> f32 {
        let mut sig_e = 0.0f32;
        let mut floor_e = 0.0f32;
        for b in 0..NUM_ANC_BANDS {
            sig_e += self.band_env[b] * self.band_env[b];
            floor_e += self.band_floor[b] * self.band_floor[b];
        }
        let ratio = (sig_e / floor_e.max(1e-10)).clamp(1.0, 1e6);
        (10.0 * ratio.log10()).clamp(0.0, 60.0)
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    pub fn reset(&mut self) {
        self.rumble_l.reset();
        self.rumble_r.reset();
        self.hum_50_l.reset();
        self.hum_50_r.reset();
        self.hum_60_l.reset();
        self.hum_60_r.reset();
        self.hum_100_l.reset();
        self.hum_100_r.reset();
        self.hum_120_l.reset();
        self.hum_120_r.reset();
        self.dehiss_l.reset();
        self.dehiss_r.reset();
        self.lp_state_l.fill(0.0);
        self.lp_state_r.fill(0.0);
        self.band_env.fill(0.0);
        self.band_gain.fill(1.0);
    }
}
