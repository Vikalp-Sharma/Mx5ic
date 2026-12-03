use std::ffi::CString;
use crate::font_atlas::{ATLAS_BYTES, ATLAS_H, ATLAS_W, BASE_FONT_PX, GLYPHS};

const SHAPE_VERT: &str = r#"#version 330 core
layout (location = 0) in vec2 aPos;
layout (location = 1) in vec4 aBox;    // cx, cy, hw, hh
layout (location = 2) in vec2 aParams; // radius, stroke_w
layout (location = 3) in vec4 aFill;
layout (location = 4) in vec4 aStroke;

uniform vec2 u_res;
out vec2 vPos;
out vec4 vBox;
out vec2 vParams;
out vec4 vFill;
out vec4 vStroke;

void main() {
    vPos = aPos;
    vBox = aBox;
    vParams = aParams;
    vFill = aFill;
    vStroke = aStroke;
    vec2 ndc = vec2((aPos.x / u_res.x) * 2.0 - 1.0, 1.0 - (aPos.y / u_res.y) * 2.0);
    gl_Position = vec4(ndc, 0.0, 1.0);
}
"#;

const SHAPE_FRAG: &str = r#"#version 330 core
in vec2 vPos;
in vec4 vBox;
in vec2 vParams;
in vec4 vFill;
in vec4 vStroke;
out vec4 FragColor;

float sdRoundBox(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + vec2(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}

void main() {
    float r = min(vParams.x, min(vBox.z, vBox.w));
    float d = sdRoundBox(vPos - vBox.xy, vBox.zw, r);
    float aa = 0.85;
    float fillAlpha = 1.0 - smoothstep(-aa, aa, d);
    vec4 col = vec4(vFill.rgb, vFill.a * fillAlpha);

    if (vParams.y > 0.05 && vStroke.a > 0.001) {
        float strokeBand = 1.0 - smoothstep(vParams.y * 0.5 - aa, vParams.y * 0.5 + aa, abs(d + vParams.y * 0.25));
        col.rgb = mix(col.rgb, vStroke.rgb, strokeBand * vStroke.a);
        col.a = max(col.a, vStroke.a * strokeBand);
    }

    if (col.a <= 0.002) discard;
    FragColor = col;
}
"#;

const TEXT_VERT: &str = r#"#version 330 core
layout (location = 0) in vec2 aPos;
layout (location = 1) in vec2 aUv;
layout (location = 2) in vec4 aColor;

uniform vec2 u_res;
out vec2 vUv;
out vec4 vColor;

void main() {
    vUv = aUv;
    vColor = aColor;
    vec2 ndc = vec2((aPos.x / u_res.x) * 2.0 - 1.0, 1.0 - (aPos.y / u_res.y) * 2.0);
    gl_Position = vec4(ndc, 0.0, 1.0);
}
"#;

const TEXT_FRAG: &str = r#"#version 330 core
in vec2 vUv;
in vec4 vColor;
uniform sampler2D u_font;
out vec4 FragColor;

void main() {
    float cov = texture(u_font, vUv).r;
    float a = vColor.a * cov;
    if (a <= 0.004) discard;
    FragColor = vec4(vColor.rgb, a);
}
"#;

pub fn compile_program(vert_src: &str, frag_src: &str) -> u32 {
    unsafe {
        let vs = gl::CreateShader(gl::VERTEX_SHADER);
        let vs_c = CString::new(vert_src).unwrap();
        gl::ShaderSource(vs, 1, &vs_c.as_ptr(), std::ptr::null());
        gl::CompileShader(vs);
        check_shader(vs, "VERT");

        let fs = gl::CreateShader(gl::FRAGMENT_SHADER);
        let fs_c = CString::new(frag_src).unwrap();
        gl::ShaderSource(fs, 1, &fs_c.as_ptr(), std::ptr::null());
        gl::CompileShader(fs);
        check_shader(fs, "FRAG");

        let prog = gl::CreateProgram();
        gl::AttachShader(prog, vs);
        gl::AttachShader(prog, fs);
        gl::LinkProgram(prog);
        check_program(prog);

        gl::DeleteShader(vs);
        gl::DeleteShader(fs);
        prog
    }
}

unsafe fn check_shader(shader: u32, label: &str) {
    let mut ok = 0i32;
    gl::GetShaderiv(shader, gl::COMPILE_STATUS, &mut ok);
    if ok == 0 {
        let mut len = 0i32;
        gl::GetShaderiv(shader, gl::INFO_LOG_LENGTH, &mut len);
        let mut buf = vec![0u8; len.max(1) as usize];
        gl::GetShaderInfoLog(shader, len, std::ptr::null_mut(), buf.as_mut_ptr() as *mut _);
        eprintln!("[GL {} COMPILE ERROR] {}", label, String::from_utf8_lossy(&buf));
    }
}

unsafe fn check_program(prog: u32) {
    let mut ok = 0i32;
    gl::GetProgramiv(prog, gl::LINK_STATUS, &mut ok);
    if ok == 0 {
        let mut len = 0i32;
        gl::GetProgramiv(prog, gl::INFO_LOG_LENGTH, &mut len);
        let mut buf = vec![0u8; len.max(1) as usize];
        gl::GetProgramInfoLog(prog, len, std::ptr::null_mut(), buf.as_mut_ptr() as *mut _);
        eprintln!("[GL LINK ERROR] {}", String::from_utf8_lossy(&buf));
    }
}

pub struct UiRenderer {
    shape_prog: u32,
    shape_vao: u32,
    shape_vbo: u32,
    u_shape_res: i32,
    shape_verts: Vec<f32>,

    text_prog: u32,
    text_vao: u32,
    text_vbo: u32,
    font_tex: u32,
    u_text_res: i32,
    text_verts: Vec<f32>,
}

impl UiRenderer {
    pub fn new() -> Self {
        let shape_prog = compile_program(SHAPE_VERT, SHAPE_FRAG);
        let text_prog = compile_program(TEXT_VERT, TEXT_FRAG);

        let mut shape_vao = 0;
        let mut shape_vbo = 0;
        let mut text_vao = 0;
        let mut text_vbo = 0;
        let mut font_tex = 0;

        unsafe {
            gl::GenVertexArrays(1, &mut shape_vao);
            gl::GenBuffers(1, &mut shape_vbo);
            gl::BindVertexArray(shape_vao);
            gl::BindBuffer(gl::ARRAY_BUFFER, shape_vbo);
            let stride = (16 * std::mem::size_of::<f32>()) as i32;
            gl::VertexAttribPointer(0, 2, gl::FLOAT, gl::FALSE, stride, std::ptr::null());
            gl::EnableVertexAttribArray(0);
            gl::VertexAttribPointer(1, 4, gl::FLOAT, gl::FALSE, stride, (2 * 4) as *const _);
            gl::EnableVertexAttribArray(1);
            gl::VertexAttribPointer(2, 2, gl::FLOAT, gl::FALSE, stride, (6 * 4) as *const _);
            gl::EnableVertexAttribArray(2);
            gl::VertexAttribPointer(3, 4, gl::FLOAT, gl::FALSE, stride, (8 * 4) as *const _);
            gl::EnableVertexAttribArray(3);
            gl::VertexAttribPointer(4, 4, gl::FLOAT, gl::FALSE, stride, (12 * 4) as *const _);
            gl::EnableVertexAttribArray(4);

            gl::GenVertexArrays(1, &mut text_vao);
            gl::GenBuffers(1, &mut text_vbo);
            gl::BindVertexArray(text_vao);
            gl::BindBuffer(gl::ARRAY_BUFFER, text_vbo);
            let tstride = (8 * std::mem::size_of::<f32>()) as i32;
            gl::VertexAttribPointer(0, 2, gl::FLOAT, gl::FALSE, tstride, std::ptr::null());
            gl::EnableVertexAttribArray(0);
            gl::VertexAttribPointer(1, 2, gl::FLOAT, gl::FALSE, tstride, (2 * 4) as *const _);
            gl::EnableVertexAttribArray(1);
            gl::VertexAttribPointer(2, 4, gl::FLOAT, gl::FALSE, tstride, (4 * 4) as *const _);
            gl::EnableVertexAttribArray(2);

            gl::GenTextures(1, &mut font_tex);
            gl::BindTexture(gl::TEXTURE_2D, font_tex);
            gl::PixelStorei(gl::UNPACK_ALIGNMENT, 1);
            gl::TexImage2D(
                gl::TEXTURE_2D,
                0,
                gl::R8 as i32,
                ATLAS_W,
                ATLAS_H,
                0,
                gl::RED,
                gl::UNSIGNED_BYTE,
                ATLAS_BYTES.as_ptr() as *const _,
            );
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE as i32);

            let u_shape_res = gl::GetUniformLocation(shape_prog, CString::new("u_res").unwrap().as_ptr());
            let u_text_res = gl::GetUniformLocation(text_prog, CString::new("u_res").unwrap().as_ptr());
            let u_font = gl::GetUniformLocation(text_prog, CString::new("u_font").unwrap().as_ptr());
            gl::UseProgram(text_prog);
            gl::Uniform1i(u_font, 0);

            Self {
                shape_prog,
                shape_vao,
                shape_vbo,
                u_shape_res,
                shape_verts: Vec::with_capacity(8192),
                text_prog,
                text_vao,
                text_vbo,
                font_tex,
                u_text_res,
                text_verts: Vec::with_capacity(16384),
            }
        }
    }

    pub fn begin(&mut self) {
        self.shape_verts.clear();
        self.text_verts.clear();
    }

    pub fn push_round_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        fill: [f32; 4],
        stroke_w: f32,
        stroke: [f32; 4],
    ) {
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let hw = (w * 0.5).max(0.5);
        let hh = (h * 0.5).max(0.5);
        let pad = stroke_w + 2.0;
        let x0 = x - pad;
        let y0 = y - pad;
        let x1 = x + w + pad;
        let y1 = y + h + pad;

        let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y0), (x1, y1), (x0, y1)];
        for (px, py) in corners {
            self.shape_verts.extend_from_slice(&[
                px, py, cx, cy, hw, hh, radius, stroke_w,
                fill[0], fill[1], fill[2], fill[3],
                stroke[0], stroke[1], stroke[2], stroke[3],
            ]);
        }
    }

    pub fn push_circle(&mut self, cx: f32, cy: f32, r: f32, fill: [f32; 4], stroke_w: f32, stroke: [f32; 4]) {
        self.push_round_rect(cx - r, cy - r, r * 2.0, r * 2.0, r, fill, stroke_w, stroke);
    }

    pub fn measure_text(&self, text: &str, px_size: f32) -> f32 {
        let scale = px_size / BASE_FONT_PX;
        let mut width = 0.0f32;
        for ch in text.chars() {
            let code = ch as usize;
            let g_idx = if (32..=126).contains(&code) { code - 32 } else { 31 }; // '?' fallback
            width += GLYPHS[g_idx].adv * scale;
        }
        width
    }

    /// Render left-aligned text clipped cleanly at max_width (truncating with "...").
    pub fn push_text(&mut self, text: &str, x: f32, top_y: f32, px_size: f32, color: [f32; 4], max_width: Option<f32>) {
        let scale = px_size / BASE_FONT_PX;
        let mut cx = x;
        let limit = max_width.map(|mw| x + mw - px_size * 0.8);

        for ch in text.chars() {
            let code = ch as usize;
            let g_idx = if (32..=126).contains(&code) { code - 32 } else { 0 };
            let g = GLYPHS[g_idx];
            if let Some(lim) = limit {
                if cx + g.adv * scale > lim {
                    // Draw compact ellipsis and stop cleanly without overflow
                    let dot = GLYPHS[b'.' as usize - 32];
                    for _ in 0..3 {
                        self.emit_glyph_quad(cx, top_y, scale, dot, color);
                        cx += dot.adv * scale * 0.85;
                    }
                    break;
                }
            }
            self.emit_glyph_quad(cx, top_y, scale, g, color);
            cx += g.adv * scale;
        }
    }

    pub fn push_text_centered(&mut self, text: &str, cx: f32, top_y: f32, px_size: f32, color: [f32; 4]) {
        let w = self.measure_text(text, px_size);
        self.push_text(text, cx - w * 0.5, top_y, px_size, color, None);
    }

    #[inline]
    fn emit_glyph_quad(&mut self, x: f32, y: f32, scale: f32, g: crate::font_atlas::GlyphInfo, col: [f32; 4]) {
        let x0 = x;
        let y0 = y;
        let x1 = x + g.w * scale;
        let y1 = y + g.h * scale;
        let verts = [
            (x0, y0, g.u0, g.v0),
            (x1, y0, g.u1, g.v0),
            (x1, y1, g.u1, g.v1),
            (x0, y0, g.u0, g.v0),
            (x1, y1, g.u1, g.v1),
            (x0, y1, g.u0, g.v1),
        ];
        for (px, py, u, v) in verts {
            self.text_verts.extend_from_slice(&[px, py, u, v, col[0], col[1], col[2], col[3]]);
        }
    }

    pub fn flush(&self, width: f32, height: f32) {
        unsafe {
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);

            if !self.shape_verts.is_empty() {
                gl::UseProgram(self.shape_prog);
                gl::Uniform2f(self.u_shape_res, width, height);
                gl::BindVertexArray(self.shape_vao);
                gl::BindBuffer(gl::ARRAY_BUFFER, self.shape_vbo);
                gl::BufferData(
                    gl::ARRAY_BUFFER,
                    (self.shape_verts.len() * std::mem::size_of::<f32>()) as isize,
                    self.shape_verts.as_ptr() as *const _,
                    gl::STREAM_DRAW,
                );
                gl::DrawArrays(gl::TRIANGLES, 0, (self.shape_verts.len() / 16) as i32);
            }

            if !self.text_verts.is_empty() {
                gl::UseProgram(self.text_prog);
                gl::Uniform2f(self.u_text_res, width, height);
                gl::ActiveTexture(gl::TEXTURE0);
                gl::BindTexture(gl::TEXTURE_2D, self.font_tex);
                gl::BindVertexArray(self.text_vao);
                gl::BindBuffer(gl::ARRAY_BUFFER, self.text_vbo);
                gl::BufferData(
                    gl::ARRAY_BUFFER,
                    (self.text_verts.len() * std::mem::size_of::<f32>()) as isize,
                    self.text_verts.as_ptr() as *const _,
                    gl::STREAM_DRAW,
                );
                gl::DrawArrays(gl::TRIANGLES, 0, (self.text_verts.len() / 8) as i32);
            }

            gl::Disable(gl::BLEND);
        }
    }
}

impl Drop for UiRenderer {
    fn drop(&mut self) {
        unsafe {
            gl::DeleteBuffers(1, &self.shape_vbo);
            gl::DeleteVertexArrays(1, &self.shape_vao);
            gl::DeleteProgram(self.shape_prog);
            gl::DeleteBuffers(1, &self.text_vbo);
            gl::DeleteVertexArrays(1, &self.text_vao);
            gl::DeleteTextures(1, &self.font_tex);
            gl::DeleteProgram(self.text_prog);
        }
    }
}
