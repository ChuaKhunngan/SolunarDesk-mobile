# SolunarDesk Mobile v1.0.0

Android remote desktop viewer aligned with **SolunarDesk Desktop 1.0.0** (MPL-2.0 clean-room Flutter + Rust).

## What's Included

- **Transport & Security**
  - SLNP v2.0 UDP P2P (`X25519 + ML-KEM-768` hybrid PQC, 1024-bit SACK, 0-RTT RLNC FEC, priority-0 `LANE_INPUT` with explicit ACK handshake) with automatic KCP / Relay fallback.
  - End-to-end encryption (`X25519 + XSalsa20-Poly1305`) and hardware-backed Android Keystore (AES-256-GCM) saved passwords.
- **Video & Audio**
  - Hardware-first `MediaCodec` H.265 / H.264 decoding via direct JNI `SurfaceTexture` pipeline with software fallback.
  - Desktop-aligned Scene Presets (Office Eco / Balanced / 4:4:4 Editing / Gaming Low-Latency), multi-display switching, keyframe refresh, and Opus audio playback.
- **Controls & Usability**
  - Default **Direct Touch** mode with smooth click timing (`Tap` = left-click, `Long-press` = right-click, `2-finger drag` = scroll, `2-finger pinch` = zoom/pan, `3-finger tap` = keyboard), plus Trackpad and FPS Look modes.
  - 3-mode floating keyboard (full PC QWERTY, real-time System IME, OS-aware shortcut palette) and Bluetooth/USB keyboard & gamepad pass-through.
  - Bidirectional clipboard sync and automatic reconnect on transient drops.
- **Remote Privacy & System Controls**
  - **Privacy Screen** (live toggle + auto-enable setting + host `BackNotification` sync).
  - **Lock After Session End**, **View-Only** anti-accidental-touch mode, **Block Remote Input**, **Mute Remote Speakers**, and one-tap **Lock Now / Ctrl+Alt+Del / Restart Remote**.

## Downloads

- `SolunarDesk-mobile-v1.0.0-android-arm64-v8a.apk` — Recommended for modern Android phones & tablets (Android 12+ / API 31+).
- `SolunarDesk-mobile-v1.0.0-android-x86_64.apk` — For x86_64 tablets & emulators.
- `SolunarDesk-mobile-v1.0.0-android-universal.apk` — Universal APK containing both ABIs.
- `SHA256SUMS.txt` — Checksums for verifying APK integrity.

## Notes

- Requires **Android 12 (API 31)** or higher.
- Controlling a **Windows Lock Screen** requires the remote Windows host to run SolunarDesk as an installed Windows Service (or elevated administrator) due to Windows UIPI restrictions.
