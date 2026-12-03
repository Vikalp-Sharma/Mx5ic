use mx5ic_core::dsp::*;
use std::f32::consts::PI;

#[test]
fn test_biquad_flat_peaking() {
    let mut bq = Biquad::new();
    bq.set_params(FilterType::PeakingEQ, 48000.0, 1000.0, 0.0, 1.0);
    let out = bq.process(0.5);
    assert!((out - 0.5).abs() < 1e-4);
}

#[test]
fn test_parametric_eq_flat() {
    let mut eq = ParametricEq::new(48000.0);
    for i in 0..100 {
        let sample = (i as f32 * 0.1).sin();
        let (out_l, out_r) = eq.process_stereo(sample, sample);
        assert!((out_l - sample).abs() < 1e-3, "Mismatch at sample {}: in={}, out={}", i, sample, out_l);
        assert!((out_r - sample).abs() < 1e-3);
    }
}

#[test]
fn test_virtual_bass_harmonics() {
    let mut vb = VirtualBass::new(48000.0);
    vb.drive = 2.5;
    vb.mix = 0.5;

    let mut max_out = 0.0f32;
    for i in 0..1000 {
        let t = i as f32 / 48000.0;
        let s = (2.0 * PI * 50.0 * t).sin();
        let (out_l, _) = vb.process_stereo(s, s);
        if out_l.abs() > max_out {
            max_out = out_l.abs();
        }
    }
    assert!(max_out > 1.05, "Virtual bass did not generate expected harmonic energy");
}

#[test]
fn test_limiter_brickwall_clamping() {
    let mut limiter = TruePeakLimiter::new(48000.0, -1.0, 2.0);
    let ceiling = 10.0f32.powf(-1.0 / 20.0);

    for i in 0..1000 {
        let t = i as f32 / 48000.0;
        let hot_sample = 4.0 * (2.0 * PI * 1000.0 * t).sin();
        let (out_l, out_r) = limiter.process_stereo(hot_sample, hot_sample);
        assert!(out_l.abs() <= ceiling + 1e-4, "Left overshoot: {} > {}", out_l.abs(), ceiling);
        assert!(out_r.abs() <= ceiling + 1e-4, "Right overshoot: {} > {}", out_r.abs(), ceiling);
    }
}

#[test]
fn test_crossfade_equal_power() {
    let mut fader = EqualPowerCrossfader::new(48000.0, 10.0);
    fader.set_target(false);

    let mut min_power = 10.0f32;
    for _ in 0..480 {
        let (out_l, _) = fader.process_stereo(1.0, 1.0, 1.0, 1.0);
        if out_l < min_power {
            min_power = out_l;
        }
    }
    assert!(min_power >= 0.99, "Crossfade volume dip detected: {}", min_power);
}

#[test]
fn test_spatial_vocal_orbit_zero_echo_and_3d_panning() {
    let mut orbit = SpatialVocalOrbit::new(48000.0);
    orbit.amount = 0.8;
    orbit.orbit_speed_hz = 0.5;

    let mut echo_zone_energy = 0.0f32;
    for i in 0..48000 {
        let input = if i < 500 {
            (2.0 * PI * 1000.0 * (i as f32 / 48000.0)).sin()
        } else {
            0.0
        };
        let (out_l, out_r) = orbit.process_stereo(input, input);
        if i > 1500 {
            echo_zone_energy += out_l.abs() + out_r.abs();
        }
    }
    assert!(echo_zone_energy < 1e-6, "Audible echo detected at t > 30ms! Energy: {}", echo_zone_energy);

    orbit.reset();
    let mut left_dominant = 0;
    let mut right_dominant = 0;
    for i in 0..48000 {
        let t = i as f32 / 48000.0;
        let s = (2.0 * PI * 440.0 * t).sin();
        let (out_l, out_r) = orbit.process_stereo(s, s);
        if out_l.abs() > out_r.abs() * 1.15 {
            left_dominant += 1;
        } else if out_r.abs() > out_l.abs() * 1.15 {
            right_dominant += 1;
        }
    }
    assert!(left_dominant > 2000 && right_dominant > 2000);
}

#[test]
fn test_spatial_orbit_mono_null_compatibility() {
    let mut orbit = SpatialVocalOrbit::new(48000.0);
    orbit.amount = 0.6;

    let mut max_comb_deviation = 0.0f32;
    for i in 0..24000 {
        let t = i as f32 / 48000.0;
        let s = (2.0 * PI * 800.0 * t).sin();
        let (l, r) = orbit.process_stereo(s, s);
        let mono_sum = (l + r) * 0.7071;
        let diff = (mono_sum - s * 0.7071).abs();
        if diff > max_comb_deviation {
            max_comb_deviation = diff;
        }
    }
    assert!(max_comb_deviation < 1.5, "Excessive mono cancellation: {}", max_comb_deviation);
}

#[test]
fn test_dialogue_formant_boost_and_de_essing() {
    let mut dia = DialogueEnhancer::new(48000.0);
    dia.set_amount(0.8);

    let mut max_formant = 0.0f32;
    for i in 0..1000 {
        let t = i as f32 / 48000.0;
        let s = (2.0 * PI * 2400.0 * t).sin();
        let (out_l, _) = dia.process_stereo(s, s);
        if out_l.abs() > max_formant {
            max_formant = out_l.abs();
        }
    }
    assert!(max_formant > 1.25);

    let mut sibilance_out = 0.0f32;
    for i in 0..1000 {
        let t = i as f32 / 48000.0;
        let s = 1.5 * (2.0 * PI * 6500.0 * t).sin();
        let (out_l, _) = dia.process_stereo(s, s);
        sibilance_out = out_l.abs();
    }
    assert!(sibilance_out < 1.45);
}

#[test]
fn test_sound_profiles_and_spatial_surround_modes() {
    for profile in SoundProfile::ALL {
        let eq = profile.target_eq_gains();
        assert_eq!(eq.len(), 8);
        let (vb_mix, vb_drive) = profile.virtual_bass_params();
        assert!(vb_mix >= 0.0 && vb_mix <= 1.0);
        assert!(vb_drive >= 1.0 && vb_drive <= 4.0);
        assert!(profile.default_spatial_orbit() >= 0.0 && profile.default_spatial_orbit() <= 1.0);
        assert!(profile.crossfeed_amount() >= 0.0 && profile.crossfeed_amount() <= 1.0);
    }
}

#[test]
fn test_adaptive_noise_gate_suppression_and_transparency() {
    let mut gate = AdaptiveNoiseGate::new(48000.0);
    gate.set_threshold_db(-50.0);
    gate.set_reduction_db(18.0);

    // 1. Quiet noise signal (-66 dBFS: amplitude 0.0005 at 1 kHz)
    let low_amp = 0.0005f32;
    let mut gated_max = 0.0f32;
    for i in 0..4800 {
        let t = i as f32 / 48000.0;
        let s = low_amp * (2.0 * PI * 1000.0 * t).sin();
        let (l, _) = gate.process_stereo(s, s);
        if i > 2400 && l.abs() > gated_max {
            gated_max = l.abs();
        }
    }
    assert!(gated_max < low_amp * 0.35, "Noise gate failed to suppress noise: {}", gated_max);

    // 2. Strong musical signal (-6 dBFS at 1 kHz): near-unity transparency
    let signal_amp = 0.5f32;
    let mut opened_max = 0.0f32;
    for i in 0..4800 {
        let t = i as f32 / 48000.0;
        let s = signal_amp * (2.0 * PI * 1000.0 * t).sin();
        let (l, _) = gate.process_stereo(s, s);
        if i > 2400 && l.abs() > opened_max {
            opened_max = l.abs();
        }
    }
    assert!((opened_max - signal_amp).abs() < 0.025, "ANC transparency error: {}", (opened_max - signal_amp).abs());

    // 3. Subsonic rumble rejection (8 Hz)
    let mut rumble_max = 0.0f32;
    for i in 0..4800 {
        let t = i as f32 / 48000.0;
        let s = 0.5 * (2.0 * PI * 8.0 * t).sin();
        let (l, _) = gate.process_stereo(s, s);
        if i > 2400 && l.abs() > rumble_max {
            rumble_max = l.abs();
        }
    }
    assert!(rumble_max < 0.12, "High-pass failed to block 8 Hz rumble: {}", rumble_max);
}

#[test]
fn test_spectral_multiband_dehum_and_band_isolation() {
    let mut gate = AdaptiveNoiseGate::new(48000.0);
    gate.set_mode(AncMode::DeepStudio);

    // 50 Hz mains hum should be surgically suppressed by the narrow Q=14 de-hum notch
    let mut hum_out_max = 0.0f32;
    for i in 0..12000 {
        let t = i as f32 / 48000.0;
        let hum = 0.4 * (2.0 * PI * 50.0 * t).sin();
        let (l, _) = gate.process_stereo(hum, hum);
        if i > 8000 && l.abs() > hum_out_max {
            hum_out_max = l.abs();
        }
    }
    assert!(hum_out_max < 0.05, "50 Hz mains hum was not notched out cleanly: {}", hum_out_max);

    // Musical 100 Hz kick signal should still pass cleanly without collapsing
    gate.reset();
    let mut kick_out_max = 0.0f32;
    for i in 0..8000 {
        let t = i as f32 / 48000.0;
        let kick = 0.5 * (2.0 * PI * 90.0 * t).sin();
        let (l, _) = gate.process_stereo(kick, kick);
        if i > 4000 && l.abs() > kick_out_max {
            kick_out_max = l.abs();
        }
    }
    assert!(kick_out_max > 0.35, "90 Hz musical bass suffered collateral notch loss: {}", kick_out_max);
}

#[test]
fn test_ai_music_understanding_and_reasoning_trace() {
    use mx5ic_core::ai::{FeatureExtractor, MusicGenre, MusicIntelligenceEngine};

    let extractor = FeatureExtractor::new(48000.0);
    let engine = MusicIntelligenceEngine::new(48000.0);

    let mut buffer = vec![0.0f32; 2048];
    for i in 0..1024 {
        let t = i as f32 / 48000.0;
        let bass = 0.65 * (2.0 * PI * 55.0 * t).sin();
        let air = 0.22 * (2.0 * PI * 12000.0 * t).sin();
        buffer[i * 2] = bass + air;
        buffer[i * 2 + 1] = bass - air;
    }

    let feat = extractor.extract(&buffer);
    let understanding = engine.analyze(&feat);
    let decision = engine.decide(&understanding);

    assert!(
        understanding.primary_genre == MusicGenre::EDM
            || understanding.primary_genre == MusicGenre::HipHop
            || understanding.primary_genre == MusicGenre::Pop,
        "Unexpected genre classification: {:?}",
        understanding.primary_genre
    );
    assert!(!understanding.reasoning.rationale.is_empty());
    assert!(!understanding.reasoning.step1_scene.is_empty());
    assert!(decision.anc_reduction_db >= 10.0);
    assert!(decision.virtual_bass_mix > 0.20);
}

#[test]
fn test_silence_is_absolutely_silent() {
    use mx5ic_core::pipeline::{EngineConfig, EngineControls, EnginePipeline};
    use std::sync::Arc;

    let controls = Arc::new(EngineControls::new());
    let mut pipeline = EnginePipeline::new(EngineConfig::default(), controls);
    let input = vec![0.0f32; 256];
    let mut output = vec![0.0f32; 256];

    for _ in 0..(48000 / 128) {
        pipeline.process_interleaved(&input, &mut output);
        for &s in &output {
            assert_eq!(s, 0.0f32, "Audio pipeline generated non-zero output during digital silence: {}", s);
        }
    }
}

#[test]
fn test_model_suite_discovery_and_manifest() {
    use mx5ic_core::ai::ModelSuiteManager;

    let manifest = ModelSuiteManager::discover_and_load().expect("Failed to discover Deep AI Model Suite");
    assert!(manifest.is_complete);
    assert!(manifest.total_size_mb >= 500.0);
    assert!(manifest.loaded_models.len() >= 6);
}
