# SolunarDesk Mobile

Independent, clean-room mobile viewer client (iOS & Android) for connecting to **SolunarDesk** desktop hosts.

## Clean-Room & Licensing Policy

- **License**: **Mozilla Public License 2.0 (MPL-2.0)** — file-level weak copyleft, compatible with Google Play, Apple App Store, and commercial distribution.
- **Completely independent codebase**: Written from scratch with zero code copied from the AGPL-3.0 desktop project.
- **Permissive dependencies only**: Uses only MIT / Apache-2.0 / BSD-3-Clause / ISC libraries across Flutter and Rust.
- **Wire-protocol interoperability only**: Interoperates with SolunarDesk desktop hosts and `solunar-signal` / `solunar-relay` servers solely via public wire framing and message specifications.

## Architecture Overview

```text
SolunarDesk-mobile/
├── lib/                     # Flutter 3 UI (iOS & Android Viewer)
│   ├── core/
│   │   ├── bridge/          # Dart FFI bridge + mock fallback for UI dev
│   │   ├── models/          # Device, Session, ScenePolicy, Telemetry
│   │   └── theme/           # Lunar Dark & Solar Light Material 3 themes
│   └── features/
│       ├── home/            # Quick connect, favorites, recent hosts
│       ├── session/         # Fullscreen canvas, touch/trackpad, HUD, toolbar
│       └── settings/        # Signal/relay servers, controls, appearance
├── rust/                    # Independent pure-Rust mobile engine
│   ├── Cargo.toml           # Workspace manifest
│   └── crates/
│       ├── mobile_wire/     # Clean-room wire framing (SLNP, punch, gamepad)
│       └── mobile_core/     # Session state machine, transport traits, C-ABI FFI
└── docs/
    └── ARCHITECTURE.md      # Detailed architecture & milestone roadmap
```

## Getting Started

1. **Initialize platform runners (iOS / Android)** once Flutter SDK is on your `PATH`:
   ```bash
   flutter create --platforms=ios,android --org com.solunardesk --project-name solunardesk_mobile .
   flutter pub get
   ```
   *(Note: Keep existing `lib/` and `pubspec.yaml` when prompted, or run `flutter create` in a temp folder and copy `ios/` + `android/`.)*
2. **Run Rust unit tests**:
   ```bash
   cd rust && cargo test
   ```
3. **Run Flutter app**:
   ```bash
   flutter run
   ```
