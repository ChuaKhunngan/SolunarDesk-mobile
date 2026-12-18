#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT_DIR/scripts/activate_env.sh"

mkdir -p "$ROOT_DIR/android/app/src/main/jniLibs"
cd "$ROOT_DIR/rust"

cargo ndk \
  -t arm64-v8a \
  -t x86_64 \
  -o "$ROOT_DIR/android/app/src/main/jniLibs" \
  build -p mobile_core --release

echo "✅ Android Rust 动态库已输出到 android/app/src/main/jniLibs/"
