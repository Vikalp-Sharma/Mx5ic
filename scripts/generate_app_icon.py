#!/usr/bin/env python3
"""
Mx5ic v2 — Apple Liquid Glass Superellipse Squircle App Icon Generator
Renders at 1024x1024 2x supersampled resolution and LANCZOS-downsamples to all
Linux desktop (512, 256, 128) and Android mipmap/drawable densities.
"""

import math
import os
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

S = 1024  # 2x supersampling
HALF = S / 2.0
SQ_R = 446.0  # Squircle radius inside 1024x1024 (~87% bounding box matching macOS grid)
SQ_EXP = 4.4  # Superellipse exponent (macOS/iOS continuous squircle silhouette)


def build_squircle_mask() -> Image.Image:
    y, x = np.ogrid[:S, :S]
    dx = np.abs(x - HALF) / SQ_R
    dy = np.abs(y - HALF) / SQ_R
    dist = (dx ** SQ_EXP + dy ** SQ_EXP) ** (1.0 / SQ_EXP)
    # Smooth 2px anti-aliased edge
    alpha = np.clip((1.003 - dist) * 260.0, 0.0, 1.0)
    return Image.fromarray((alpha * 255.0).astype(np.uint8), mode="L")


def generate_icon() -> None:
    yy, xx = np.mgrid[:S, :S].astype(np.float32)
    nx = (xx - HALF) / SQ_R
    ny = (yy - HALF) / SQ_R
    rad = np.sqrt(nx * nx + ny * ny)
    sq_dist = (np.abs(nx) ** SQ_EXP + np.abs(ny) ** SQ_EXP) ** (1.0 / SQ_EXP)

    # 1. Deep Obsidian-Sapphire Frosted Base + Dual Nebula Bokeh
    r = np.clip(8.0 + 18.0 * np.exp(-rad * 1.4), 0, 255)
    g = np.clip(14.0 + 26.0 * np.exp(-rad * 1.3), 0, 255)
    b = np.clip(28.0 + 46.0 * np.exp(-rad * 1.1), 0, 255)

    # Upper-right amethyst glass light + lower-left electric cyan depth
    d_cyan = np.sqrt((nx + 0.35) ** 2 + (ny - 0.32) ** 2)
    d_viol = np.sqrt((nx - 0.38) ** 2 + (ny + 0.30) ** 2)
    d_teal = np.sqrt(nx ** 2 + (ny + 0.06) ** 2)

    cyan_glow = np.exp(-d_cyan ** 2 * 2.3)
    viol_glow = np.exp(-d_viol ** 2 * 2.1)
    teal_glow = np.exp(-d_teal ** 2 * 3.0)

    r = np.clip(r + cyan_glow * 12.0 + viol_glow * 88.0 + teal_glow * 14.0, 0, 255)
    g = np.clip(g + cyan_glow * 142.0 + viol_glow * 36.0 + teal_glow * 105.0, 0, 255)
    b = np.clip(b + cyan_glow * 198.0 + viol_glow * 175.0 + teal_glow * 145.0, 0, 255)

    # 2. Specular Optical Glass Dome Cushion & Top Edge Catchlight
    # Gentle overhead curvature reflection across upper third of squircle
    dome_light = np.clip((0.55 - ny) * 0.55, 0.0, 0.45) * np.exp(-nx * nx * 1.1)
    r = np.clip(r + dome_light * 95.0, 0, 255)
    g = np.clip(g + dome_light * 115.0, 0, 255)
    b = np.clip(b + dome_light * 135.0, 0, 255)

    # Prismatic inner rim highlight near edge of squircle (0.94..1.0)
    rim_band = np.exp(-((sq_dist - 0.968) / 0.016) ** 2)
    top_weight = np.clip(0.65 - ny * 0.45, 0.18, 1.0)
    r = np.clip(r + rim_band * top_weight * (95.0 + 40.0 * np.maximum(nx, 0)), 0, 255)
    g = np.clip(g + rim_band * top_weight * 155.0, 0, 255)
    b = np.clip(b + rim_band * top_weight * 195.0, 0, 255)

    rgba = np.stack([r, g, b, np.full_like(r, 255.0)], axis=-1).astype(np.uint8)
    base = Image.fromarray(rgba, mode="RGBA")
    squircle_mask = build_squircle_mask()

    # Apply subtle drop shadow behind the squircle on full canvas
    shadow_layer = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    shadow_alpha = squircle_mask.point(lambda a: int(a * 0.48))
    shadow_fill = Image.new("RGBA", (S, S), (2, 6, 16, 255))
    shadow_fill.putalpha(shadow_alpha)
    shadow_layer.paste(shadow_fill, (0, 14), shadow_alpha)
    shadow_layer = shadow_layer.filter(ImageFilter.GaussianBlur(18))

    sq_clipped = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    sq_clipped.paste(base, (0, 0), squircle_mask)
    img = Image.alpha_composite(shadow_layer, sq_clipped)

    # 3. Elevated Frosted 3D Spatial Orbit Ring (Subtle Holographic Ring)
    orbit = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    od = ImageDraw.Draw(orbit)
    orbit_rx, orbit_ry = 312.0, 118.0
    oy_off = 96.0
    for deg in range(0, 360, 1):
        rad_a = math.radians(deg)
        ox = HALF + orbit_rx * math.cos(rad_a)
        oy = HALF + oy_off + orbit_ry * math.sin(rad_a)
        # Front half brighter than rear half for genuine 3D depth
        front = 0.5 + 0.5 * math.sin(rad_a)
        a_col = int(35 + 145 * front)
        cr = int(56 + 110 * (0.5 + 0.5 * math.cos(rad_a)))
        cg = int(215 - 65 * (0.5 + 0.5 * math.cos(rad_a)))
        cb = 248
        w_dot = 2.6 + 1.8 * front
        od.ellipse([ox - w_dot, oy - w_dot, ox + w_dot, oy + w_dot], fill=(cr, cg, cb, a_col))

    # Glowing satellite orb node on spatial arc
    node_ang = math.radians(38.0)
    nx_p = HALF + orbit_rx * math.cos(node_ang)
    ny_p = HALF + oy_off + orbit_ry * math.sin(node_ang)
    for gr, ga in [(30, 28), (18, 80), (11, 185), (6, 255)]:
        od.ellipse([nx_p - gr, ny_p - gr, nx_p + gr, ny_p + gr], fill=(125, 249, 255, ga))
    od.ellipse([nx_p - 5, ny_p - 5, nx_p + 5, ny_p + 5], fill=(255, 255, 255, 255))
    img = Image.alpha_composite(img, orbit)

    # 4. Suspended Apple Glass "M" Acoustic Monogram (5 sculpted glassmorphic wave pillars)
    # Soft drop shadow under pillars
    monogram = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    md = ImageDraw.Draw(monogram)
    glass_rim = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    gd = ImageDraw.Draw(glass_rim)

    pillars = [
        # (offset_x, height, width, top_rgba, bot_rgba)
        (-184, 286, 46, (110, 246, 255, 238), (14, 165, 233, 210)),
        (-92,  412, 52, (165, 238, 255, 245), (59, 130, 246, 222)),
        (0,    240, 48, (255, 255, 255, 248), (186, 230, 253, 226)),
        (92,   412, 52, (196, 181, 253, 245), (124, 58, 237, 222)),
        (184,  286, 46, (232, 180, 255, 238), (168, 85, 247, 210)),
    ]

    for bx, bh, bw, c_top, c_bot in pillars:
        x0 = int(HALF + bx - bw / 2)
        x1 = int(HALF + bx + bw / 2)
        y0 = int(HALF - bh / 2 - 20)
        y1 = int(HALF + bh / 2 - 20)
        # Vertical gradient inside pillar via stepped rects clipped conceptually
        for step_y in range(y0, y1):
            t = (step_y - y0) / max(1, (y1 - y0))
            cr = int(c_top[0] * (1 - t) + c_bot[0] * t)
            cg = int(c_top[1] * (1 - t) + c_bot[1] * t)
            cb = int(c_top[2] * (1 - t) + c_bot[2] * t)
            ca = int(c_top[3] * (1 - t) + c_bot[3] * t)
            # Inset horizontally at top/bottom capsule caps
            cap_r = bw / 2.0
            dy_top = (y0 + cap_r) - step_y
            dy_bot = step_y - (y1 - cap_r)
            inset = 0.0
            if dy_top > 0:
                inset = cap_r - math.sqrt(max(0.0, cap_r * cap_r - dy_top * dy_top))
            elif dy_bot > 0:
                inset = cap_r - math.sqrt(max(0.0, cap_r * cap_r - dy_bot * dy_bot))
            md.line([(x0 + inset, step_y), (x1 - inset, step_y)], fill=(cr, cg, cb, ca))

        # Crisp translucent inner glass specular rim around each pillar
        gd.rounded_rectangle([x0 + 2, y0 + 2, x1 - 2, y1 - 2], radius=bw // 2, outline=(255, 255, 255, 130), width=3)

    # Ambient bloom + grounded shadow under frosted pillars
    pillar_shadow = monogram.filter(ImageFilter.GaussianBlur(22))
    pillar_shadow_off = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    pillar_shadow_off.paste((3, 8, 22, 170), (0, 18), pillar_shadow.split()[3])
    img = Image.alpha_composite(img, pillar_shadow_off)

    bloom = monogram.filter(ImageFilter.GaussianBlur(24))
    bloom_soft = Image.blend(Image.new("RGBA", (S, S), (0, 0, 0, 0)), bloom, 0.35)
    img = Image.alpha_composite(img, bloom_soft)
    img = Image.alpha_composite(img, monogram)
    img = Image.alpha_composite(img, glass_rim)

    # 5. Subtle Curved Apple Glass Top Reflection Arc (masked strictly to squircle)
    sheen = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    sd = ImageDraw.Draw(sheen)
    sd.ellipse([HALF - 420, -240, HALF + 420, 320], fill=(255, 255, 255, 28))
    sheen = sheen.filter(ImageFilter.GaussianBlur(20))
    sheen_clipped = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    sheen_clipped.paste(sheen, (0, 0), squircle_mask)
    img = Image.alpha_composite(img, sheen_clipped)

    os.makedirs("dist", exist_ok=True)
    os.makedirs("android/res/drawable", exist_ok=True)
    for density in ["mdpi", "hdpi", "xhdpi", "xxhdpi", "xxxhdpi"]:
        os.makedirs(f"android/res/mipmap-{density}", exist_ok=True)

    outputs = {
        "dist/mx5ic_icon_512.png": (512, 512),
        "dist/mx5ic_icon.png": (256, 256),
        "dist/mx5ic_icon_128.png": (128, 128),
        "android/res/drawable/ic_launcher.png": (192, 192),
        "android/res/mipmap-mdpi/ic_launcher.png": (48, 48),
        "android/res/mipmap-hdpi/ic_launcher.png": (72, 72),
        "android/res/mipmap-xhdpi/ic_launcher.png": (96, 96),
        "android/res/mipmap-xxhdpi/ic_launcher.png": (144, 144),
        "android/res/mipmap-xxxhdpi/ic_launcher.png": (192, 192),
    }

    for out_path, sz in outputs.items():
        img.resize(sz, Image.Resampling.LANCZOS).save(out_path, "PNG")
    print("[+] Generated Apple Liquid Glass Squircle App Icon across all Linux & Android targets.")


if __name__ == "__main__":
    generate_icon()
