#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

if [[ -f "$ROOT_DIR/scripts/activate_env.sh" ]]; then
  # shellcheck disable=SC1091
  source "$ROOT_DIR/scripts/activate_env.sh"
fi

VERSION="$(grep '^version:' pubspec.yaml | awk '{print $2}' | cut -d+ -f1)"
DIST_DIR="$ROOT_DIR/dist"
mkdir -p "$DIST_DIR"

echo "==> [1/4] Building Rust mobile_core (.so) for arm64-v8a & x86_64..."
(
  cd "$ROOT_DIR/rust"
  cargo ndk --offline -t arm64-v8a -t x86_64 -o "$ROOT_DIR/android/app/src/main/jniLibs" build -p mobile_core --release
)

# Clear stale Flutter lockfile if present
if [[ -n "${FLUTTER_HOME:-}" && -f "$FLUTTER_HOME/bin/cache/lockfile" ]]; then
  rm -f "$FLUTTER_HOME/bin/cache/lockfile"
fi

echo "==> [2/4] Building split-ABI release APKs..."
flutter build apk --release --split-per-abi --target-platform=android-arm64,android-x64 --no-pub

echo "==> [3/4] Building universal release APK..."
flutter build apk --release --target-platform=android-arm64,android-x64 --no-pub

echo "==> [4/4] Packaging artifacts into dist/..."
rm -f "$DIST_DIR"/SolunarDesk-mobile-*.apk "$DIST_DIR/SHA256SUMS.txt"

cp "$ROOT_DIR/build/app/outputs/flutter-apk/app-arm64-v8a-release.apk" \
  "$DIST_DIR/SolunarDesk-mobile-v${VERSION}-android-arm64-v8a.apk"
cp "$ROOT_DIR/build/app/outputs/flutter-apk/app-x86_64-release.apk" \
  "$DIST_DIR/SolunarDesk-mobile-v${VERSION}-android-x86_64.apk"
cp "$ROOT_DIR/build/app/outputs/flutter-apk/app-release.apk" \
  "$DIST_DIR/SolunarDesk-mobile-v${VERSION}-android-universal.apk"

(
  cd "$DIST_DIR"
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 SolunarDesk-mobile-*.apk > SHA256SUMS.txt
  else
    sha256sum SolunarDesk-mobile-*.apk > SHA256SUMS.txt
  fi
)

echo ""
echo "Ready for GitHub Releases ($DIST_DIR):"
ls -lh "$DIST_DIR"
echo ""
cat "$DIST_DIR/SHA256SUMS.txt"
