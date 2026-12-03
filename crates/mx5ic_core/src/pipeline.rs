use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::Arc;
use crate::ai::{FeatureExtractor, MusicIntelligenceEngine, MusicUnderstanding};
use crate::dsp::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EnhancerMode {
    Live,   // <= 40 ms latency, real-time streaming chain
    Studio, // Full reasoning & maximum spectral precision
}

pub struct EngineConfig {
    pub sample_rate: f32,
    pub block_size: usize,
    pub mode: EnhancerMode,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48000.0,
            block_size: 128,
            mode: EnhancerMode::Live,
        }
    }
}

/// Lock-free atomic engine controls shared across audio, UI, FFI, and CLI threads.
pub struct EngineControls {
    pub bypass: AtomicBool,
    pub master_gain_raw: AtomicU32,
    pub vb_mix_raw: AtomicU32,
    pub vb_drive_raw: AtomicU32,
    pub spatial_3d_raw: AtomicU32,
    pub orbit_speed_raw: AtomicU32,
    pub crossfeed_raw: AtomicU32,
    pub surround_width_raw: AtomicU32,
    pub dialogue_boost_raw: AtomicU32,
    pub noise_cancellation: AtomicBool,
    pub anc_mode_raw: AtomicU8,
    pub anc_reduction_db_raw: AtomicU32,
    pub de_hum_raw: AtomicBool,
    pub auto_ai_adaptive: AtomicBool,
    pub active_profile_raw: AtomicU8,
    pub eq_bands_raw: [AtomicU32; NUM_BANDS],
    pub eq_dirty: AtomicBool,
}

impl EngineControls {
    pub fn new() -> Self {
        Self {
            bypass: AtomicBool::new(false),
            master_gain_raw: AtomicU32::new(1.0f32.to_bits()),
            vb_mix_raw: AtomicU32::new(0.40f32.to_bits()),
            vb_drive_raw: AtomicU32::new(2.2f32.to_bits()),
            spatial_3d_raw: AtomicU32::new(0.65f32.to_bits()),
            orbit_speed_raw: AtomicU32::new(0.35f32.to_bits()),
            crossfeed_raw: AtomicU32::new(0.35f32.to_bits()),
            surround_width_raw: AtomicU32::new(1.05f32.to_bits()),
            dialogue_boost_raw: AtomicU32::new(0.20f32.to_bits()),
            noise_cancellation: AtomicBool::new(true),
            anc_mode_raw: AtomicU8::new(AncMode::Adaptive.to_index()),
            anc_reduction_db_raw: AtomicU32::new(22.0f32.to_bits()),
            de_hum_raw: AtomicBool::new(false),
            auto_ai_adaptive: AtomicBool::new(true),
            active_profile_raw: AtomicU8::new(0),
            eq_bands_raw: [
                AtomicU32::new(0.0f32.to_bits()),
                AtomicU32::new(0.0f32.to_bits()),
                AtomicU32::new(0.0f32.to_bits()),
                AtomicU32::new(0.0f32.to_bits()),
                AtomicU32::new(0.0f32.to_bits()),
                AtomicU32::new(0.0f32.to_bits()),
                AtomicU32::new(0.0f32.to_bits()),
                AtomicU32::new(0.0f32.to_bits()),
            ],
            eq_dirty: AtomicBool::new(false),
        }
    }

    pub fn set_bypass(&self, val: bool) {
        self.bypass.store(val, Ordering::Release);
    }

    pub fn is_bypass(&self) -> bool {
        self.bypass.load(Ordering::Acquire)
    }

    pub fn set_master_gain(&self, gain_linear: f32) {
        self.master_gain_raw.store(gain_linear.clamp(0.15, 2.5).to_bits(), Ordering::Release);
    }

    pub fn master_gain(&self) -> f32 {
        f32::from_bits(self.master_gain_raw.load(Ordering::Acquire))
    }

    pub fn set_virtual_bass(&self, mix: f32, drive: f32) {
        self.vb_mix_raw.store(mix.clamp(0.0, 1.0).to_bits(), Ordering::Release);
        self.vb_drive_raw.store(drive.clamp(1.0, 4.0).to_bits(), Ordering::Release);
    }

    pub fn virtual_bass(&self) -> (f32, f32) {
        (
            f32::from_bits(self.vb_mix_raw.load(Ordering::Acquire)),
            f32::from_bits(self.vb_drive_raw.load(Ordering::Acquire)),
        )
    }

    pub fn set_spatial_3d(&self, amount: f32, speed_hz: f32) {
        self.spatial_3d_raw.store(amount.clamp(0.0, 1.0).to_bits(), Ordering::Release);
        self.orbit_speed_raw.store(speed_hz.clamp(0.1, 2.5).to_bits(), Ordering::Release);
    }

    pub fn spatial_3d(&self) -> (f32, f32) {
        (
            f32::from_bits(self.spatial_3d_raw.load(Ordering::Acquire)),
            f32::from_bits(self.orbit_speed_raw.load(Ordering::Acquire)),
        )
    }

    pub fn set_crossfeed(&self, amount: f32) {
        self.crossfeed_raw.store(amount.clamp(0.0, 1.0).to_bits(), Ordering::Release);
    }

    pub fn crossfeed(&self) -> f32 {
        f32::from_bits(self.crossfeed_raw.load(Ordering::Acquire))
    }

    pub fn set_surround_width(&self, width: f32) {
        self.surround_width_raw.store(width.clamp(0.5, 1.6).to_bits(), Ordering::Release);
    }

    pub fn surround_width(&self) -> f32 {
        f32::from_bits(self.surround_width_raw.load(Ordering::Acquire))
    }

    pub fn set_dialogue_boost(&self, amount: f32) {
        self.dialogue_boost_raw.store(amount.clamp(0.0, 1.0).to_bits(), Ordering::Release);
    }

    pub fn dialogue_boost(&self) -> f32 {
        f32::from_bits(self.dialogue_boost_raw.load(Ordering::Acquire))
    }

    pub fn is_noise_cancellation(&self) -> bool {
        self.noise_cancellation.load(Ordering::Acquire) && self.anc_mode() != AncMode::Off
    }

    pub fn set_noise_cancellation(&self, val: bool) {
        self.noise_cancellation.store(val, Ordering::Release);
        if !val {
            self.anc_mode_raw.store(AncMode::Off.to_index(), Ordering::Release);
            self.anc_reduction_db_raw.store(0.0f32.to_bits(), Ordering::Release);
        } else if self.anc_mode() == AncMode::Off {
            self.set_anc_mode(AncMode::Adaptive);
        }
    }

    pub fn set_anc_mode(&self, mode: AncMode) {
        self.anc_mode_raw.store(mode.to_index(), Ordering::Release);
        self.noise_cancellation.store(mode != AncMode::Off, Ordering::Release);
        self.anc_reduction_db_raw.store(mode.default_reduction_db().to_bits(), Ordering::Release);
        if mode == AncMode::DeepStudio {
            self.de_hum_raw.store(true, Ordering::Release);
        }
    }

    pub fn anc_mode(&self) -> AncMode {
        AncMode::from_index(self.anc_mode_raw.load(Ordering::Acquire))
    }

    pub fn set_anc_reduction_db(&self, db: f32) {
        let clamped = db.clamp(0.0, 38.0);
        self.anc_reduction_db_raw.store(clamped.to_bits(), Ordering::Release);
        if clamped <= 0.1 {
            self.noise_cancellation.store(false, Ordering::Release);
            self.anc_mode_raw.store(AncMode::Off.to_index(), Ordering::Release);
        } else {
            self.noise_cancellation.store(true, Ordering::Release);
            if self.anc_mode() == AncMode::Off {
                self.anc_mode_raw.store(AncMode::Adaptive.to_index(), Ordering::Release);
            }
        }
    }

    pub fn anc_reduction_db(&self) -> f32 {
        f32::from_bits(self.anc_reduction_db_raw.load(Ordering::Acquire))
    }

    pub fn set_de_hum(&self, val: bool) {
        self.de_hum_raw.store(val, Ordering::Release);
    }

    pub fn is_de_hum(&self) -> bool {
        self.de_hum_raw.load(Ordering::Acquire)
    }

    pub fn is_auto_adaptive(&self) -> bool {
        self.auto_ai_adaptive.load(Ordering::Acquire)
    }

    pub fn set_auto_adaptive(&self, val: bool) {
        self.auto_ai_adaptive.store(val, Ordering::Release);
    }

    pub fn set_eq_band(&self, band: usize, gain_db: f32) {
        if band < NUM_BANDS {
            self.eq_bands_raw[band].store(gain_db.clamp(-12.0, 12.0).to_bits(), Ordering::Release);
            self.eq_dirty.store(true, Ordering::Release);
        }
    }

    pub fn eq_band(&self, band: usize) -> f32 {
        if band < NUM_BANDS {
            f32::from_bits(self.eq_bands_raw[band].load(Ordering::Acquire))
        } else {
            0.0
        }
    }

    pub fn eq_gains(&self) -> [f32; NUM_BANDS] {
        let mut out = [0.0f32; NUM_BANDS];
        for i in 0..NUM_BANDS {
            out[i] = f32::from_bits(self.eq_bands_raw[i].load(Ordering::Acquire));
        }
        out
    }

    pub fn set_active_profile(&self, idx: u8) {
        self.active_profile_raw.store(idx % 7, Ordering::Release);
    }

    pub fn active_profile(&self) -> u8 {
        self.active_profile_raw.load(Ordering::Acquire)
    }
}

pub struct EnginePipeline {
    #[allow(dead_code)]
    config: EngineConfig,
    controls: Arc<EngineControls>,
    noise_gate: AdaptiveNoiseGate,
    eq: ParametricEq,
    dialogue: DialogueEnhancer,
    virtual_bass: VirtualBass,
    spatial_orbit: SpatialVocalOrbit,
    crossfader: EqualPowerCrossfader,
    limiter: TruePeakLimiter,
    feature_extractor: FeatureExtractor,
    ai_engine: MusicIntelligenceEngine,
    latest_understanding: Option<MusicUnderstanding>,
    telemetry: TelemetryCollector,
    latest_telemetry: AudioTelemetry,
    telemetry_interval: usize,
    ai_analysis_interval: usize,
    sample_counter: usize,
    ai_counter: usize,
    ai_window: [f32; 2048],
    ai_win_pos: usize,
    smoothed_eq: [f32; NUM_BANDS],
    last_hum_detected: bool,
    model_manifest: Option<crate::ai::ModelSuiteManifest>,
}

impl EnginePipeline {
    pub fn new(config: EngineConfig, controls: Arc<EngineControls>) -> Self {
        let sr = config.sample_rate;
        let model_manifest = crate::ai::ModelSuiteManager::discover_and_load();
        if let Some(ref m) = model_manifest {
            println!(
                "[+] Merged Deep AI Suite v2 active: {:.2} MB ({} models loaded from {:?})",
                m.total_size_mb,
                m.loaded_models.len(),
                m.model_dir
            );
        }
        Self {
            config,
            controls,
            noise_gate: AdaptiveNoiseGate::new(sr),
            eq: ParametricEq::new(sr),
            dialogue: DialogueEnhancer::new(sr),
            virtual_bass: VirtualBass::new(sr),
            spatial_orbit: SpatialVocalOrbit::new(sr),
            crossfader: EqualPowerCrossfader::new(sr, 30.0),
            limiter: TruePeakLimiter::new(sr, -1.0, 2.0),
            feature_extractor: FeatureExtractor::new(sr),
            ai_engine: MusicIntelligenceEngine::new(sr),
            latest_understanding: None,
            telemetry: TelemetryCollector::new(sr, 50.0),
            latest_telemetry: AudioTelemetry::default(),
            telemetry_interval: (sr * 0.030) as usize,
            ai_analysis_interval: (sr * 0.160) as usize,
            sample_counter: 0,
            ai_counter: 0,
            ai_window: [0.0; 2048],
            ai_win_pos: 0,
            smoothed_eq: [0.0; NUM_BANDS],
            last_hum_detected: false,
            model_manifest,
        }
    }

    pub fn model_manifest(&self) -> Option<&crate::ai::ModelSuiteManifest> {
        self.model_manifest.as_ref()
    }

    pub fn set_eq_band(&mut self, band: usize, gain_db: f32) {
        self.controls.set_eq_band(band, gain_db);
        self.eq.set_band(band, gain_db, None, None);
    }

    pub fn apply_sound_profile(&mut self, profile: SoundProfile) {
        self.controls.set_active_profile(profile.to_index() as u8);
        let gains = profile.target_eq_gains();
        for (i, &g) in gains.iter().enumerate() {
            self.eq.set_band(i, g, None, None);
            self.controls.eq_bands_raw[i].store(g.to_bits(), Ordering::Release);
            self.smoothed_eq[i] = g;
        }
        self.controls.eq_dirty.store(false, Ordering::Release);
        let (vb_mix, vb_drive) = profile.virtual_bass_params();
        self.controls.set_virtual_bass(vb_mix, vb_drive);
        self.controls.set_spatial_3d(profile.default_spatial_orbit(), 0.35);
        self.controls.set_crossfeed(profile.crossfeed_amount());
        if self.controls.anc_mode() == AncMode::Adaptive {
            self.controls.anc_reduction_db_raw.store(profile.noise_reduction_db().max(18.0).to_bits(), Ordering::Release);
        }
    }

    pub fn get_ai_understanding(&self) -> Option<&MusicUnderstanding> {
        self.latest_understanding.as_ref()
    }

    pub fn spatial_orbit_pan(&self) -> f32 {
        self.spatial_orbit.current_pan()
    }

    pub fn eq_gains(&self) -> [f32; NUM_BANDS] {
        self.eq.band_gains()
    }

    /// Real-time audio processing block: strictly zero heap allocations, lock-free!
    #[inline(always)]
    pub fn process_interleaved(&mut self, input: &[f32], output: &mut [f32]) {
        assert_eq!(input.len(), output.len());
        let num_frames = input.len() / 2;

        // Zero Silence Guarantee & Squelch Gate (< -66 dBFS)
        let mut block_peak = 0.0f32;
        for &s in input {
            let a = s.abs();
            if a > block_peak {
                block_peak = a;
            }
        }

        if block_peak < 0.0005 {
            self.noise_gate.reset();
            self.spatial_orbit.reset();
            self.dialogue.reset();
            self.virtual_bass.reset();
            self.eq.reset();
            self.limiter.reset();
            output.fill(0.0);
            return;
        }

        let is_bypassed = self.controls.is_bypass();
        self.crossfader.set_target(!is_bypassed);

        let master_gain = self.controls.master_gain();
        let anc_mode = self.controls.anc_mode();
        self.noise_gate.mode = anc_mode;
        self.noise_gate.enabled = self.controls.is_noise_cancellation();
        self.noise_gate.set_reduction_db(self.controls.anc_reduction_db());
        self.noise_gate.de_hum_enabled = self.controls.is_de_hum() || self.last_hum_detected || anc_mode == AncMode::DeepStudio;

        if self.controls.eq_dirty.swap(false, Ordering::AcqRel) {
            for b in 0..NUM_BANDS {
                let g = self.controls.eq_band(b);
                self.eq.set_band(b, g, None, None);
                self.smoothed_eq[b] = g;
            }
        }

        self.dialogue.set_amount(self.controls.dialogue_boost());
        let (vb_mix, vb_drive) = self.controls.virtual_bass();
        self.virtual_bass.mix = vb_mix;
        self.virtual_bass.drive = vb_drive;
        let (sp_amt, sp_speed) = self.controls.spatial_3d();
        self.spatial_orbit.amount = sp_amt;
        self.spatial_orbit.orbit_speed_hz = sp_speed;
        self.spatial_orbit.crossfeed_mix = self.controls.crossfeed();
        self.spatial_orbit.surround_width = self.controls.surround_width();

        for i in 0..num_frames {
            let in_l = input[i * 2];
            let in_r = input[i * 2 + 1];

            // 1. Multi-Band Spectral Wiener Noise Cancellation & De-Hum Shield
            let (clean_l, clean_r) = self.noise_gate.process_stereo(in_l, in_r);

            // 2. 8-Band Parametric EQ
            let (eq_l, eq_r) = self.eq.process_stereo(clean_l, clean_r);

            // 3. Speech & Dialogue Intelligibility Enhancement + De-Esser
            let (dia_l, dia_r) = self.dialogue.process_stereo(eq_l, eq_r);

            // 4. Psychoacoustic Virtual Bass Harmonic Exciter
            let (vb_l, vb_r) = self.virtual_bass.process_stereo(dia_l, dia_r);

            // 5. Dynamic Fractional-ITD 3D Spatial Vocal Orbit & Binaural Crossfeed
            let (sp_l, sp_r) = self.spatial_orbit.process_stereo(vb_l, vb_r);

            let wet_l = sp_l * master_gain;
            let wet_r = sp_r * master_gain;

            // 6. Click-Free Equal-Power Dry/Wet Crossfade
            let (cross_l, cross_r) = self.crossfader.process_stereo(in_l, in_r, wet_l, wet_r);

            // 7. True-Peak Lookahead Brickwall Limiter (-1.0 dBTP)
            let (out_l, out_r) = self.limiter.process_stereo(cross_l, cross_r);

            output[i * 2] = out_l;
            output[i * 2 + 1] = out_r;

            self.telemetry.push_pair(in_l, in_r, out_l, out_r);
            self.ai_window[self.ai_win_pos * 2] = in_l;
            self.ai_window[self.ai_win_pos * 2 + 1] = in_r;
            self.ai_win_pos = (self.ai_win_pos + 1) & 1023;
            self.sample_counter += 1;
            self.ai_counter += 1;
        }

        if self.sample_counter >= self.telemetry_interval {
            self.telemetry.set_anc_metrics(
                self.noise_gate.current_reduction_db(),
                self.noise_gate.estimated_snr_db(),
                self.last_hum_detected || self.controls.is_de_hum(),
            );
            self.latest_telemetry = self.telemetry.compute();
            self.sample_counter = 0;
        }

        // Neural Reasoning Core Analysis & EMA Smooth Adaptation (~6 Hz)
        if self.ai_counter >= self.ai_analysis_interval {
            // Copy contiguous 1024-frame chronological window onto stack without heap alloc
            let mut linear_buf = [0.0f32; 2048];
            let tail_frames = 1024 - self.ai_win_pos;
            let tail_samples = tail_frames * 2;
            linear_buf[..tail_samples].copy_from_slice(&self.ai_window[self.ai_win_pos * 2..]);
            if self.ai_win_pos > 0 {
                linear_buf[tail_samples..].copy_from_slice(&self.ai_window[..self.ai_win_pos * 2]);
            }
            let feat = self.feature_extractor.extract(&linear_buf);
            let und = self.ai_engine.analyze(&feat);
            self.last_hum_detected = und.hum_detected;

            if self.controls.is_auto_adaptive() {
                let dec = self.ai_engine.decide(&und);
                let alpha = 0.30f32;
                for b in 0..NUM_BANDS {
                    self.smoothed_eq[b] = self.smoothed_eq[b] * (1.0 - alpha) + dec.eq_target_db[b] * alpha;
                    self.eq.set_band(b, self.smoothed_eq[b], None, None);
                    self.controls.eq_bands_raw[b].store(self.smoothed_eq[b].to_bits(), Ordering::Release);
                }
                self.controls.set_virtual_bass(
                    vb_mix * (1.0 - alpha) + dec.virtual_bass_mix * alpha,
                    vb_drive * (1.0 - alpha) + dec.virtual_bass_drive * alpha,
                );
                self.controls.set_spatial_3d(
                    sp_amt * (1.0 - alpha) + dec.spatial_orbit_amount * alpha,
                    sp_speed * (1.0 - alpha) + dec.spatial_orbit_speed_hz * alpha,
                );
                self.controls.set_crossfeed(
                    self.controls.crossfeed() * (1.0 - alpha) + dec.crossfeed_amount * alpha,
                );
                self.controls.set_dialogue_boost(
                    self.controls.dialogue_boost() * (1.0 - alpha) + dec.dialogue_boost_amount * alpha,
                );
                if anc_mode == AncMode::Adaptive {
                    let cur_red = self.controls.anc_reduction_db();
                    let next_red = cur_red * (1.0 - alpha) + dec.anc_reduction_db * alpha;
                    self.controls.anc_reduction_db_raw.store(next_red.to_bits(), Ordering::Release);
                }
            }
            self.latest_understanding = Some(und);
            self.ai_counter = 0;
        }
    }

    pub fn get_telemetry(&self) -> AudioTelemetry {
        self.latest_telemetry
    }

    pub fn reset(&mut self) {
        self.noise_gate.reset();
        self.eq.reset();
        self.dialogue.reset();
        self.virtual_bass.reset();
        self.spatial_orbit.reset();
        self.limiter.reset();
        self.sample_counter = 0;
        self.ai_counter = 0;
        self.last_hum_detected = false;
    }
}
