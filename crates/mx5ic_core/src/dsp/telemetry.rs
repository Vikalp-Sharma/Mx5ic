use serde::{Deserialize, Serialize};
use super::biquad::{Biquad, FilterType};

pub const NUM_SPECTRUM_BANDS: usize = 16;

const SPECTRUM_CENTERS_HZ: [f32; NUM_SPECTRUM_BANDS] = [
    40.0, 65.0, 100.0, 160.0, 250.0, 400.0, 630.0, 1000.0,
    1600.0, 2400.0, 3500.0, 5000.0, 7200.0, 9800.0, 13000.0, 16500.0,
];

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct AudioTelemetry {
    pub rms_db: f32,
    pub peak_db: f32,
    pub true_peak_db: f32,
    pub spectrum: [f32; NUM_SPECTRUM_BANDS],
    pub spectrum_in: [f32; NUM_SPECTRUM_BANDS],
    pub anc_reduction_db: f32,
    pub estimated_snr_db: f32,
    pub hum_detected: bool,
}

impl Default for AudioTelemetry {
    fn default() -> Self {
        Self {
            rms_db: -90.0,
            peak_db: -90.0,
            true_peak_db: -90.0,
            spectrum: [0.0; NUM_SPECTRUM_BANDS],
            spectrum_in: [0.0; NUM_SPECTRUM_BANDS],
            anc_reduction_db: 0.0,
            estimated_snr_db: 40.0,
            hum_detected: false,
        }
    }
}

/// Zero-allocation 16-band logarithmic filterbank analyzer.
/// Evaluates its 16-band filters lazily during compute() (~33 Hz) over a circular
/// 128-sample ring buffer so per-sample hot-path overhead is only 2 array stores.
pub struct TelemetryCollector {
    sum_squares: f32,
    max_peak: f32,
    sample_count: usize,
    #[allow(dead_code)]
    window_samples: usize,
    ring_in: [f32; 128],
    ring_out: [f32; 128],
    ring_pos: usize,
    filters_in: [Biquad; NUM_SPECTRUM_BANDS],
    filters_out: [Biquad; NUM_SPECTRUM_BANDS],
    spectrum_in: [f32; NUM_SPECTRUM_BANDS],
    spectrum_out: [f32; NUM_SPECTRUM_BANDS],
    decay: f32,
    anc_reduction_db: f32,
    estimated_snr_db: f32,
    hum_detected: bool,
}

impl TelemetryCollector {
    pub fn new(sample_rate: f32, window_ms: f32) -> Self {
        let window_samples = ((sample_rate * window_ms / 1000.0) as usize).max(64);
        let mut filters_in = [Biquad::new(); NUM_SPECTRUM_BANDS];
        let mut filters_out = [Biquad::new(); NUM_SPECTRUM_BANDS];
        for (i, &fc) in SPECTRUM_CENTERS_HZ.iter().enumerate() {
            filters_in[i].set_params(FilterType::BandPass, sample_rate, fc, 0.0, 2.2);
            filters_out[i].set_params(FilterType::BandPass, sample_rate, fc, 0.0, 2.2);
        }

        Self {
            sum_squares: 0.0,
            max_peak: 0.0,
            sample_count: 0,
            window_samples,
            ring_in: [0.0; 128],
            ring_out: [0.0; 128],
            ring_pos: 0,
            filters_in,
            filters_out,
            spectrum_in: [0.0; NUM_SPECTRUM_BANDS],
            spectrum_out: [0.0; NUM_SPECTRUM_BANDS],
            decay: 0.72,
            anc_reduction_db: 0.0,
            estimated_snr_db: 40.0,
            hum_detected: false,
        }
    }

    #[inline(always)]
    pub fn push_sample(&mut self, l: f32, r: f32) {
        self.push_pair(l, r, l, r);
    }

    #[inline(always)]
    pub fn push_pair(&mut self, in_l: f32, in_r: f32, out_l: f32, out_r: f32) {
        let in_mono = 0.5 * (in_l + in_r);
        let out_mono = 0.5 * (out_l + out_r);
        let abs_val = out_l.abs().max(out_r.abs());

        self.sum_squares += 0.5 * (out_l * out_l + out_r * out_r);
        if abs_val > self.max_peak {
            self.max_peak = abs_val;
        }

        self.ring_in[self.ring_pos] = in_mono;
        self.ring_out[self.ring_pos] = out_mono;
        self.ring_pos = (self.ring_pos + 1) & 127;
        self.sample_count += 1;
    }

    pub fn set_anc_metrics(&mut self, reduction_db: f32, snr_db: f32, hum_detected: bool) {
        self.anc_reduction_db = reduction_db;
        self.estimated_snr_db = snr_db;
        self.hum_detected = hum_detected;
    }

    pub fn compute(&mut self) -> AudioTelemetry {
        let count_f = self.sample_count.max(1) as f32;
        let rms = (self.sum_squares / count_f).sqrt();
        let rms_db = if rms > 1e-5 { 20.0 * rms.log10() } else { -90.0 };
        let peak_db = if self.max_peak > 1e-5 { 20.0 * self.max_peak.log10() } else { -90.0 };

        // Evaluate 16-band filterbank only across the 128-sample ring (~4224 ops @ 33 Hz)
        for b in 0..NUM_SPECTRUM_BANDS {
            let mut acc_i = 0.0f32;
            let mut acc_o = 0.0f32;
            let fi = &mut self.filters_in[b];
            let fo = &mut self.filters_out[b];
            for k in 0..128 {
                let idx = (self.ring_pos + k) & 127;
                let yi = fi.process(self.ring_in[idx]);
                let yo = fo.process(self.ring_out[idx]);
                acc_i += yi * yi;
                acc_o += yo * yo;
            }
            let in_rms = (acc_i / 128.0).sqrt();
            let out_rms = (acc_o / 128.0).sqrt();
            let in_norm = ((20.0 * in_rms.max(1e-5).log10() + 54.0) / 54.0).clamp(0.0, 1.0);
            let out_norm = ((20.0 * out_rms.max(1e-5).log10() + 54.0) / 54.0).clamp(0.0, 1.0);

            self.spectrum_in[b] = self.spectrum_in[b] * self.decay + in_norm * (1.0 - self.decay);
            self.spectrum_out[b] = self.spectrum_out[b] * self.decay + out_norm * (1.0 - self.decay);
        }

        let result = AudioTelemetry {
            rms_db: rms_db.clamp(-90.0, 6.0),
            peak_db: peak_db.clamp(-90.0, 6.0),
            true_peak_db: peak_db.clamp(-90.0, 6.0),
            spectrum: self.spectrum_out,
            spectrum_in: self.spectrum_in,
            anc_reduction_db: self.anc_reduction_db,
            estimated_snr_db: self.estimated_snr_db,
            hum_detected: self.hum_detected,
        };

        self.sum_squares = 0.0;
        self.max_peak = 0.0;
        self.sample_count = 0;

        result
    }
}
