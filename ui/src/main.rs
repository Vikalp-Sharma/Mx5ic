mod font_atlas;
mod ui_renderer;

use std::ffi::CString;
use std::io::Write;
use std::sync::Arc;
use std::time::Instant;

use glfw::{Action, Context, Key, MouseButton};
use mx5ic_core::dsp::{AncMode, SoundProfile, NUM_BANDS, NUM_SPECTRUM_BANDS};
use mx5ic_core::pipeline::{EngineConfig, EngineControls, EnginePipeline, EnhancerMode};

use ui_renderer::{compile_program, UiRenderer};

const BASE_W: f32 = 1280.0;
const BASE_H: f32 = 760.0;

#[derive(Clone, Copy)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    fn center_vec4(self) -> [f32; 4] {
        [self.x + self.w * 0.5, self.y + self.h * 0.5, self.w * 0.5, self.h * 0.5]
    }
    fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragTarget {
    None,
    Slider(usize),
    EqBand(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DemoSource {
    EdmDrop,
    PopVocal,
    HumAndHissAnc,
    PodcastSpeech,
}

impl DemoSource {
    fn next(self) -> Self {
        match self {
            Self::EdmDrop => Self::PopVocal,
            Self::PopVocal => Self::HumAndHissAnc,
            Self::HumAndHissAnc => Self::PodcastSpeech,
            Self::PodcastSpeech => Self::EdmDrop,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::EdmDrop => "Source: EDM Synth",
            Self::PopVocal => "Source: Pop Vocal",
            Self::HumAndHissAnc => "Source: 50Hz Hum+Hiss",
            Self::PodcastSpeech => "Source: Clean Speech",
        }
    }
}

fn generate_demo_block(source: DemoSource, elapsed: f32, out: &mut [f32]) {
    let pi2 = 2.0 * std::f32::consts::PI;
    for i in 0..(out.len() / 2) {
        let t = elapsed + (i as f32 / 48000.0);
        let (l, r) = match source {
            DemoSource::EdmDrop => {
                let sub = 0.44 * (pi2 * 56.0 * t).sin() + 0.14 * (pi2 * 112.0 * t).sin();
                let kick = 0.25 * (t * 2.2).sin().abs().powi(6) * (pi2 * 64.0 * t).sin();
                let synth = 0.20 * (pi2 * 440.0 * t).sin() * (0.5 + 0.5 * (t * 4.0).sin());
                let air = 0.12 * (pi2 * 10500.0 * t).sin();
                (sub + kick + synth + air, sub + kick + synth - air * 0.9)
            }
            DemoSource::PopVocal => {
                let bass = 0.28 * (pi2 * 65.0 * t).sin();
                let voc = 0.36 * ((pi2 * 320.0 * t).sin() + 0.45 * (pi2 * 960.0 * t).sin()) * (0.6 + 0.4 * (t * 2.5).sin());
                let pad = 0.16 * (pi2 * 1800.0 * t).sin();
                (bass + voc + pad * 0.6, bass + voc - pad * 0.5)
            }
            DemoSource::HumAndHissAnc => {
                // Intentionally injects 50Hz AC mains hum + broadband high-frequency hiss beneath vocals
                let hum = 0.22 * (pi2 * 50.0 * t).sin() + 0.08 * (pi2 * 100.0 * t).sin();
                let n1 = ((t * 19381.0).sin() * 43758.5453).fract() * 0.06;
                let n2 = ((t * 31991.0).cos() * 21983.123).fract() * 0.06;
                let voc = 0.28 * (pi2 * 520.0 * t).sin() * (t * 1.4).sin().max(0.0);
                (hum + voc + n1, hum + voc + n2)
            }
            DemoSource::PodcastSpeech => {
                let cadence = ((t * 2.4).sin() > -0.1) as i32 as f32;
                let sp = cadence * (0.34 * (pi2 * 185.0 * t).sin() + 0.22 * (pi2 * 1450.0 * t).sin() + 0.12 * (pi2 * 2600.0 * t).sin());
                (sp, sp * 0.97)
            }
        };
        out[i * 2] = l;
        out[i * 2 + 1] = r;
    }
}

fn gain_to_db(g: f32) -> f32 {
    20.0 * g.max(1e-4).log10()
}

fn db_to_gain(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let headless = args.iter().any(|a| a == "--headless" || a == "--bench");
    let screenshot_path = args.windows(2).find(|w| w[0] == "--screenshot").map(|w| w[1].clone());

    println!("==================================================================");
    println!("   Mx5ic v2 — Apple Liquid Glass Neural Spatial Audio Studio      ");
    println!("==================================================================");

    let mut glfw = glfw::init(glfw::fail_on_errors).expect("Failed to initialize GLFW");
    glfw.window_hint(glfw::WindowHint::ContextVersion(3, 3));
    glfw.window_hint(glfw::WindowHint::OpenGlProfile(glfw::OpenGlProfileHint::Core));
    glfw.window_hint(glfw::WindowHint::Resizable(true));
    if headless || screenshot_path.is_some() {
        glfw.window_hint(glfw::WindowHint::Visible(false));
    }

    let (mut window, events) = glfw
        .create_window(BASE_W as u32, BASE_H as u32, "Mx5ic v2 — Liquid Glass AI Audio Studio", glfw::WindowMode::Windowed)
        .expect("Failed to create GLFW window");

    window.set_key_polling(true);
    window.set_mouse_button_polling(true);
    window.set_cursor_pos_polling(true);
    window.make_current();
    glfw.set_swap_interval(glfw::SwapInterval::Sync(1));

    gl::load_with(|s| glfw.get_proc_address_raw(s));

    // Audio DSP Engine setup
    let controls = Arc::new(EngineControls::new());
    controls.set_anc_mode(AncMode::Adaptive);
    let config = EngineConfig {
        sample_rate: 48000.0,
        block_size: 128,
        mode: EnhancerMode::Studio,
    };
    let mut pipeline = EnginePipeline::new(config, controls.clone());
    pipeline.apply_sound_profile(SoundProfile::CinemaSurround3D);

    // Shaders
    let embedded_frag = include_str!("shaders/liquid_glass.frag");
    let frag_src = std::fs::read_to_string("ui/src/shaders/liquid_glass.frag")
        .or_else(|_| std::fs::read_to_string("shaders/liquid_glass.frag"))
        .or_else(|_| std::fs::read_to_string("/usr/share/mx5ic/shaders/liquid_glass.frag"))
        .unwrap_or_else(|_| embedded_frag.to_string());
    let vert_src = "#version 330 core\nlayout (location = 0) in vec2 aPos;\nvoid main() { gl_Position = vec4(aPos, 0.0, 1.0); }\n";
    let glass_prog = compile_program(vert_src, &frag_src);

    let quad_verts: [f32; 12] = [-1.0, 1.0, -1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, 1.0, 1.0];
    let (mut quad_vao, mut quad_vbo) = (0, 0);
    unsafe {
        gl::GenVertexArrays(1, &mut quad_vao);
        gl::GenBuffers(1, &mut quad_vbo);
        gl::BindVertexArray(quad_vao);
        gl::BindBuffer(gl::ARRAY_BUFFER, quad_vbo);
        gl::BufferData(
            gl::ARRAY_BUFFER,
            (quad_verts.len() * std::mem::size_of::<f32>()) as isize,
            quad_verts.as_ptr() as *const _,
            gl::STATIC_DRAW,
        );
        gl::VertexAttribPointer(0, 2, gl::FLOAT, gl::FALSE, 8, std::ptr::null());
        gl::EnableVertexAttribArray(0);
    }

    let u_loc = |name: &str| -> i32 {
        unsafe { gl::GetUniformLocation(glass_prog, CString::new(name).unwrap().as_ptr()) }
    };
    let u_res = u_loc("u_resolution");
    let u_time = u_loc("u_time");
    let u_ptr = u_loc("u_pointer");
    let u_audio = u_loc("u_audio_rms");
    let u_byp = u_loc("u_bypass");
    let u_spatial_amt = u_loc("u_spatial_amt");
    let u_orbit_pan = u_loc("u_orbit_pan");
    let u_anc_active = u_loc("u_anc_active");
    let u_cards = u_loc("u_cards");
    let u_radii_a = u_loc("u_radii_a");
    let u_radii_b = u_loc("u_radii_b");
    let u_stage_center = u_loc("u_stage_center");

    let mut ui = UiRenderer::new();

    // Fixed virtual 1280x760 Apple Liquid Glass grid geometry
    let card_top = Rect::new(24.0, 18.0, 1232.0, 56.0);
    let card_spec = Rect::new(24.0, 90.0, 372.0, 266.0);
    let card_eq = Rect::new(24.0, 372.0, 372.0, 296.0);
    let card_stage = Rect::new(414.0, 90.0, 452.0, 350.0);
    let card_ai = Rect::new(414.0, 456.0, 452.0, 212.0);
    let card_ctrl = Rect::new(884.0, 90.0, 372.0, 578.0);
    let card_dock = Rect::new(24.0, 684.0, 1232.0, 58.0);
    let stage_center = (card_stage.x + card_stage.w * 0.5, card_stage.y + 178.0);

    // Interactive Top Toolbar Hitboxes
    let btn_source = Rect::new(258.0, 29.0, 200.0, 34.0);
    let btn_anc_mode = Rect::new(632.0, 29.0, 198.0, 34.0);
    let btn_dehum = Rect::new(840.0, 29.0, 130.0, 34.0);
    let btn_auto_ai = Rect::new(980.0, 29.0, 124.0, 34.0);
    let btn_bypass = Rect::new(1114.0, 29.0, 126.0, 34.0);
    let btn_eq_reset = Rect::new(304.0, 386.0, 76.0, 24.0);
    let orb_hitbox = Rect::new(stage_center.0 - 46.0, stage_center.1 - 46.0, 92.0, 92.0);

    // Interactive 9 Right Acoustic Slider Hitboxes
    let mut slider_rects = [Rect::new(0.0, 0.0, 0.0, 0.0); 9];
    for s in 0..9 {
        let sy = card_ctrl.y + 62.0 + s as f32 * 56.0;
        slider_rects[s] = Rect::new(card_ctrl.x + 20.0, sy + 20.0, card_ctrl.w - 40.0, 24.0);
    }

    // Interactive 8 EQ Fader Columns
    let mut eq_rects = [Rect::new(0.0, 0.0, 0.0, 0.0); NUM_BANDS];
    for b in 0..NUM_BANDS {
        let col_x = card_eq.x + 20.0 + b as f32 * 42.5;
        eq_rects[b] = Rect::new(col_x, card_eq.y + 52.0, 32.0, 186.0);
    }

    // Bottom 7 Profile Dock Hitboxes
    let mut profile_rects = [Rect::new(0.0, 0.0, 0.0, 0.0); 7];
    let pill_w = 160.0;
    let pill_gap = 12.0;
    let dock_start_x = card_dock.x + (card_dock.w - (7.0 * pill_w + 6.0 * pill_gap)) * 0.5;
    for p_i in 0..7 {
        profile_rects[p_i] = Rect::new(dock_start_x + p_i as f32 * (pill_w + pill_gap), card_dock.y + 11.0, pill_w, 36.0);
    }

    let mut demo_source = DemoSource::EdmDrop;
    let start_time = Instant::now();
    let mut cursor_x = BASE_W * 0.5;
    let mut cursor_y = BASE_H * 0.5;
    let mut drag = DragTarget::None;
    let mut frame_count = 0usize;

    let mut audio_in = vec![0.0f32; 256];
    let mut audio_out = vec![0.0f32; 256];

    let apply_slider_value = |idx: usize, norm: f32, ctrls: &EngineControls| {
        let t = norm.clamp(0.0, 1.0);
        match idx {
            0 => ctrls.set_anc_reduction_db(t * 38.0),
            1 => {
                let (_, spd) = ctrls.spatial_3d();
                ctrls.set_spatial_3d(t, spd);
            }
            2 => {
                let (amt, _) = ctrls.spatial_3d();
                ctrls.set_spatial_3d(amt, 0.1 + t * 1.9);
            }
            3 => ctrls.set_crossfeed(t),
            4 => ctrls.set_surround_width(0.5 + t * 1.1),
            5 => {
                let (_, drv) = ctrls.virtual_bass();
                ctrls.set_virtual_bass(t, drv);
            }
            6 => {
                let (mix, _) = ctrls.virtual_bass();
                ctrls.set_virtual_bass(mix, 1.0 + t * 3.0);
            }
            7 => ctrls.set_dialogue_boost(t),
            8 => {
                let db = -12.0 + t * 18.0; // -12 .. +6 dB
                ctrls.set_master_gain(db_to_gain(db));
            }
            _ => {}
        }
    };

    while !window.should_close() {
        let (win_w, win_h) = window.get_size();
        let (fb_w, fb_h) = window.get_framebuffer_size();
        let sx = BASE_W / win_w.max(1) as f32;
        let sy = BASE_H / win_h.max(1) as f32;

        glfw.poll_events();
        for (_, event) in glfw::flush_messages(&events) {
            match event {
                glfw::WindowEvent::Key(Key::Escape, _, Action::Press, _) => window.set_should_close(true),
                glfw::WindowEvent::Key(Key::Space, _, Action::Press, _) => controls.set_bypass(!controls.is_bypass()),
                glfw::WindowEvent::Key(Key::N, _, Action::Press, _) => {
                    let next_m = AncMode::from_index(controls.anc_mode().to_index() + 1);
                    controls.set_anc_mode(next_m);
                }
                glfw::WindowEvent::Key(Key::H, _, Action::Press, _) => controls.set_de_hum(!controls.is_de_hum()),
                glfw::WindowEvent::Key(Key::A, _, Action::Press, _) => controls.set_auto_adaptive(!controls.is_auto_adaptive()),
                glfw::WindowEvent::Key(Key::S, _, Action::Press, _) => demo_source = demo_source.next(),
                glfw::WindowEvent::Key(Key::Num1, _, Action::Press, _) => pipeline.apply_sound_profile(SoundProfile::CinemaSurround3D),
                glfw::WindowEvent::Key(Key::Num2, _, Action::Press, _) => pipeline.apply_sound_profile(SoundProfile::ConcertHallLive),
                glfw::WindowEvent::Key(Key::Num3, _, Action::Press, _) => pipeline.apply_sound_profile(SoundProfile::VocalIntimacy),
                glfw::WindowEvent::Key(Key::Num4, _, Action::Press, _) => pipeline.apply_sound_profile(SoundProfile::ClubBassReflex),
                glfw::WindowEvent::Key(Key::Num5, _, Action::Press, _) => pipeline.apply_sound_profile(SoundProfile::NightAudiophile),
                glfw::WindowEvent::Key(Key::Num6, _, Action::Press, _) => pipeline.apply_sound_profile(SoundProfile::StudioReference),
                glfw::WindowEvent::Key(Key::Num7, _, Action::Press, _) => pipeline.apply_sound_profile(SoundProfile::HarmanConsumer),
                glfw::WindowEvent::CursorPos(x, y) => {
                    cursor_x = (x as f32 * sx).clamp(0.0, BASE_W);
                    cursor_y = (y as f32 * sy).clamp(0.0, BASE_H);
                    match drag {
                        DragTarget::Slider(idx) => {
                            let r = slider_rects[idx];
                            apply_slider_value(idx, (cursor_x - r.x) / r.w, &controls);
                        }
                        DragTarget::EqBand(b) => {
                            controls.set_auto_adaptive(false);
                            let r = eq_rects[b];
                            let norm = 1.0 - ((cursor_y - r.y) / r.h).clamp(0.0, 1.0);
                            controls.set_eq_band(b, (norm * 24.0) - 12.0);
                        }
                        DragTarget::None => {}
                    }
                }
                glfw::WindowEvent::MouseButton(MouseButton::Button1, Action::Press, _) => {
                    if btn_source.contains(cursor_x, cursor_y) {
                        demo_source = demo_source.next();
                    } else if btn_anc_mode.contains(cursor_x, cursor_y) {
                        let next_m = AncMode::from_index(controls.anc_mode().to_index() + 1);
                        controls.set_anc_mode(next_m);
                    } else if btn_dehum.contains(cursor_x, cursor_y) {
                        controls.set_de_hum(!controls.is_de_hum());
                    } else if btn_auto_ai.contains(cursor_x, cursor_y) {
                        controls.set_auto_adaptive(!controls.is_auto_adaptive());
                    } else if btn_bypass.contains(cursor_x, cursor_y) || orb_hitbox.contains(cursor_x, cursor_y) {
                        controls.set_bypass(!controls.is_bypass());
                    } else if btn_eq_reset.contains(cursor_x, cursor_y) {
                        controls.set_auto_adaptive(false);
                        for b in 0..NUM_BANDS {
                            controls.set_eq_band(b, 0.0);
                        }
                    } else {
                        let mut hit = false;
                        for (p_i, r) in profile_rects.iter().enumerate() {
                            if r.contains(cursor_x, cursor_y) {
                                pipeline.apply_sound_profile(SoundProfile::from_index(p_i));
                                hit = true;
                                break;
                            }
                        }
                        if !hit {
                            for (idx, r) in slider_rects.iter().enumerate() {
                                if r.contains(cursor_x, cursor_y) {
                                    drag = DragTarget::Slider(idx);
                                    apply_slider_value(idx, (cursor_x - r.x) / r.w, &controls);
                                    hit = true;
                                    break;
                                }
                            }
                        }
                        if !hit {
                            for (b, r) in eq_rects.iter().enumerate() {
                                if r.contains(cursor_x, cursor_y) {
                                    controls.set_auto_adaptive(false);
                                    drag = DragTarget::EqBand(b);
                                    let norm = 1.0 - ((cursor_y - r.y) / r.h).clamp(0.0, 1.0);
                                    controls.set_eq_band(b, (norm * 24.0) - 12.0);
                                    break;
                                }
                            }
                        }
                    }
                }
                glfw::WindowEvent::MouseButton(MouseButton::Button1, Action::Release, _) => {
                    drag = DragTarget::None;
                }
                _ => {}
            }
        }

        let elapsed = start_time.elapsed().as_secs_f32();
        generate_demo_block(demo_source, elapsed, &mut audio_in);
        pipeline.process_interleaved(&audio_in, &mut audio_out);

        let tel = pipeline.get_telemetry();
        let eq_gains = pipeline.eq_gains();
        let rms_lin = 10.0f32.powf((tel.rms_db / 20.0).clamp(-60.0, 0.0));
        let audio_rms = (rms_lin * 1.4).clamp(0.08, 0.98);
        let (sp_amt, sp_speed) = controls.spatial_3d();
        let (vb_mix, vb_drive) = controls.virtual_bass();
        let bypassed = controls.is_bypass();
        let anc_mode = controls.anc_mode();
        let active_profile = controls.active_profile() as usize;

        // Pass 1: Apple Liquid Glass Backdrop & Optical Specular Shader
        unsafe {
            gl::Viewport(0, 0, fb_w, fb_h);
            gl::ClearColor(0.02, 0.03, 0.06, 1.0);
            gl::Clear(gl::COLOR_BUFFER_BIT);

            gl::UseProgram(glass_prog);
            gl::Uniform2f(u_res, fb_w as f32, fb_h as f32);
            gl::Uniform1f(u_time, elapsed);
            gl::Uniform2f(u_ptr, cursor_x / BASE_W, cursor_y / BASE_H);
            gl::Uniform1f(u_audio, audio_rms);
            gl::Uniform1f(u_byp, if bypassed { 1.0 } else { 0.0 });
            gl::Uniform1f(u_spatial_amt, sp_amt);
            gl::Uniform1f(u_orbit_pan, pipeline.spatial_orbit_pan());
            gl::Uniform1f(u_anc_active, if controls.is_noise_cancellation() { 1.0 } else { 0.0 });

            let scale_x = fb_w as f32 / BASE_W;
            let scale_y = fb_h as f32 / BASE_H;
            let mut card_arr = [0.0f32; 28];
            let all_cards = [card_top, card_spec, card_eq, card_stage, card_ai, card_ctrl, card_dock];
            for (idx, c) in all_cards.iter().enumerate() {
                let v = c.center_vec4();
                card_arr[idx * 4] = v[0] * scale_x;
                card_arr[idx * 4 + 1] = v[1] * scale_y;
                card_arr[idx * 4 + 2] = v[2] * scale_x;
                card_arr[idx * 4 + 3] = v[3] * scale_y;
            }
            gl::Uniform4fv(u_cards, 7, card_arr.as_ptr());
            let avg_s = (scale_x + scale_y) * 0.5;
            gl::Uniform4f(u_radii_a, 24.0 * avg_s, 22.0 * avg_s, 22.0 * avg_s, 24.0 * avg_s);
            gl::Uniform3f(u_radii_b, 22.0 * avg_s, 22.0 * avg_s, 24.0 * avg_s);
            gl::Uniform2f(u_stage_center, stage_center.0 * scale_x, stage_center.1 * scale_y);

            gl::BindVertexArray(quad_vao);
            gl::DrawArrays(gl::TRIANGLES, 0, 6);
        }

        // Pass 2: Crisp Proportional Typography & Interactive Glass Controls
        ui.begin();

        let txt_primary = [0.97, 0.98, 1.0, 0.96];
        let txt_secondary = [0.74, 0.80, 0.90, 0.88];
        let txt_muted = [0.52, 0.60, 0.72, 0.80];
        let cyan = [0.16, 0.85, 0.96, 1.0];
        let violet = [0.64, 0.44, 0.98, 1.0];
        let emerald = [0.16, 0.86, 0.62, 1.0];
        let amber = [0.98, 0.68, 0.24, 1.0];
        let crimson = [0.95, 0.30, 0.36, 1.0];

        // Top Bar Brand & Controls
        ui.push_round_rect(38.0, 29.0, 34.0, 34.0, 10.0, [0.08, 0.55, 0.88, 0.26], 1.1, [0.35, 0.86, 1.0, 0.55]);
        ui.push_text_centered("M", 55.0, 34.0, 20.0, cyan);
        ui.push_text("Mx5ic v2", 82.0, 28.0, 18.0, txt_primary, None);
        ui.push_text("Liquid Glass Spatial Studio", 82.0, 48.0, 11.5, txt_muted, None);

        let draw_pill = |ui: &mut UiRenderer, r: Rect, label: &str, fill: [f32; 4], stroke: [f32; 4], tcol: [f32; 4]| {
            let hovered = r.contains(cursor_x, cursor_y);
            let f = if hovered { [fill[0] + 0.06, fill[1] + 0.06, fill[2] + 0.06, (fill[3] + 0.08).min(0.95)] } else { fill };
            ui.push_round_rect(r.x, r.y, r.w, r.h, r.h * 0.5, f, 1.0, stroke);
            ui.push_text_centered(label, r.x + r.w * 0.5, r.y + r.h * 0.5 - 8.5, 13.0, tcol);
        };

        draw_pill(&mut ui, btn_source, demo_source.label(), [1.0, 1.0, 1.0, 0.08], [1.0, 1.0, 1.0, 0.22], txt_primary);
        let suite_label = if pipeline.model_manifest().is_some() { "AI: 0.58B Conformer" } else { "AI: Distilled Core" };
        ui.push_round_rect(468.0, 29.0, 154.0, 34.0, 17.0, [0.52, 0.24, 0.90, 0.18], 1.0, [0.68, 0.48, 1.0, 0.40]);
        ui.push_text_centered(suite_label, 545.0, 37.5, 12.2, [0.85, 0.78, 1.0, 0.95]);

        let (anc_fill, anc_stroke) = if anc_mode == AncMode::Off {
            ([1.0, 1.0, 1.0, 0.06], [1.0, 1.0, 1.0, 0.18])
        } else {
            ([0.06, 0.62, 0.50, 0.24], [0.20, 0.90, 0.68, 0.55])
        };
        draw_pill(&mut ui, btn_anc_mode, anc_mode.name(), anc_fill, anc_stroke, txt_primary);

        let dehum_active = controls.is_de_hum() || tel.hum_detected || anc_mode == AncMode::DeepStudio;
        draw_pill(
            &mut ui,
            btn_dehum,
            if dehum_active { "De-Hum ON" } else { "De-Hum OFF" },
            if dehum_active { [0.85, 0.52, 0.08, 0.24] } else { [1.0, 1.0, 1.0, 0.06] },
            if dehum_active { [0.98, 0.72, 0.26, 0.55] } else { [1.0, 1.0, 1.0, 0.16] },
            txt_primary,
        );

        let auto_on = controls.is_auto_adaptive();
        draw_pill(
            &mut ui,
            btn_auto_ai,
            if auto_on { "Auto AI: ON" } else { "Auto AI: OFF" },
            if auto_on { [0.06, 0.56, 0.85, 0.26] } else { [1.0, 1.0, 1.0, 0.06] },
            if auto_on { [0.24, 0.84, 1.0, 0.58] } else { [1.0, 1.0, 1.0, 0.16] },
            txt_primary,
        );

        draw_pill(
            &mut ui,
            btn_bypass,
            if bypassed { "BYPASSED" } else { "ENHANCED" },
            if bypassed { [0.82, 0.18, 0.24, 0.34] } else { [0.06, 0.68, 0.50, 0.34] },
            if bypassed { [0.98, 0.42, 0.48, 0.70] } else { [0.25, 0.95, 0.72, 0.72] },
            txt_primary,
        );

        // Card A: Dual 16-Band Spectrum (Input vs Output)
        ui.push_text("SPECTRUM | INPUT VS ENHANCED", card_spec.x + 18.0, card_spec.y + 15.0, 12.5, txt_secondary, None);
        let peak_str = format!("Peak {:+.1} dB", tel.peak_db);
        let peak_w = ui.measure_text(&peak_str, 12.5);
        ui.push_text(&peak_str, card_spec.x + card_spec.w - 18.0 - peak_w, card_spec.y + 15.0, 12.5, cyan, None);

        let bar_area_x = card_spec.x + 20.0;
        let bar_area_y = card_spec.y + 50.0;
        let bar_area_h = 190.0;
        // Subtle dB reference hairlines inside spectrum card
        for g_step in 1..=3 {
            let gy = bar_area_y + bar_area_h * (g_step as f32 / 4.0);
            ui.push_round_rect(bar_area_x, gy, card_spec.w - 40.0, 1.0, 0.5, [1.0, 1.0, 1.0, 0.06], 0.0, [0.0; 4]);
        }
        let band_step = (card_spec.w - 40.0) / NUM_SPECTRUM_BANDS as f32;
        for b in 0..NUM_SPECTRUM_BANDS {
            let bx = bar_area_x + b as f32 * band_step;
            let raw_norm = (tel.spectrum_in[b] * 1.45).clamp(0.02, 1.0);
            let out_norm = (tel.spectrum[b] * 1.55).clamp(0.02, 1.0);
            let raw_h = (raw_norm * bar_area_h).max(5.0);
            let out_h = (out_norm * bar_area_h).max(5.0);

            // Raw input ghost bar on left sub-column
            ui.push_round_rect(
                bx,
                bar_area_y + bar_area_h - raw_h,
                7.5,
                raw_h,
                3.5,
                [0.92, 0.68, 0.40, 0.42],
                0.0,
                [0.0; 4],
            );

            // AI-Enhanced glass bar on right sub-column with Cyan -> Violet spectrum tint
            let t_frac = b as f32 / (NUM_SPECTRUM_BANDS - 1) as f32;
            let bar_col = if bypassed {
                [0.45, 0.48, 0.55, 0.55]
            } else {
                [
                    0.12 + t_frac * 0.62,
                    0.85 - t_frac * 0.42,
                    0.96,
                    0.90,
                ]
            };
            ui.push_round_rect(
                bx + 9.0,
                bar_area_y + bar_area_h - out_h,
                9.5,
                out_h,
                4.5,
                bar_col,
                0.7,
                [1.0, 1.0, 1.0, 0.35],
            );
        }
        ui.push_text("40Hz", card_spec.x + 18.0, card_spec.y + 245.0, 10.5, txt_muted, None);
        ui.push_text("1kHz", card_spec.x + 178.0, card_spec.y + 245.0, 10.5, txt_muted, None);
        ui.push_text("16kHz", card_spec.x + card_spec.w - 48.0, card_spec.y + 245.0, 10.5, txt_muted, None);

        // Card B: 8-Band Parametric EQ
        ui.push_text("8-BAND PARAMETRIC EQ", card_eq.x + 18.0, card_eq.y + 15.0, 13.0, txt_secondary, None);
        draw_pill(&mut ui, btn_eq_reset, "Reset", [1.0, 1.0, 1.0, 0.08], [1.0, 1.0, 1.0, 0.22], txt_secondary);
        let eq_labels = ["60", "120", "350", "1k", "2.5k", "5k", "10k", "14k"];
        for (b, r) in eq_rects.iter().enumerate() {
            let track_x = r.x + r.w * 0.5 - 3.0;
            ui.push_round_rect(track_x, r.y, 6.0, r.h, 3.0, [1.0, 1.0, 1.0, 0.10], 0.5, [1.0, 1.0, 1.0, 0.14]);
            let mid_y = r.y + r.h * 0.5;
            ui.push_round_rect(track_x - 6.0, mid_y - 0.5, 18.0, 1.0, 0.5, [1.0, 1.0, 1.0, 0.28], 0.0, [0.0; 4]);

            let g = eq_gains[b].clamp(-12.0, 12.0);
            let norm = (g + 12.0) / 24.0;
            let knob_y = r.y + (1.0 - norm) * r.h;
            let fill_y = knob_y.min(mid_y);
            let fill_h = (knob_y - mid_y).abs().max(2.0);
            let col = if g >= 0.0 { cyan } else { violet };
            ui.push_round_rect(track_x, fill_y, 6.0, fill_h, 3.0, col, 0.0, [0.0; 4]);
            ui.push_circle(r.x + r.w * 0.5, knob_y, 7.0, [0.95, 0.98, 1.0, 0.96], 1.2, col);
            ui.push_text_centered(eq_labels[b], r.x + r.w * 0.5, r.y + r.h + 8.0, 10.5, txt_muted);
            ui.push_text_centered(&format!("{:+.0}", g), r.x + r.w * 0.5, r.y + r.h + 23.0, 10.5, txt_secondary);
        }

        // Card C: Center 3D Spatial Orbit Stage & Master Orb
        ui.push_text("3D BINAURAL ORBIT STAGE", card_stage.x + 18.0, card_stage.y + 15.0, 13.0, txt_secondary, None);
        ui.push_round_rect(card_stage.x + card_stage.w - 222.0, card_stage.y + 10.0, 102.0, 24.0, 12.0, [0.05, 0.62, 0.52, 0.22], 0.9, [0.22, 0.90, 0.68, 0.50]);
        ui.push_text_centered(&format!("ANC -{:.1}dB", tel.anc_reduction_db), card_stage.x + card_stage.w - 171.0, card_stage.y + 14.5, 11.5, emerald);
        ui.push_round_rect(card_stage.x + card_stage.w - 114.0, card_stage.y + 10.0, 96.0, 24.0, 12.0, [0.10, 0.45, 0.85, 0.22], 0.9, [0.35, 0.80, 1.0, 0.50]);
        ui.push_text_centered(&format!("SNR {:.0}dB", tel.estimated_snr_db), card_stage.x + card_stage.w - 66.0, card_stage.y + 14.5, 11.5, cyan);

        // Orbit rings & L / R Earbud nodes
        let (sx_c, sy_c) = stage_center;
        ui.push_circle(sx_c, sy_c, 122.0, [1.0, 1.0, 1.0, 0.02], 1.1, [1.0, 1.0, 1.0, 0.14]);
        ui.push_circle(sx_c, sy_c, 84.0, [1.0, 1.0, 1.0, 0.025], 1.0, [0.35, 0.86, 1.0, 0.22]);

        ui.push_circle(sx_c - 134.0, sy_c, 16.0, [0.06, 0.72, 0.92, 0.22], 1.2, cyan);
        ui.push_text_centered("L", sx_c - 134.0, sy_c - 8.5, 13.0, cyan);
        ui.push_circle(sx_c + 134.0, sy_c, 16.0, [0.72, 0.30, 0.96, 0.22], 1.2, violet);
        ui.push_text_centered("R", sx_c + 134.0, sy_c - 8.5, 13.0, violet);

        // Orbiting Vocal Dot synced with pipeline.spatial_orbit_pan()
        let pan = pipeline.spatial_orbit_pan();
        let ox = sx_c + pan * 112.0;
        let oy = sy_c + (1.0 - pan * pan).max(0.0).sqrt() * 36.0 * (sp_amt.max(0.25));
        ui.push_circle(ox, oy, 11.0, [1.0, 1.0, 1.0, 0.22], 1.5, if bypassed { crimson } else { cyan });
        ui.push_circle(ox, oy, 5.5, [1.0, 1.0, 1.0, 0.96], 0.0, [0.0; 4]);

        // Center Master Interactive Glass Orb
        let orb_fill = if bypassed { [0.75, 0.20, 0.25, 0.28] } else { [0.10, 0.65, 0.85, 0.24] };
        let orb_stroke = if bypassed { crimson } else { emerald };
        ui.push_circle(sx_c, sy_c, 45.0, orb_fill, 1.8, orb_stroke);
        ui.push_text_centered(if bypassed { "BYPASS" } else { "ACTIVE" }, sx_c, sy_c - 15.0, 14.0, txt_primary);
        ui.push_text_centered(&format!("{:.1} dBFS", tel.rms_db), sx_c, sy_c + 4.0, 11.5, txt_secondary);

        ui.push_text_centered(
            &format!("Profile: {} | -1.0 dBTP Ceiling", SoundProfile::from_index(active_profile).name()),
            sx_c,
            card_stage.y + card_stage.h - 32.0,
            12.0,
            txt_secondary,
        );

        // Card D: Live Neural AI Reasoning Console
        ui.push_text("NEURAL REASONING ENGINE", card_ai.x + 18.0, card_ai.y + 15.0, 13.0, txt_secondary, None);
        ui.push_round_rect(card_ai.x + card_ai.w - 134.0, card_ai.y + 11.0, 116.0, 22.0, 11.0, [0.06, 0.56, 0.88, 0.20], 0.8, [0.24, 0.84, 1.0, 0.45]);
        ui.push_text_centered(if auto_on { "CHAIN-OF-THOUGHT" } else { "MANUAL LOCKED" }, card_ai.x + card_ai.w - 76.0, card_ai.y + 14.5, 10.5, cyan);

        if let Some(und) = pipeline.get_ai_understanding() {
            ui.push_text(&und.reasoning.step1_scene, card_ai.x + 18.0, card_ai.y + 48.0, 13.5, txt_primary, Some(card_ai.w - 36.0));
            ui.push_text(&und.reasoning.step2_noise, card_ai.x + 18.0, card_ai.y + 76.0, 12.8, if und.hum_detected { amber } else { emerald }, Some(card_ai.w - 36.0));
            ui.push_text(&und.reasoning.step3_tonal, card_ai.x + 18.0, card_ai.y + 104.0, 12.5, txt_secondary, Some(card_ai.w - 36.0));
            ui.push_text(&und.reasoning.step4_spatial, card_ai.x + 18.0, card_ai.y + 132.0, 12.5, txt_muted, Some(card_ai.w - 36.0));
            ui.push_round_rect(card_ai.x + 16.0, card_ai.y + 164.0, card_ai.w - 32.0, 32.0, 10.0, [1.0, 1.0, 1.0, 0.06], 0.8, [0.28, 0.84, 1.0, 0.25]);
            ui.push_text(&und.reasoning.rationale, card_ai.x + 26.0, card_ai.y + 172.0, 11.8, cyan, Some(card_ai.w - 52.0));
        } else {
            ui.push_text("Warming up 16-dim neural acoustic feature buffer...", card_ai.x + 18.0, card_ai.y + 54.0, 13.0, txt_muted, None);
        }

        // Card E: Right Acoustic & ANC Sliders
        ui.push_text("ACOUSTICS & ANC CONTROLS", card_ctrl.x + 18.0, card_ctrl.y + 15.0, 13.0, txt_secondary, None);
        ui.push_text("Drag any glass slider", card_ctrl.x + card_ctrl.w - 134.0, card_ctrl.y + 15.5, 11.0, txt_muted, None);

        let master_db = gain_to_db(controls.master_gain()).clamp(-12.0, 6.0);
        let slider_defs: [(&str, f32, String, [f32; 4]); 9] = [
            ("Spectral ANC Suppression", (controls.anc_reduction_db() / 38.0).clamp(0.0, 1.0), format!("-{:.0} dB", controls.anc_reduction_db()), emerald),
            ("3D Spatial Vocal Orbit", sp_amt, format!("{:.0}%", sp_amt * 100.0), cyan),
            ("Spatial Orbit Speed", ((sp_speed - 0.1) / 1.9).clamp(0.0, 1.0), format!("{:.2} Hz", sp_speed), cyan),
            ("Binaural Crossfeed", controls.crossfeed(), format!("{:.0}%", controls.crossfeed() * 100.0), violet),
            ("Surround Stage Width", ((controls.surround_width() - 0.5) / 1.1).clamp(0.0, 1.0), format!("{:.0}%", controls.surround_width() * 100.0), violet),
            ("Virtual Bass Harmonic Mix", vb_mix, format!("{:.0}%", vb_mix * 100.0), amber),
            ("Harmonic Exciter Drive", ((vb_drive - 1.0) / 3.0).clamp(0.0, 1.0), format!("{:.1}x", vb_drive), amber),
            ("Dialogue Clarity & De-Ess", controls.dialogue_boost(), format!("{:.0}%", controls.dialogue_boost() * 100.0), emerald),
            ("Master Output Trim", ((master_db + 12.0) / 18.0).clamp(0.0, 1.0), format!("{:+.1} dB", master_db), [0.85, 0.90, 1.0, 1.0]),
        ];

        for (idx, (title, norm, val_str, accent)) in slider_defs.iter().enumerate() {
            let r = slider_rects[idx];
            ui.push_text(title, r.x, r.y - 20.0, 12.5, txt_primary, None);
            let vw = ui.measure_text(val_str, 12.5);
            ui.push_text(val_str, r.x + r.w - vw, r.y - 20.0, 12.5, *accent, None);

            let cy = r.y + r.h * 0.5;
            ui.push_round_rect(r.x, cy - 3.5, r.w, 7.0, 3.5, [1.0, 1.0, 1.0, 0.10], 0.5, [1.0, 1.0, 1.0, 0.15]);
            let fill_w = (r.w * norm).max(7.0);
            ui.push_round_rect(r.x, cy - 3.5, fill_w, 7.0, 3.5, *accent, 0.0, [0.0; 4]);
            let kx = r.x + r.w * norm;
            ui.push_circle(kx, cy, 8.5, [0.97, 0.98, 1.0, 0.98], 1.4, *accent);
        }

        // Bottom Apple Profile Dock
        let short_names = [
            "1 Cinema 3D",
            "2 Concert Hall",
            "3 Vocal Center",
            "4 Club Bass",
            "5 Night ANC",
            "6 Studio Flat",
            "7 Harman",
        ];
        for (p_i, r) in profile_rects.iter().enumerate() {
            let is_sel = p_i == active_profile;
            let fill = if is_sel { [0.10, 0.58, 0.92, 0.34] } else { [1.0, 1.0, 1.0, 0.07] };
            let stroke = if is_sel { [0.35, 0.88, 1.0, 0.85] } else { [1.0, 1.0, 1.0, 0.16] };
            draw_pill(&mut ui, *r, short_names[p_i], fill, stroke, if is_sel { txt_primary } else { txt_secondary });
        }

        ui.flush(BASE_W, BASE_H);

        if let Some(ref path) = screenshot_path {
            if frame_count >= 66 {
                let mut pixels = vec![0u8; (fb_w * fb_h * 3) as usize];
                unsafe {
                    gl::PixelStorei(gl::PACK_ALIGNMENT, 1);
                    gl::ReadPixels(0, 0, fb_w, fb_h, gl::RGB, gl::UNSIGNED_BYTE, pixels.as_mut_ptr() as *mut _);
                }
                let ppm_path = "/tmp/mx5ic_v2_ui.ppm";
                if let Ok(mut f) = std::fs::File::create(ppm_path) {
                    let header = format!("P6\n{} {}\n255\n", fb_w, fb_h);
                    let _ = f.write_all(header.as_bytes());
                    for row in (0..fb_h).rev() {
                        let start = (row * fb_w * 3) as usize;
                        let end = start + (fb_w * 3) as usize;
                        let _ = f.write_all(&pixels[start..end]);
                    }
                    let _ = f.flush();
                    let _ = std::process::Command::new("ffmpeg").args(&["-y", "-i", ppm_path, path]).output();
                    let _ = std::fs::remove_file(ppm_path);
                    println!("[+] Captured Apple Liquid Glass v2 UI screenshot: {}", path);
                }
                break;
            }
        }

        window.swap_buffers();
        frame_count += 1;

        if headless && screenshot_path.is_none() && frame_count >= 60 {
            println!("[+] Headless benchmark finished: {} frames.", frame_count);
            break;
        }
    }

    unsafe {
        gl::DeleteVertexArrays(1, &quad_vao);
        gl::DeleteBuffers(1, &quad_vbo);
        gl::DeleteProgram(glass_prog);
    }
}
