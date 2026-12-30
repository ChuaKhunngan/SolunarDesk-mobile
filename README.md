# SolunarDesk Mobile (`v1.0.0`)

Independent, clean-room Android remote desktop viewer client (Flutter + Rust) for connecting to **SolunarDesk** desktop hosts (`1.0.0` and legacy `0.6.x`).

## Highlights

- **SLNP v2.0 + Hybrid PQC Transport**: Native UDP P2P data plane with NIST FIPS 203 (`X25519 + ML-KEM-768`) hybrid key exchange, 1024-bit extended SACK, 0-RTT Cauchy RLNC FEC burst recovery, dedicated priority-0 `LANE_INPUT`, and automatic KCP / Relay fallback.
- **Hardware-First Decoding**: Direct JNI zero-copy pipeline from Rust into Android `MediaCodec` (`SurfaceTexture`) preferring hardware H.265 / H.264 decoders for low power and low latency, with automatic software fallback.
- **Desktop-Aligned Scene Presets**: Office Eco, Balanced, 4:4:4 Editing, and Low-Latency Gaming presets aligned with `SolunarDesk 1.0.0`.
- **Direct Touch & 3-Mode Virtual Keyboard**: Defaults to intuitive Direct Touch (`Tap` = left-click, `Long-press` = right-click, `2-finger drag` = scroll, `2-finger pinch` = 1x–4x zoom, `3-finger tap` = keyboard), plus Trackpad, FPS Look, full PC QWERTY keyboard, live System IME streaming, OS-aware shortcuts, and Bluetooth/USB keyboard & gamepad pass-through.
- **Privacy & Remote Security**: Hardware-backed Android Keystore (AES-256-GCM) password saving, Privacy Screen (black screen on host), Lock After Session End, View-Only anti-accidental-touch mode, Block Remote Input, Mute Remote Speakers, and one-tap Lock / `Ctrl+Alt+Del` / Restart Remote.

## Requirements

- **Android 12 (API 31) or later** (`arm64-v8a` recommended for phones/tablets; `x86_64` and `universal` APKs also provided).
- **Windows Lock Screen Note**: To unlock or interact with a Windows Lock Screen (Secure Desktop), the remote Windows host must run SolunarDesk as an installed Windows Service (or elevated administrator) so Windows UIPI permits synthetic input. You can also tap **CAD (`Ctrl+Alt+Del`)** in the floating dock or IME strip to bring up the password prompt directly.

## Clean-Room & Licensing Policy

- **License**: **Mozilla Public License 2.0 (MPL-2.0)** — see [`LICENSE`](LICENSE) for the full text.
- **Clean-room implementation**: Written independently from scratch using only permissive dependencies across Flutter and Rust, interoperating with SolunarDesk hosts and signaling/relay servers purely via public wire protocols.

## Building from Source

```bash
# 1. Activate isolated Flutter / Rust / Android NDK toolchain
source scripts/activate_env.sh

# 2. Run Rust & Flutter tests
(cd rust && cargo test --offline --workspace)
flutter analyze --no-pub --no-fatal-infos
flutter test --no-pub

# 3. Build release APKs + SHA256SUMS into dist/
bash scripts/build_github_release.sh
```

### Release Signing

`android/app/build.gradle.kts` automatically signs release APKs when `android/key.properties` (excluded from git) or environment variables (`SOLUNAR_KEYSTORE_PATH`, `SOLUNAR_KEYSTORE_PASSWORD`, `SOLUNAR_KEY_ALIAS`, `SOLUNAR_KEY_PASSWORD`) are provided.
