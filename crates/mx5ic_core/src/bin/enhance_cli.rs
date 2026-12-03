use std::env;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::Arc;
use mx5ic_core::dsp::{AncMode, SoundProfile};
use mx5ic_core::pipeline::{EngineConfig, EngineControls, EnginePipeline, EnhancerMode};

struct WavData {
    sample_rate: u32,
    #[allow(dead_code)]
    channels: u16,
    samples: Vec<f32>,
}

fn read_wav(path: &str) -> Result<WavData, String> {
    let mut file = File::open(path).map_err(|e| format!("Cannot open {}: {}", path, e))?;
    let mut header = [0u8; 12];
    file.read_exact(&mut header).map_err(|e| format!("Error reading header: {}", e))?;
    if &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return Err("Invalid WAV file: missing RIFF/WAVE header".to_string());
    }

    let mut sample_rate = 48000u32;
    let mut channels = 2u16;
    let mut bits_per_sample = 16u16;
    let mut audio_format = 1u16;
    let mut pcm_bytes = Vec::new();

    loop {
        let mut chunk_header = [0u8; 8];
        if file.read_exact(&mut chunk_header).is_err() {
            break;
        }
        let chunk_id = &chunk_header[0..4];
        let chunk_size = u32::from_le_bytes(chunk_header[4..8].try_into().unwrap()) as usize;

        if chunk_id == b"fmt " {
            let mut fmt_buf = vec![0u8; chunk_size];
            file.read_exact(&mut fmt_buf).map_err(|e| format!("Error reading fmt: {}", e))?;
            audio_format = u16::from_le_bytes(fmt_buf[0..2].try_into().unwrap());
            channels = u16::from_le_bytes(fmt_buf[2..4].try_into().unwrap());
            sample_rate = u32::from_le_bytes(fmt_buf[4..8].try_into().unwrap());
            bits_per_sample = u16::from_le_bytes(fmt_buf[14..16].try_into().unwrap());
        } else if chunk_id == b"data" {
            pcm_bytes.resize(chunk_size, 0);
            file.read_exact(&mut pcm_bytes).map_err(|e| format!("Error reading data: {}", e))?;
            break;
        } else {
            file.seek(SeekFrom::Current(chunk_size as i64)).map_err(|e| format!("Seek error: {}", e))?;
        }
    }

    let mut samples = Vec::new();
    if audio_format == 1 && bits_per_sample == 16 {
        for chunk in pcm_bytes.chunks_exact(2) {
            samples.push(i16::from_le_bytes(chunk.try_into().unwrap()) as f32 / 32768.0);
        }
    } else if audio_format == 3 && bits_per_sample == 32 {
        for chunk in pcm_bytes.chunks_exact(4) {
            samples.push(f32::from_le_bytes(chunk.try_into().unwrap()));
        }
    } else {
        return Err(format!("Unsupported WAV format: audio_format={}, bits={}", audio_format, bits_per_sample));
    }

    if channels == 1 {
        let mut stereo = Vec::with_capacity(samples.len() * 2);
        for s in samples {
            stereo.push(s);
            stereo.push(s);
        }
        return Ok(WavData { sample_rate, channels: 2, samples: stereo });
    }

    Ok(WavData { sample_rate, channels, samples })
}

fn write_wav_16bit(path: &str, sample_rate: u32, samples: &[f32]) -> Result<(), String> {
    let file = File::create(path).map_err(|e| format!("Cannot create {}: {}", path, e))?;
    let mut writer = std::io::BufWriter::with_capacity(128 * 1024, file);
    let channels = 2u16;
    let bits_per_sample = 16u16;
    let byte_rate = sample_rate * (channels as u32) * (bits_per_sample as u32) / 8;
    let block_align = channels * bits_per_sample / 8;
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;

    writer.write_all(b"RIFF").map_err(|e| e.to_string())?;
    writer.write_all(&riff_size.to_le_bytes()).map_err(|e| e.to_string())?;
    writer.write_all(b"WAVE").map_err(|e| e.to_string())?;

    writer.write_all(b"fmt ").map_err(|e| e.to_string())?;
    writer.write_all(&16u32.to_le_bytes()).map_err(|e| e.to_string())?;
    writer.write_all(&1u16.to_le_bytes()).map_err(|e| e.to_string())?;
    writer.write_all(&channels.to_le_bytes()).map_err(|e| e.to_string())?;
    writer.write_all(&sample_rate.to_le_bytes()).map_err(|e| e.to_string())?;
    writer.write_all(&byte_rate.to_le_bytes()).map_err(|e| e.to_string())?;
    writer.write_all(&block_align.to_le_bytes()).map_err(|e| e.to_string())?;
    writer.write_all(&bits_per_sample.to_le_bytes()).map_err(|e| e.to_string())?;

    writer.write_all(b"data").map_err(|e| e.to_string())?;
    writer.write_all(&data_bytes.to_le_bytes()).map_err(|e| e.to_string())?;

    let mut byte_buffer = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        let val = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        byte_buffer.extend_from_slice(&val.to_le_bytes());
    }
    writer.write_all(&byte_buffer).map_err(|e| e.to_string())?;
    writer.flush().map_err(|e| e.to_string())?;
    Ok(())
}

fn compute_audio_stats(samples: &[f32]) -> (f32, f32, f32) {
    let mut sum_sq = 0.0f32;
    let mut peak = 0.0f32;
    let mut side_sq = 0.0f32;
    let mut mid_sq = 0.0f32;

    let frames = samples.len() / 2;
    for i in 0..frames {
        let l = samples[i * 2];
        let r = samples[i * 2 + 1];
        let a = l.abs().max(r.abs());
        if a > peak { peak = a; }
        sum_sq += l * l + r * r;
        let mid = (l + r) * 0.5;
        let side = (l - r) * 0.5;
        mid_sq += mid * mid;
        side_sq += side * side;
    }

    let rms = (sum_sq / (samples.len() as f32).max(1.0)).sqrt();
    let stereo_ratio = if mid_sq > 1e-6 { (side_sq / mid_sq).sqrt() } else { 0.0 };
    (rms, peak, stereo_ratio)
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        eprintln!("Mx5ic v2 Autonomous AI Audio Enhancer CLI");
        eprintln!("Usage: {} <input.wav> <output.wav> [--studio] [--anc off|light|adaptive|deep] [--profile 0..6] [--no-ai] [--dehum]", args[0]);
        std::process::exit(1);
    }

    let input_path = &args[1];
    let output_path = &args[2];
    let mode = if args.iter().any(|a| a == "--studio") { EnhancerMode::Studio } else { EnhancerMode::Live };
    let auto_ai = !args.iter().any(|a| a == "--no-ai");
    let force_dehum = args.iter().any(|a| a == "--dehum");

    let mut anc_mode = AncMode::Adaptive;
    let mut profile_opt: Option<SoundProfile> = None;
    let mut idx = 3;
    while idx < args.len() {
        if args[idx] == "--anc" && idx + 1 < args.len() {
            anc_mode = match args[idx + 1].as_str() {
                "off" => AncMode::Off,
                "light" => AncMode::Light,
                "deep" | "studio" => AncMode::DeepStudio,
                _ => AncMode::Adaptive,
            };
            idx += 1;
        } else if args[idx] == "--profile" && idx + 1 < args.len() {
            if let Ok(p) = args[idx + 1].parse::<usize>() {
                profile_opt = Some(SoundProfile::from_index(p));
            }
            idx += 1;
        }
        idx += 1;
    }

    println!("==================================================================");
    println!("   Mx5ic v2 AI: Spectral ANC & Neural Reasoning Mastering CLI     ");
    println!("==================================================================");
    println!("[*] Loading input audio: {}", input_path);

    let wav = match read_wav(input_path) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("[!] Error reading WAV: {}", e);
            std::process::exit(1);
        }
    };

    let duration_sec = (wav.samples.len() / 2) as f32 / wav.sample_rate as f32;
    println!("    - Sample Rate : {} Hz | Duration: {:.2}s ({} frames)", wav.sample_rate, duration_sec, wav.samples.len() / 2);

    let (in_rms, in_peak, in_width) = compute_audio_stats(&wav.samples);
    println!("    - Input RMS   : {:.2} dBFS | Input Peak: {:.2} dBFS", 20.0 * in_rms.max(1e-5).log10(), 20.0 * in_peak.max(1e-5).log10());
    println!("    - ANC Mode    : {} | Auto-AI Reasoning: {} | De-Hum: {}", anc_mode.name(), auto_ai, force_dehum);

    let controls = Arc::new(EngineControls::new());
    controls.set_auto_adaptive(auto_ai);
    controls.set_anc_mode(anc_mode);
    if force_dehum {
        controls.set_de_hum(true);
    }

    let config = EngineConfig {
        sample_rate: wav.sample_rate as f32,
        block_size: 256,
        mode,
    };

    let mut pipeline = EnginePipeline::new(config, controls.clone());
    if let Some(p) = profile_opt {
        pipeline.apply_sound_profile(p);
    }

    let mut enhanced_samples = vec![0.0f32; wav.samples.len()];
    let block_size = 256;
    let total_frames = wav.samples.len() / 2;
    let mut processed_frames = 0;
    let mut last_rationale = String::new();

    println!("\n[*] Processing stream with Multi-Band Spectral ANC + Neural Reasoning...");
    while processed_frames < total_frames {
        let chunk_frames = (total_frames - processed_frames).min(block_size);
        let start_idx = processed_frames * 2;
        let end_idx = start_idx + chunk_frames * 2;

        pipeline.process_interleaved(&wav.samples[start_idx..end_idx], &mut enhanced_samples[start_idx..end_idx]);
        processed_frames += chunk_frames;

        if let Some(und) = pipeline.get_ai_understanding() {
            if und.reasoning.rationale != last_rationale {
                println!("  [@{:.2}s] {}", (processed_frames as f32 / wav.sample_rate as f32), und.reasoning.rationale);
                last_rationale = und.reasoning.rationale.clone();
            }
        }
    }

    println!("\n[*] Writing enhanced audio to: {}", output_path);
    if let Err(e) = write_wav_16bit(output_path, wav.sample_rate, &enhanced_samples) {
        eprintln!("[!] Error writing output WAV: {}", e);
        std::process::exit(1);
    }

    let (out_rms, out_peak, out_width) = compute_audio_stats(&enhanced_samples);
    let tel = pipeline.get_telemetry();
    let width_gain_pct = if in_width > 1e-4 { ((out_width - in_width) / in_width) * 100.0 } else { 0.0 };

    println!("==================================================================");
    println!("               Mx5ic v2 Mastering Verification Report             ");
    println!("==================================================================");
    println!("  - Output RMS        : {:.2} dBFS ({:.4})", 20.0 * out_rms.max(1e-5).log10(), out_rms);
    println!("  - Output Peak       : {:.2} dBFS ({:.4}) [Clamped <= -1.0 dBTP]", 20.0 * out_peak.max(1e-5).log10(), out_peak);
    println!("  - Stereo 3D Width   : {:.3} -> {:.3} ({:+.1}%)", in_width, out_width, width_gain_pct);
    println!("  - Spectral ANC      : -{:.1} dB Applied | Est. SNR: {:.1} dB | Hum: {}", tel.anc_reduction_db, tel.estimated_snr_db, tel.hum_detected);
    println!("==================================================================");
}
