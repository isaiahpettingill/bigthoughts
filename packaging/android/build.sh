#!/usr/bin/env bash
set -euo pipefail

sdk=${ANDROID_HOME:?Set ANDROID_HOME to the Android SDK directory}
ndk="$sdk/ndk/29.0.14206865/toolchains/llvm/prebuilt/linux-x86_64/bin"
version_name=${BIGTHOUGHTS_VERSION:-$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["package"]["version"])')}
version_code=${1:?Pass an Android version code}

export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$ndk/aarch64-linux-android28-clang"
export CC_aarch64_linux_android="$CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER"
export AR_aarch64_linux_android="$ndk/llvm-ar"
cargo build --locked --release --lib --target aarch64-linux-android

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/jniLibs/arm64-v8a" "$work/assets" dist
cp LICENSE assets/{LUCIDE-LICENSE,STIX-OFL,LATEX-RUST-NOTICE,TYLAX-LICENSE}.txt "$work/assets/"
cp vendor/vello/LICENSE-MIT "$work/assets/VELLO-LICENSE.txt"
mkdir -p "$work/assets/typst"
cp assets/typst/README.md assets/typst/*.tar.gz "$work/assets/typst/"
cp assets/openclipart/CC0.txt "$work/assets/OPENCLIPART-CC0.txt"
cp assets/openclipart/catalog.tsv "$work/assets/OPENCLIPART-SOURCES.tsv"

"$ndk/llvm-strip" --strip-unneeded target/aarch64-linux-android/release/libbigthoughts.so \
    -o "$work/jniLibs/arm64-v8a/libbigthoughts.so"

# Merge the Play Services AARs, manifests, resources and DEX with the Android plugin.
if [[ -z ${GRADLE_BIN:-} ]]; then
    curl --retry 3 -fsSL https://services.gradle.org/distributions/gradle-8.14.3-bin.zip -o "$work/gradle.zip"
    echo "bd71102213493060956ec229d946beee57158dbd89d0e62b91bca0fa2c5f3531  $work/gradle.zip" | sha256sum -c -
    unzip -q "$work/gradle.zip" -d "$work"
    GRADLE_BIN="$work/gradle-8.14.3/bin/gradle"
fi
"$GRADLE_BIN" --no-daemon -p android -Pstaging="$work" -PversionName="$version_name" \
    -PversionCode="$version_code" assembleRelease
cp android/build/outputs/apk/release/*-release-unsigned.apk dist/BigThoughts-android-unsigned.apk
"$sdk/build-tools/35.0.1/zipalign" -c -P 16 4 dist/BigThoughts-android-unsigned.apk
