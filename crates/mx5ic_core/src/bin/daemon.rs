use std::env;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use mx5ic_core::dsp::{AncMode, SoundProfile};
use mx5ic_core::pipeline::{EngineConfig, EngineControls, EnginePipeline, EnhancerMode};
use mx5ic_core::pipewire::PipeWireManager;
use mx5ic_core::receiver::{PhoneAudioReceiver, DEFAULT_STREAMING_PORT};
use rtrb::RingBuffer;

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut port = DEFAULT_STREAMING_PORT;
    let mut anc_mode = AncMode::Adaptive;
    let mut profile = SoundProfile::CinemaSurround3D;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--port" if i + 1 < args.len() => {
                if let Ok(p) = args[i + 1].parse::<u16>() {
                    port = p;
                }
                i += 1;
            }
            "--anc" if i + 1 < args.len() => {
                anc_mode = match args[i + 1].as_str() {
                    "off" => AncMode::Off,
                    "light" => AncMode::Light,
                    "deep" | "studio" => AncMode::DeepStudio,
                    _ => AncMode::Adaptive,
                };
                i += 1;
            }
            "--profile" if i + 1 < args.len() => {
                if let Ok(idx) = args[i + 1].parse::<usize>() {
                    profile = SoundProfile::from_index(idx);
                }
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }

    println!("==================================================================");
    println!("      Mx5ic v2 Audio Core Daemon (Spectral ANC + AI Reasoning)    ");
    println!("==================================================================");

    let running = Arc::new(AtomicBool::new(true));

    // 1. Initialize PipeWire Isolated Virtual Sink
    let mut pw_manager = PipeWireManager::new();
    if let Err(e) = pw_manager.create_isolated_sink() {
        eprintln!("[!] Warning initializing virtual sink: {}", e);
    }

    // 2. Wire Lock-Free Phone UDP Audio Receiver -> RingBuffer
    let (producer, mut consumer) = RingBuffer::<f32>::new(48000 * 2);
    let mut receiver = PhoneAudioReceiver::new(port);
    if let Err(e) = receiver.start(producer) {
        eprintln!("[!] Phone UDP receiver skipped ({}): continuing local DSP daemon.", e);
    }

    // 3. Initialize Engine Pipeline & Controls
    let controls = Arc::new(EngineControls::new());
    controls.set_anc_mode(anc_mode);
    let config = EngineConfig {
        sample_rate: 48000.0,
        block_size: 128,
        mode: EnhancerMode::Studio,
    };
    let mut pipeline = EnginePipeline::new(config, controls.clone());
    pipeline.apply_sound_profile(profile);

    println!("[+] Mx5ic v2 Core Engine RUNNING (Profile: {} | ANC: {}).", profile.name(), anc_mode.name());
    println!("[+] Limiter: -1.00 dBTP True-Peak | Virtual Sink: Mx5ic_Sink");
    println!("------------------------------------------------------------------");

    let block_samples = 256; // 128 stereo frames
    let mut in_buf = vec![0.0f32; block_samples];
    let mut out_buf = vec![0.0f32; block_samples];

    let mut tick = 0usize;
    let start_instant = Instant::now();

    while running.load(Ordering::Acquire) {
        let mut received = 0usize;
        while received < block_samples {
            match consumer.pop() {
                Ok(sample) => {
                    in_buf[received] = sample;
                    received += 1;
                }
                Err(_) => break,
            }
        }
        if received < block_samples {
            in_buf[received..].fill(0.0);
        }

        pipeline.process_interleaved(&in_buf, &mut out_buf);

        tick += 1;
        if tick % 187 == 0 {
            let tel = pipeline.get_telemetry();
            let elapsed = start_instant.elapsed().as_secs();
            let bypass_str = if controls.is_bypass() { "BYPASS" } else { "ACTIVE" };
            let (vb_mix, _) = controls.virtual_bass();
            let (spat, _) = controls.spatial_3d();

            print!(
                "\r[T+{:04}s] {} | Peak {:>5.1}dB | ANC -{:>4.1}dB | SNR {:>4.1}dB | VB {:>3.0}% | 3D {:>3.0}%",
                elapsed,
                bypass_str,
                tel.peak_db,
                tel.anc_reduction_db,
                tel.estimated_snr_db,
                vb_mix * 100.0,
                spat * 100.0
            );
            let _ = std::io::Write::flush(&mut std::io::stdout());
        }

        thread::sleep(Duration::from_millis(2));
    }

    receiver.stop();
    pw_manager.destroy_sink();
    println!("\n[+] Engine shutdown cleanly.");
}
