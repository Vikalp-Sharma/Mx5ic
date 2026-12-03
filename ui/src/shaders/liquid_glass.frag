#version 330 core
out vec4 FragColor;

uniform vec2 u_resolution;
uniform float u_time;
uniform vec2 u_pointer;      // Normalized [0, 1] top-down cursor
uniform float u_audio_rms;   // Audio intensity [0, 1]
uniform float u_bypass;      // 0.0 = Active AI Enhanced, 1.0 = Bypass
uniform float u_spatial_amt; // [0, 1]
uniform float u_orbit_pan;   // [-1, 1] instantaneous 3D orbit azimuth
uniform float u_anc_active;  // 0.0 or 1.0

// 7 Apple Liquid Glass panel bounds in logical pixels: (cx, cy, half_w, half_h)
// 0: Top Pill Dock, 1: Left Spectrum, 2: Left EQ, 3: Center Stage,
// 4: Center AI Console, 5: Right Controls, 6: Bottom Profile Dock
uniform vec4 u_cards[7];
uniform vec4 u_radii_a; // radii for cards 0..3
uniform vec3 u_radii_b; // radii for cards 4..6
uniform vec2 u_stage_center; // pixel center of 3D Spatial Radar orb

float sdRoundedBoxPx(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + vec2(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}

// -----------------------------------------------------------------------------
// Cosmic Apple Silk Aurora Wallpaper
// -----------------------------------------------------------------------------
vec3 sampleAurora(vec2 uv, float t) {
    vec2 p = uv * 2.0 - 1.0;
    p.x *= u_resolution.x / max(1.0, u_resolution.y);

    float w1 = sin(p.x * 1.9 + t * 0.42 + u_audio_rms * 0.9) * 0.32;
    float w2 = cos(p.y * 2.3 - t * 0.35) * 0.24;
    float dCyan = length(p + vec2(w1, w2) - vec2(-0.55, -0.25));
    float dViol = length(p - vec2(w2, w1) - vec2(0.55, 0.28));
    float dTeal = length(p + vec2(w2 * 0.6, -w1 * 0.7) - vec2(0.05, -0.45));

    vec3 deepObsidian = vec3(0.025, 0.035, 0.065);
    vec3 sapphBlue    = vec3(0.06, 0.24, 0.56);
    vec3 elecCyan     = (u_bypass > 0.5) ? vec3(0.18, 0.24, 0.30) : vec3(0.04, 0.62, 0.84);
    vec3 amethyst     = (u_bypass > 0.5) ? vec3(0.32, 0.20, 0.26) : vec3(0.48, 0.22, 0.86);
    vec3 emeraldAir   = (u_anc_active > 0.5 && u_bypass < 0.5) ? vec3(0.04, 0.52, 0.46) : vec3(0.10, 0.25, 0.42);

    vec3 col = mix(deepObsidian, sapphBlue, smoothstep(1.75, 0.15, length(p * 0.85)) * 0.65);
    col = mix(col, elecCyan, smoothstep(1.45, 0.05, dCyan) * 0.52);
    col = mix(col, amethyst, smoothstep(1.45, 0.05, dViol) * 0.48);
    col += emeraldAir * smoothstep(1.15, 0.05, dTeal) * (0.28 + 0.22 * u_audio_rms);

    // Subtle silk sheen ribbon
    float silk = exp(-pow(p.y - 0.35 * sin(p.x * 1.6 + t * 0.4), 2.0) * 6.0);
    col += mix(elecCyan, amethyst, 0.5 + 0.5 * sin(p.x + t)) * silk * (0.09 + 0.08 * u_audio_rms);

    // Clean vignette keeping outer bezel calm
    float vig = smoothstep(1.65, 0.35, length(p * 0.72));
    return col * (0.50 + 0.50 * vig);
}

// -----------------------------------------------------------------------------
// Isotropic 9-tap Frosted Backdrop Blur + Chromatic Lens Edge Dispersion
// -----------------------------------------------------------------------------
vec3 sampleFrostedGlass(vec2 uv, vec2 normalPx, float edgeFactor, float t) {
    vec2 texel = 1.0 / u_resolution;
    float blurRadius = 18.0; // Wide creamy Apple acrylic diffusion

    vec3 acc = vec3(0.0);
    float wSum = 0.0;
    for (int ix = -1; ix <= 1; ix++) {
        for (int iy = -1; iy <= 1; iy++) {
            float w = (ix == 0 && iy == 0) ? 0.28 : 0.09;
            vec2 off = vec2(float(ix), float(iy)) * blurRadius * texel;
            acc += sampleAurora(uv + off, t) * w;
            wSum += w;
        }
    }
    vec3 frosted = acc / wSum;

    // Chromatic RGB dispersion stronger along rounded glass rim bevel
    float dispScale = (6.0 + 18.0 * edgeFactor) * 0.0012;
    vec2 refr = normalPx * dispScale;
    vec3 dispCol = vec3(
        sampleAurora(uv + refr * 1.15, t).r,
        sampleAurora(uv + refr * 0.75, t).g,
        sampleAurora(uv + refr * 0.35, t).b
    );

    return mix(frosted, dispCol, 0.42 * edgeFactor);
}

// Evaluate closest glass card SDF in top-down pixel coordinates
float evalCards(vec2 px, out float outRadius, out int hitIdx) {
    float minD = 1e6;
    outRadius = 20.0;
    hitIdx = -1;
    for (int i = 0; i < 7; i++) {
        vec4 c = u_cards[i];
        if (c.z <= 0.0 || c.w <= 0.0) continue;
        float r = (i < 4) ? u_radii_a[i] : u_radii_b[i - 4];
        float d = sdRoundedBoxPx(px - c.xy, c.zw, r);
        if (d < minD) {
            minD = d;
            outRadius = r;
            hitIdx = i;
        }
    }
    return minD;
}

vec2 cardNormal(vec2 px) {
    float r;
    int idx;
    float e = 1.5;
    float dx = evalCards(px + vec2(e, 0.0), r, idx) - evalCards(px - vec2(e, 0.0), r, idx);
    float dy = evalCards(px + vec2(0.0, e), r, idx) - evalCards(px - vec2(0.0, e), r, idx);
    vec2 g = vec2(dx, dy);
    float len = length(g);
    return (len > 1e-4) ? (g / len) : vec2(0.0, -1.0);
}

void main() {
    // Convert gl_FragCoord (bottom-up) into top-down pixel coordinates to match UI
    vec2 px = vec2(gl_FragCoord.x, u_resolution.y - gl_FragCoord.y);
    vec2 uv = px / u_resolution;
    float t = u_time;

    vec3 bg = sampleAurora(uv, t);

    float rad;
    int cardIdx;
    float dist = evalCards(px, rad, cardIdx);

    // Subtle elevation shadow beneath floating Apple Liquid Glass panes
    float shadow = exp(-max(dist, 0.0) * 0.055) * 0.46;
    bg *= (1.0 - shadow);

    vec3 finalCol = bg;

    if (dist < 1.5) {
        vec2 n2 = cardNormal(px);
        float bevel = smoothstep(-22.0, -0.5, dist); // 1 near rounded edge, 0 deep inside
        vec3 refr = sampleFrostedGlass(uv, n2, bevel, t);

        // Dark smoky translucent acrylic base tint (dark-mode macOS Tahoe / iOS 26 feel)
        vec3 acrylicDark = (u_bypass > 0.5)
            ? vec3(0.08, 0.07, 0.09)
            : vec3(0.055, 0.075, 0.125);
        vec3 glassBody = mix(acrylicDark, refr * 0.72 + vec3(0.06, 0.08, 0.12), 0.58);

        // Soft top-down overhead gloss gradient (brighter top cap of glass pane)
        vec4 c = u_cards[max(cardIdx, 0)];
        float relY = clamp((px.y - (c.y - c.w)) / max(1.0, 2.0 * c.w), 0.0, 1.0);
        glassBody += vec3(0.06, 0.08, 0.11) * pow(1.0 - relY, 2.2) * 0.55;

        // Crisp 1.25px specular Apple inner rim border (stronger at top-left catchlight)
        float rimBand = smoothstep(2.0, 0.6, abs(dist + 0.75));
        float keyLight = clamp(dot(n2, normalize(vec2(-0.35, -0.94))) * 0.5 + 0.5, 0.22, 1.0);
        vec3 rimCol = mix(vec3(0.45, 0.62, 0.88), vec3(0.96, 0.99, 1.0), keyLight);
        glassBody += rimCol * rimBand * (0.28 + 0.14 * keyLight);

        // Interactive cursor Blinn-Phong specular caustic along glass surface
        vec2 ptrPx = u_pointer * u_resolution;
        float ptrDist = length(px - ptrPx);
        float caustic = exp(-ptrDist * 0.011) * (0.08 + 0.18 * bevel);
        glassBody += vec3(0.70, 0.92, 1.0) * caustic;

        // Inside Center 3D Spatial Radar (cardIdx == 3): soft acoustic glow core
        if (cardIdx == 3) {
            float dStage = length(px - u_stage_center);
            vec3 stageHue = (u_bypass > 0.5) ? vec3(0.75, 0.28, 0.28) : vec3(0.10, 0.85, 0.92);
            glassBody += stageHue * exp(-dStage * 0.018) * (0.14 + 0.16 * u_audio_rms);

            // Live glowing orbit trail aura matching u_orbit_pan
            vec2 orbitPos = u_stage_center + vec2(u_orbit_pan * 112.0, cos(asin(clamp(u_orbit_pan, -0.99, 0.99))) * 36.0);
            float dOrb = length(px - orbitPos);
            vec3 orbCol = mix(vec3(0.05, 0.90, 1.0), vec3(0.88, 0.35, 1.0), u_orbit_pan * 0.5 + 0.5);
            if (u_bypass > 0.5) orbCol = vec3(0.45, 0.45, 0.52);
            glassBody += orbCol * exp(-dOrb * 0.055) * (0.55 + 0.45 * u_spatial_amt);
        }

        float glassAlpha = smoothstep(1.2, -0.6, dist);
        finalCol = mix(bg, glassBody, glassAlpha);
    }

    FragColor = vec4(clamp(finalCol, 0.0, 1.0), 1.0);
}
