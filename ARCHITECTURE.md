# Mx5ic v2 System Architecture & Technical Specification

## 1. High-Level Design Principles

Mx5ic separates concerns into decoupled execution tiers to guarantee hard real-time safety, zero audible dropouts, zero buffer leaks during silence, and 100% on-device execution:

1. **Audio Callback Path (`crates/mx5ic_core`, Hard Real-Time)**:
   - Strictly zero heap allocations, zero system calls, and lock-free atomics (`EngineControls` + `rtrb`).
   - 6-band Complementary Spectral Wiener Noise Cancellation + selective `50/60/100/120 Hz` De-Hum notches.
   - 8-band Parametric Biquad EQ, Dialogue Formant & De-Esser, Virtual Bass Harmonic Exciter, fractional linear-interpolated ITD 3D Spatial Orbit, Equal-Power Crossfader, and `-1.00 dBTP` Lookahead Brickwall Limiter.
2. **Neural Reasoning & Telemetry Worker (Soft Real-Time)**:
   - Extracts a 16-dimensional acoustic feature vector over a zero-allocation `1,024`-frame circular context window (`21.3 ms @ 48 kHz`), including Goertzel `50/60 Hz` tonal hum ratios, cascade band energy distribution, spectral flux, phase correlation, and minimum-block noise floor ratios.
   - Runs embedded forward inference via `AcousticReasoningCoreNet` weights (`crates/mx5ic_core/src/ai/trained_weights.rs`) and produces a structured 4-step **Chain-of-Thought Reasoning Trace** (`Scene`, `Noise / ANC`, `Tone`, `Spatial`) smoothed via EMA (`alpha = 0.30`).
   - 16-band logarithmic filterbank analyzer (`TelemetryCollector`) continuously tracks raw input vs. enhanced output spectra, ANC suppression in dB, and estimated SNR.
3. **Desktop Presentation (`ui/`, OpenGL 3.3 Core)**:
   - Raymarched Apple Liquid Glass shader (`ui/src/shaders/liquid_glass.frag`) featuring 9-tap backdrop acrylic blur, curved-rim RGB dispersion, specular key-light bevels, cursor caustics, and interactive HUD vector/font batching (`ui/src/ui_renderer.rs`).

---

## 2. Audio Signal Flow & PipeWire Isolation

```
[System Audio Stream: Spotify / Browser / Phone UDP :48100 / WAV]
                             |
                             v
+---------------------------------------------------------------+
| PipeWire Virtual Sink: "Mx5ic_Sink" (Zero alsa_output leak)   |
+---------------------------------------------------------------+
                             |
                             v
+---------------------------------------------------------------+
| Mx5ic v2 Zero-Allocation Rust Audio Pipeline                  |
|                                                               |
| 0. Digital Silence Squelch Guard (< -66 dBFS -> exact 0.0)    |
| 1. 24 Hz Subsonic Rumble HPF + Selective 50/60/100/120 Notch  |
| 2. 6-Band Complementary Spectral Wiener ANC + 8.5k De-Hiss    |
| 3. 8-Band Parametric Mastering Biquad EQ (60 Hz - 14 kHz)     |
| 4. Dialogue 2.4 kHz Formant Boost & 6.5 kHz Dynamic De-Esser  |
| 5. Psychoacoustic Virtual Bass Harmonics (< 80 Hz Exciter)    |
| 6. Fractional-ITD 3D Spatial Orbit + Bauer Crossfeed + Haas   |
| 7. Equal-Power Crossfader -> -1.00 dBTP Brickwall Limiter     |
+---------------------------------------------------------------+
                             |
                             v
[Physical Output / Headphones / Android AudioFlinger In-Place]
```

---

## 3. Technology Stack Summary

| Subsystem | Technologies Selected | Rationale |
| :--- | :--- | :--- |
| **DSP & Reasoning Core** | Rust (`mx5ic_core` v0.2.0), `rtrb`, stack-only arrays | Deterministic real-time latency, memory safety, microseconds neural pass. |
| **Linux Audio** | PipeWire `Mx5ic_Sink` (`pactl`, `pw-link`), UDP `:48100` | Universal Linux low-latency isolation without raw output leakage. |
| **AI Training & Export** | PyTorch 2.12, ONNX Runtime (Opset 18) | Trains 0.58B Conformer, BWE, Separator, DDSP, Spatializer, Genre, and distilled MLP. |
| **Desktop UI** | OpenGL 3.3 Core, GLFW, Apple Liquid Glass GLSL + AdwaitaSans | Tactile refractive acrylic glass UI with 60–340+ FPS hardware rendering. |
| **Android Companion** | Java (SDK 34, minSdk 29), `AudioPlaybackCapture`, Native `AudioEffect`s | Matches Linux 6-band Spectral ANC and neural reasoning weights zero-cloud. |
