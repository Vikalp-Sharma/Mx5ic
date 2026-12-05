# Mx5ic v2 — On-Device Neural Audio Studio & Apple Liquid Glass DSP

[![Version](https://img.shields.io/badge/Version-v2.0.0-cyan?style=for-the-badge)](#quickstart--installation)
[![License](https://img.shields.io/badge/License-All%20Rights%20Reserved-red?style=for-the-badge)](LICENSE)
[![Platforms](https://img.shields.io/badge/Platform-Linux%20%7C%20Android-green?style=for-the-badge)](#platform-support)
[![Engine](https://img.shields.io/badge/Audio%20Thread-Zero--Alloc%20RT-orange?style=for-the-badge)](#architecture-overview)
[![AI Suite](https://img.shields.io/badge/AI%20Suite-0.58B%20Conformer%20%2B%20MLP-purple?style=for-the-badge)](#deep-neural-reasoning-suite)

<div align="center">

[TL;DR](#tldr) • [What's New in v2](#whats-new-in-v2) • [Architecture](#architecture-overview) • [Neural Suite](#deep-neural-reasoning-suite) • [Quickstart](#quickstart--installation) • [Docs](#project-documentation) • [License](#license)

</div>

---

## TL;DR

**Mx5ic v2** pairs a **zero-allocation real-time Rust DSP core** with a trained **On-Device Neural Reasoning Engine** and an **Apple Liquid Glass OpenGL 3.3 studio** for live PipeWire/Android adaptive noise cancellation, mains de-hum, parametric EQ, and binaural 3D spatialization.

- **Real-time safe audio path**: 6-band Complementary Spectral Wiener ANC (`Off` / `-12 dB` / `-22 dB` / `-32 dB`), selective `50/60/100/120 Hz` mains notches, 8-band EQ, dialogue formant boost, virtual bass harmonics, and `-1.00 dBTP` brickwall limiter.
- **Embedded Neural Reasoning**: 1,024-frame lock-free analysis window drives 16 perceptual features through an offline MLP (`90.14%` peak scene accuracy) with live 4-step Chain-of-Thought policy traces.
- **Runs everywhere**: Ships `.deb`, portable tarball, `mx5ic-enhance` CLI, PipeWire Bluetooth sink helpers, and Android companion (`android/`).

---

**Mx5ic v2** is a 100% offline, real-time AI audio mastering, spectral noise cancellation, and binaural 3D spatial DSP ecosystem for **Linux (`amd64` / `x86_64` / Portable)** and **Android (API 29–34)**.

Unlike static EQs or naive broadband noise gates, **Mx5ic v2** pairs a zero-allocation Rust DSP core with an embedded **Distilled Neural Reasoning Engine** trained directly over 16-dimensional perceptual acoustic features and our **0.58B Conformer AI Suite** — delivering transparent multi-band spectral denoising, fractional-ITD binaural orbiting, real-time Chain-of-Thought reasoning, and an interactive **Apple macOS Tahoe / iOS 26–inspired Liquid Glass** interface.

---

## What's New in v2

- **6-Band Complementary Spectral Wiener ANC & Mains De-Hummer (`AdaptiveNoiseGate`)**:
  - Residual-tree 6-band splitter (`120 / 350 / 900 / 2400 / 6000 Hz`) with exact unity reconstruction (`0`-sample buffering delay) and independent per-band minimum-statistics noise floor tracking + Ephraim-Malah Wiener suppression.
  - Surgical narrow-`Q` `50 Hz`, `60 Hz`, `100 Hz`, and `120 Hz` mains hum notch filters (`Q = 8.5 / 10.0`), auto-engaged only when narrowband hum is discriminated from musical sub-bass.
  - 4 selectable operating modes: **Off**, **Light (`-12 dB`)**, **Adaptive AI (`-22 dB`)**, and **Deep Studio (`-32 dB`)**.
- **Genuine On-Device Neural Reasoning Engine (`crates/mx5ic_core/src/ai/`)**:
  - Trained 16-feature → 64 → 64 LayerNorm + GELU MLP (`AcousticReasoningCoreNet`, `90.14%` peak validation scene accuracy) distilled alongside the full 7-model PyTorch suite (44.93 min training across 12 acoustic scenes with hum, hiss, bandwidth truncation, and mud/sibilance degradations).
  - Live 4-step **Chain-of-Thought Reasoning Trace** (`Scene` → `Noise / ANC` → `Tonal Balance` → `Spatial Stage`) smoothed via lock-free EMA interpolation across 1,024-frame sliding context windows.
- **Apple Liquid Glass Desktop Studio & Squircle Icon (`ui/` + `scripts/generate_app_icon.py`)**:
  - Raymarched OpenGL 3.3 Core GLSL shader with 9-tap frosted acrylic backdrop blur, curved-bevel chromatic RGB dispersion, overhead key-light specular rim catchlights, and proportional `AdwaitaSans` typography.
  - Full interactive controls: 16-band real Input vs. Enhanced filterbank spectrum, 8-band draggable Parametric EQ with Reset, 9 acoustic/ANC glass sliders, 3D Spatial Orbit Radar, live Neural Reasoning Console, Source switcher (including live 50 Hz Hum+Hiss ANC demo), and 7 Sound Profile pills.
  - New 2× supersampled superellipse squircle glass app icon installed cleanly across Linux hicolor/pixmap paths and Android `mipmap-*`.
- **Upgraded Android v2 Companion (`android/`, API 29–34)**:
  - Translucent frosted glass UI drawables and capsule pills (`bg_glass_*.xml`, `bg_pill_*.xml`), live ANC dB & SNR pills, ANC Mode & De-Hum controls, 5 precision sliders, and on-device `OnDeviceAudioEngine.java` executing the same 6-band Spectral Wiener ANC and trained `reasoning_weights.json` neural weights in parallel with Android's native `Virtualizer`, `BassBoost`, and `Equalizer`.

---

## Architecture Overview

```
                      +---------------------------------------+
                      |   Linux PipeWire (Mx5ic_Sink) / WAV   |
                      |   Android AudioPlaybackCapture + UDP  |
                      +---------------------------------------+
                                          |
                                          v
                      +---------------------------------------+
                      |     1024-Frame Analysis Ring Window   |
                      | -> 16-Feature Neural Reasoning Engine |
                      | -> 4-Step Chain-of-Thought Policy     |
                      +---------------------------------------+
                                          | (Lock-Free Atomic EMA)
                                          v
    +--------------------------------------------------------------------------+
    |            Zero-Allocation Hard Real-Time Rust DSP Pipeline              |
    |                                                                          |
    |  1. 24 Hz Rumble HPF + Selective 50/60/100/120 Hz Mains De-Hum Notches   |
    |  2. 6-Band Complementary Spectral Wiener ANC + 8.5 kHz De-Hiss Shelf     |
    |  3. 8-Band Parametric Mastering Biquad EQ (60 Hz – 14 kHz)               |
    |  4. Dialogue Formant Enhancer (+6 dB @ 2.4 kHz) & 6.5 kHz De-Esser       |
    |  5. Psychoacoustic Virtual Bass (2nd/3rd Harmonic Exciter < 80 Hz)       |
    |  6. Fractional-ITD 3D Spatial Orbit + Bauer Crossfeed + <10ms Haas       |
    |  7. Equal-Power A/B Crossfader -> -1.00 dBTP Lookahead Brickwall Limiter |
    +--------------------------------------------------------------------------+
```

---

## Deep Neural Reasoning Suite

Bundled offline inside `models/checkpoints/`, `models/exported/`, `/usr/share/mx5ic/models/`, and Android `assets/models/`:

1. **0.58B Conformer Music Intelligence (`mx5ic_conformer_0.5b.pt`, 580.18M params, ~1.11 GB FP16)**: 24-block multi-task Conformer architecture.
2. **Neural Bandwidth Extension (`bwe_restoration.pt` & `bwe_streaming.onnx` Opset 18, 11.23M params)**: Restores attenuated upper frequencies and lossy codec grit using MR-STFT + L1 objectives.
3. **Streaming 4-Stem Separator & Dialogue Mask (`separator_dialogue.pt`, 12.52M params)**: Trained with SI-SDR + vocal masking loss.
4. **3D Spatializer & Binaural Positioning Net (`spatializer.pt`, 6.60M params)**: Estimates safe azimuth trajectories with bass-center anchoring.
5. **Deep DDSP Tone & Dynamics Controller (`tone_controller.pt`, 5.58M params)**: Continuous 8-band EQ and virtual bass regression.
6. **Multi-Genre & Acoustic Quality Analyzer (`genre_analyzer.pt`, 1.52M params)**: Acoustic scene classification and SNR/crest/LUFS prediction.
7. **Embedded Neural Reasoning Core (`reasoning_core.pt` + compiled `trained_weights.rs` + `reasoning_weights.json`)**: Runs zero-allocation inference in microseconds on both Linux and Android.

---

## Quickstart & Installation

### Option 1: Debian / Ubuntu / Pop!_OS (`.deb`)
```bash
sudo dpkg -i dist/mx5ic_0.2.0_amd64.deb
mx5ic
```

### Option 2: Linux Tarball or Portable Zip (`x86_64`)
```bash
tar -xzf dist/mx5ic-linux-x86_64.tar.gz && cd mx5ic && ./run.sh
# or:
unzip mx5ic-portable-linux-x86_64.zip && cd mx5ic && ./run.sh
```

### Option 3: Autonomous Mastering CLI (`mx5ic-enhance`)
```bash
mx5ic-enhance input.wav output.wav --studio --anc adaptive --profile 0
```

### Option 4: Android Companion App (API 29–34 / Android 10–14+)
```bash
adb install -r dist/Mx5ic.apk
```

### Option 5: Unified Build from Source
```bash
./setup.sh
```

---

## Project Documentation

- [`ARCHITECTURE.md`](ARCHITECTURE.md): Signal flow, DSP stages, and isolation design.
- [`MODEL_CARD.md`](MODEL_CARD.md): Complete specs & training metrics of the 7-model AI suite.
- [`BENCHMARKS.md`](BENCHMARKS.md): Measured host soak performance (`RTF 0.015460`, `64.7x`), ONNX streaming check, and package footprints.
- [`CHANGELOG.md`](CHANGELOG.md): Full v0.2.0 and v0.1.0 release notes.
- [`PLATFORM_COMPATIBILITY.md`](PLATFORM_COMPATIBILITY.md): Linux distribution and Android API support.
- [`KNOWN_LIMITATIONS.md`](KNOWN_LIMITATIONS.md): Transparent technical constraints and workarounds.

---

## License

Copyright (c) 2026 Vikalp Sharma. All rights reserved.

This repository is proprietary source code published for viewing only. No permission is granted to copy, modify, redistribute, sublicense, or create derivative works from any file in this repository without explicit prior written permission from the copyright holder. External crates referenced in `Cargo.toml` remain subject to their respective upstream licenses. See [LICENSE](LICENSE) for full terms.
