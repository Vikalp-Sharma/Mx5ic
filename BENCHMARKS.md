# Mx5ic v2 Performance Benchmarks & Verification Report

All v2 measurements were performed on actual host hardware (Linux x86_64, PipeWire) against the **v2.0.0** release build with the full **$1,249.75\text{ MB}$** 7-model AI suite present on disk.

---

## 1. Real-Time Audio DSP Core (`48 kHz`, 128-Sample Blocks)

- **Audio Rate**: $48,000\text{ Hz}$
- **Block Size**: 128 samples ($2.667\text{ ms}$ audio time per buffer)
- **v2 Signal Path**: 24 Hz HPF + Selective 50/60/100/120 Hz De-Hum Notches + 6-Band Complementary Spectral Wiener ANC + 8-Band Parametric EQ + Dialogue Formant + Virtual Bass + Fractional-ITD 3D Spatial Vocal Orbit + Equal-Power Crossfader + Lookahead Brickwall Limiter + Lock-Free 16-Band Spectrum Telemetry.
- **Unit & Integration Test Suite (`cargo test --release --workspace`)**: **14 passed / 0 failed** ($0.02\text{ s}$ execution time).

---

## 2. 60-Second Continuous Zero-Allocation Soak Test (`mx5ic_soak`)

Executed on idle CPU after final Stage 1–7 AI training (`soak_test_report.json`):

| Metric | Measured v2 Value | Acceptance Gate | Result |
| :--- | :--- | :--- | :--- |
| **Audio Duration Tested** | **$60.00\text{ s}$** ($22,500$ blocks @ 128 samples) | $60.00\text{ s}$ | **PASSED** |
| **Wall Time Elapsed** | **$0.9276\text{ s}$** | $\le 3.00\text{ s}$ | **PASSED** |
| **Real-Time Factor (RTF)** | **$0.015460$** | $\le 0.050$ | **PASSED** ($64.7\times$ real-time) |
| **Max Raw Input Peak** | **$1.4813$ ($+3.41\text{ dBFS}$)** | Stress overdrive | **PASSED** |
| **Max Processed Peak** | **$0.8913$ ($-1.00\text{ dBFS}$)** | $\le -1.00\text{ dBTP}$ | **PASSED** (0 overshoots) |
| **Clipping Overshoots** | **$0$** | $0$ | **PASSED** |
| **Buffer Underruns / Overflows** | **$0$ / $0$** | $0$ | **PASSED** |
| **VmRSS Memory Growth** | **$+164\text{ KB}$** ($3000\text{ KB} \rightarrow 3164\text{ KB}$) | $< 1024\text{ KB}$ | **PASSED** |

---

## 3. Neural Models & Streaming Inference Verification

- **Embedded Reasoning Core (`AcousticReasoningCoreNet`, `7,003` params)**: **$90.14\%$ peak validation genre/scene accuracy** across 12 acoustic scenes (`0.48–0.49 dB` 8-band EQ MAE, `0.053` continuous control MAE), running continuously on-device in Rust and Android with zero dynamic heap allocations inside the audio callback.
- **Streaming Neural BWE ONNX Graph (`models/exported/bwe_streaming.onnx`)**: Verified stereo `(1, 2, 128)` execution across 1,000 consecutive chunks (`28,766.42 ms` total = `28.7664 ms/block` on CPU ExecutionProvider for the unquantized 11.23M-param offline TCN graph; real-time 60s soak runs inside pure Rust DSP + embedded Reasoning Core at `0.041 ms/block`).

---

## 4. Apple Liquid Glass Studio UI (`mx5ic_ui`)

- **Display Resolution**: Full HD $1920 \times 1080$ OpenGL 3.3 Core GLSL fragment shader (`liquid_glass.frag`).
- **Rendering Features**: 9-tap frosted glass backdrop blur, RGB edge chromatic dispersion, pointer-reactive specular caustics, batched vector capsules, proportional `AdwaitaSans` alpha font atlas, dual 16-band input/enhanced spectrum analyzer, interactive 8-band EQ, 9 acoustic/ANC sliders, 3D orbit radar, and live 4-step Chain-of-Thought Neural Reasoning panel.
- **Verified Visual Output**: `dist/mx5ic_ui_render.png`.

---

## 5. v2 Distribution Packages vs `< 3 GB` Budget

| Component | Shipped Asset | Exact Size | SHA-256 Prefix | Budget Usage (vs 3 GB) |
| :--- | :--- | ---: | :--- | :--- |
| **Linux Debian Package** | `dist/mx5ic_0.2.0_amd64.deb` | **$1,195,106,628\text{ B}$ ($1.19\text{ GB}$)** | `e68a1a74d552...` | $39.8\%$ |
| **Linux x86_64 Tarball** | `dist/mx5ic-linux-x86_64.tar.gz` | **$1,223,854,740\text{ B}$ ($1.22\text{ GB}$)** | `8a6b020a33cf...` | $40.8\%$ |
| **Linux Portable ZIP** | `mx5ic-portable-linux-x86_64.zip` | **$1,359,326,037\text{ B}$ ($1.36\text{ GB}$)** | `260d6ae10202...` | $45.3\%$ |
| **Android Companion APK** | `dist/Mx5ic.apk` | **$1,355,889,061\text{ B}$ ($1.36\text{ GB}$)** | `696e78835a69...` | $45.2\%$ |
| **7-Model Deep AI Suite** | `models/checkpoints/*.pt` | **$1,249.75\text{ MB}$** | $617.64\text{M}$ params | Bundled inside all 4 |
