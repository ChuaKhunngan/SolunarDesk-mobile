<div align="center">

![SolunarDesk Mobile](docs/images/hero-banner.jpg)

# SolunarDesk Mobile

**Ultra-low-latency, hardware-accelerated Android remote desktop client for SolunarDesk.**

`v1.0.1` · `Android 12+ (API 31)` · `Flutter + Rust` · `MPL-2.0`

[SolunarDesk Desktop](https://chuakhunngan.github.io/SolunarDesk/) · [Features](#features) · [Download & Installation](#download--installation) · [Architecture](#architecture) · [Build from Source](#build-from-source) · [License](#license)

</div>

---

## Overview

**SolunarDesk Mobile** is an independent, clean-room Android viewer built with **Flutter** and **Rust** for connecting to **[SolunarDesk Desktop](https://chuakhunngan.github.io/SolunarDesk/)** hosts. Designed around a native Rust networking core and a zero-copy Android `MediaCodec` rendering pipeline, it delivers smooth 60–120 fps remote desktop sessions with post-quantum hybrid end-to-end encryption, hardware-first video decoding, and touch-native productivity and gaming controls.

<div align="center">

![SolunarDesk Mobile Interface Showcase](docs/images/ui-showcase.jpg)

</div>

---

## Features

### Transport & Security
- **SLNP v2.0 + Hybrid Post-Quantum Encryption**: Native UDP peer-to-peer data plane secured with NIST FIPS 203 (`X25519 + ML-KEM-768`) hybrid key exchange, 1024-bit extended SACK, 0-RTT Cauchy RLNC FEC burst recovery, priority-0 input lane (`LANE_INPUT`), and automatic KCP / Relay fallback.
- **Encrypted Credential Storage**: Optional password remembering backed by Android Keystore (`AES-256-GCM`).
- **Remote Privacy Controls**: Privacy Screen (blacks out the remote display), Auto-Lock on session end, View-Only anti-accidental-touch mode, Block Remote Input, Mute Remote Speakers, and one-tap Lock / `Ctrl+Alt+Del` / Restart Remote.

### Video & Decoding
- **Hardware-First Decoding**: Direct JNI zero-copy video pump from Rust into Android `MediaCodec` (`SurfaceTexture`). Automatically negotiates **H.265 (HEVC) hardware decode** on supported devices for lower bitrate and power consumption, with automatic H.264 and software fallback.
- **Scene Presets**: Instant switching between **Office** (VFR · 60 fps · 4 Mbps), **Cinema** (CFR · 60 fps · 25 Mbps), **Editing** (4:4:4 · 60 fps · 40 Mbps), and **Gaming** (CFR · 120 fps · 50 Mbps).
- **Multi-Display & Adaptive Viewport**: One-tap remote monitor switching, Fit/Fill viewport toggle, 1×–4× pinch zoom, and 3-state screen orientation control (**Auto-Rotate**, **Landscape Lock**, **Portrait Lock**, plus long-press instant restore to Auto).

### Input & Controls
- **Three Touch Modes**: Intuitive **Direct Touch** (tap to click, long-press for right-click, two-finger scroll & pinch zoom, three-finger tap for keyboard), precision **Trackpad**, and **FPS Look**.
- **Three-Mode Virtual Keyboard**: Full **PC QWERTY** layout, live **System IME** streaming for multilingual input, and OS-aware **Shortcuts** deck.
- **Virtual & Hardware Gamepad**: Customizable on-screen overlays (Office, FPS, Action RPG) with drag-to-edit layout and opacity control, plus native Bluetooth/USB keyboard and gamepad pass-through.

### Design & Localization
- **Lunar Dark & Solar Light Themes**: Matches SolunarDesk desktop styling with system theme support.
- **6 Languages**: English, 简体中文, 繁體中文, 日本語, 한국어, and Español.

---

## Download & Installation

Pre-built signed APKs are available on the **Releases** page of this repository:

| Package | Target Devices |
| :--- | :--- |
| `SolunarDesk-mobile-v1.0.1-android-arm64-v8a.apk` | Most modern Android phones & tablets (**recommended**) |
| `SolunarDesk-mobile-v1.0.1-android-x86_64.apk` | x86_64 tablets, Chromebooks, and emulators |
| `SolunarDesk-mobile-v1.0.1-android-universal.apk` | Universal build (`arm64-v8a` + `x86_64`) |
| `SHA256SUMS.txt` | SHA-256 checksums for verifying downloads |

### Requirements
- **Android 12 (API 31) or later**
- **[SolunarDesk Desktop](https://chuakhunngan.github.io/SolunarDesk/)** installed and running on the remote Windows, macOS, or Linux host
- *Windows Lock Screen Note*: Interacting with the Windows Secure Desktop (Lock Screen / UAC) requires the remote host to run SolunarDesk as an installed Windows Service or elevated administrator. Use the **Ctrl+Alt+Del** action in the Quick Controls sheet to bring up the login prompt.

---

## Architecture

```text
Flutter UI (Dart / Riverpod)
 ├── Remote Session, Touch / Keyboard / Gamepad, Telemetry HUD
 ├── dart:ffi ──────────────► Rust Core (mobile_core / mobile_wire)
 │                             ├── Signal v2 WebSocket Rendezvous
 │                             ├── SLNP v2.0 UDP P2P + Hybrid PQC + FEC
 │                             └── Zero-copy JNI Video Pump & Audio Ring
 └── Platform Channels ─────► Android Kotlin Bridge
                               ├── Hardware MediaCodec (H.265 / H.264) → SurfaceTexture
                               ├── AudioTrack Low-Latency PCM Playback
                               └── Hardware Keystore & USB/BT Input Capture
```

---

## Build from Source

### Prerequisites
- Flutter SDK (Dart `>=3.4.0`)
- Rust toolchain with [`cargo-ndk`](https://github.com/bbqsrc/cargo-ndk) and Android targets:
  ```bash
  cargo install cargo-ndk
  rustup target add aarch64-linux-android x86_64-linux-android
  ```
- Android SDK (API 36) & Android NDK (r28+)
- JDK 17

### Build Steps

1. **Install Flutter dependencies**
   ```bash
   flutter pub get
   ```

2. **Build the Rust native core**
   ```bash
   cargo ndk \
     -t arm64-v8a \
     -t x86_64 \
     -o android/app/src/main/jniLibs \
     build --manifest-path rust/Cargo.toml -p mobile_core --release
   ```

3. **Build the Android APK**
   ```bash
   # Split-ABI APKs (arm64-v8a and x86_64)
   flutter build apk --release --split-per-abi

   # Or a single universal APK
   flutter build apk --release
   ```

### Running Tests

```bash
(cd rust && cargo test --workspace)
flutter analyze
flutter test
```

### Signing Release Builds (Optional)

To sign release APKs with your own keystore, create `android/key.properties` (gitignored):

```properties
storeFile=/path/to/your-release.jks
storePassword=your-store-password
keyAlias=your-key-alias
keyPassword=your-key-password
```

Alternatively, supply `SOLUNAR_KEYSTORE_PATH`, `SOLUNAR_KEYSTORE_PASSWORD`, `SOLUNAR_KEY_ALIAS`, and `SOLUNAR_KEY_PASSWORD` as environment variables. Without signing configuration, Gradle falls back to the default debug keystore.

---

## License

**SolunarDesk Mobile** is licensed under the **Mozilla Public License 2.0 (MPL-2.0)**. See [`LICENSE`](LICENSE) for full details.

This project is an independent clean-room implementation written from scratch with permissive Flutter and Rust dependencies, interoperating with SolunarDesk desktop hosts solely over public wire protocols.
