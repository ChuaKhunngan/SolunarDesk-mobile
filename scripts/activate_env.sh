#!/usr/bin/env bash
# 使用方式：source "./scripts/activate_env.sh"
# 仅对当前终端会话生效，关闭终端即自动失效，不修改 ~/.zshrc 或全局环境。

export SOLUNAR_FLUTTER_SDK="/Users/kyleotsai/Dev/SolunarFlutter/sdk/flutter"
export SOLUNAR_MOBILE_ENV="/Users/kyleotsai/Dev/SolunarMobileEnv"

# 1. 隔离 Flutter 与 Pub 缓存（复用已有 Flutter SDK，独立 Pub 缓存）
export PUB_CACHE="$SOLUNAR_MOBILE_ENV/pub-cache"
export FLUTTER_SUPPRESS_ANALYTICS="true"

# 2. 隔离 Rust 工具链（不触碰 ~/.rustup 与 ~/.cargo）
export RUSTUP_HOME="$SOLUNAR_MOBILE_ENV/rustup"
export CARGO_HOME="$SOLUNAR_MOBILE_ENV/cargo"

# 3. 隔离 JDK / Android SDK / NDK / Gradle 缓存
if [ -d "$SOLUNAR_MOBILE_ENV/jdk/Contents/Home" ]; then
  export JAVA_HOME="$SOLUNAR_MOBILE_ENV/jdk/Contents/Home"
elif [ -d "$SOLUNAR_MOBILE_ENV/jdk" ]; then
  export JAVA_HOME="$SOLUNAR_MOBILE_ENV/jdk"
fi

export ANDROID_HOME="$SOLUNAR_MOBILE_ENV/android-sdk"
export ANDROID_SDK_ROOT="$ANDROID_HOME"
export ANDROID_USER_HOME="$SOLUNAR_MOBILE_ENV/android-user"
export ANDROID_AVD_HOME="$SOLUNAR_MOBILE_ENV/avd"
export GRADLE_USER_HOME="$SOLUNAR_MOBILE_ENV/gradle-home"
mkdir -p "$ANDROID_USER_HOME"

if [ -d "$ANDROID_HOME/ndk" ]; then
  _latest_ndk="$(ls -1 "$ANDROID_HOME/ndk" 2>/dev/null | sort -V | tail -n 1)"
  if [ -n "$_latest_ndk" ]; then
    export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/$_latest_ndk"
  fi
fi

# 仅在当前 shell 会话前置 PATH
_extra_path="$SOLUNAR_FLUTTER_SDK/bin:$CARGO_HOME/bin:$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator"
if [ -n "${JAVA_HOME:-}" ]; then
  _extra_path="$JAVA_HOME/bin:$_extra_path"
fi
export PATH="$_extra_path:$PATH"

echo "✅ SolunarDesk Mobile 隔离环境已在当前终端激活"
echo "   Flutter : $(command -v flutter 2>/dev/null || echo '未就绪')"
echo "   Cargo   : $(command -v cargo 2>/dev/null || echo '未安装到隔离目录')"
echo "   Java    : $(command -v java 2>/dev/null || echo '未安装到隔离目录')"
echo "   ADB     : $(command -v adb 2>/dev/null || echo '未安装到隔离目录')"
echo "   NDK     : ${ANDROID_NDK_HOME:-未安装到隔离目录}"
