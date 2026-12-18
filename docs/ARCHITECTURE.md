# SolunarDesk Mobile Architecture

## 1. Design Principles

1. **Viewer-Only Mobile Focus**: Optimized for controlling Windows x64 and macOS Apple Silicon SolunarDesk hosts from iOS and Android phones/tablets.
2. **Strict License Independence**: 100% original implementation in Dart/Flutter and Rust. Zero source files copied from the AGPL-3.0 desktop repository; zero AGPL/GPL dependencies.
3. **Layered Separation**:
   - **Presentation Layer (`lib/features/`)**: Flutter 3 + Riverpod state management, touch/trackpad gesture engine, floating toolbar, virtual modifier keys, and live telemetry HUD.
   - **FFI Bridge Layer (`lib/core/bridge/`)**: Thin `dart:ffi` wrapper around `libsolunar_mobile_core` with a deterministic mock transport fallback so UI work never blocks on native builds.
   - **Wire Framing Layer (`rust/crates/mobile_wire`)**: Zero-dependency Rust crate implementing wire-compatible binary framing for SLNP v1 (`SLNP` 24-byte header, 256/1024-bit SACK), NAT punch probes (`RDP?` / `RDP!`), port hints, and 16-byte gamepad state payloads.
   - **Session & Transport Core (`rust/crates/mobile_core`)**: Async session state machine, signaling & relay client, SLNP UDP / TCP fallback transport, and C-ABI exports.
   - **Platform Decode & Render (Planned Phase 2)**:
     - **iOS**: `VideoToolbox` hardware decode (`H.265` / `H.264` / `AV1`) → `CVPixelBuffer` → `FlutterTexture` (Metal zero-copy).
     - **Android**: `MediaCodec` hardware decode → `SurfaceTexture` → `FlutterTexture`.

## 2. Wire Interoperability Surface

| Layer | Interop Target | Notes |
| :--- | :--- | :--- |
| **Signaling & Relay** | `solunar-signal` / `solunar-relay` | 443-first candidate port probing (`443, 8443, 3478, 5349, 21116, ...`), Proto3 rendezvous envelope |
| **SLNP Transport** | Solunar Pulse v1 | 24-byte header (`SLNP` magic, v1, type, lane, flags, seq, msg_id, frag_idx/cnt, ts_us); 3 lanes (`PRIMARY=0`, `INPUT=1`, `AUDIO=2`) |
| **Session Extensions** | SolunarDesk Desktop Host | `OptionMessage` extension fields `40..44` (FPS mode, max bitrate, mute host speakers, HDR10, scene policy), `Message` field `45` (16B gamepad), `TestDelay` fields `50..51` |

## 3. Delivery Milestones

- **Phase 1 (Current)**: Clean project skeleton, Lunar/Solar themes, Home / Session / Settings UI, independent `mobile_wire` & `mobile_core` crates with unit tests and C-ABI stub.
- **Phase 2**: Live signaling (`solunar-signal`) + Relay/Direct TCP & SLNP UDP transport + X25519/Ed25519/AES-256-GCM session handshake.
- **Phase 3**: Native hardware video decode (`VideoToolbox` / `MediaCodec` → `FlutterTexture`), Opus audio playback, and mobile touch/keyboard/gamepad input injection.
- **Phase 4**: Mobile file transfer browser, remote terminal tab, and multi-monitor/virtual display switching.
