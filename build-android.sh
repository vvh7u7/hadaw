#!/usr/bin/env bash

set -e

export ANDROID_HOME="$HOME/Android/Sdk"
export ANDROID_SDK_ROOT="$ANDROID_HOME"
export ANDROID_PLATFORM=35
export ANDROID_JAR="$ANDROID_HOME/platforms/android-35/android.jar"

export RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-z,common-page-size=16384"
unset CARGO_ENCODED_RUSTFLAGS

echo "Building HaDAW for Android ARM64..."
echo "ELF page alignment: 16 KB"
echo "Building Slint / Skia from source..."

FORCE_SKIA_BUILD=1 cargo apk2 build \
    --target aarch64-linux-android \
    --lib

echo
echo "Checking ELF alignment..."

READELF="$ANDROID_HOME/ndk/27.2.12479018/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-readelf"

"$READELF" -lW target/aarch64-linux-android/debug/libhadaw.so

echo
echo "Checking APK alignment..."

"$ANDROID_HOME/build-tools/36.1.0/zipalign" \
    -c -P 16 4 target/debug/apk/hadaw.apk

echo
echo "Build completed!"
