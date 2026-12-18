#!/usr/bin/env bash
set -euo pipefail

sdk=${ANDROID_HOME:?Set ANDROID_HOME to the Android SDK directory}
tools="$sdk/build-tools/35.0.1"
platform="$sdk/platforms/android-35/android.jar"
ndk="$sdk/ndk/29.0.14206865/toolchains/llvm/prebuilt/linux-x86_64/bin"
version_name=${BIGTHOUGHTS_VERSION:-$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["package"]["version"])')}
version_code=${1:?Pass an Android version code}

export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$ndk/aarch64-linux-android28-clang"
export CC_aarch64_linux_android="$CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER"
export AR_aarch64_linux_android="$ndk/llvm-ar"
cargo build --locked --release --lib --target aarch64-linux-android

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
source_dir=android/src/main
mkdir -p "$work/classes" "$work/dex/lib/arm64-v8a" "$work/assets" dist
cp LICENSE assets/{LUCIDE-LICENSE,STIX-OFL,LATEX-RUST-NOTICE,TYLAX-LICENSE}.txt "$work/assets/"
cp vendor/vello/LICENSE-MIT "$work/assets/VELLO-LICENSE.txt"
mkdir -p "$work/assets/typst"
cp assets/typst/README.md assets/typst/*.tar.gz "$work/assets/typst/"
cp assets/openclipart/CC0.txt "$work/assets/OPENCLIPART-CC0.txt"
cp assets/openclipart/catalog.tsv "$work/assets/OPENCLIPART-SOURCES.tsv"

"$tools/aapt2" compile --dir "$source_dir/res" -o "$work/resources.zip"
"$tools/aapt2" link -I "$platform" --manifest "$source_dir/AndroidManifest.xml" \
    --version-code "$version_code" --version-name "$version_name" \
    -A "$work/assets" -o "$work/unaligned.apk" "$work/resources.zip"

javac --release 8 -classpath "$platform" -d "$work/classes" \
    "$source_dir/java/app/bigthoughts/MapActivity.java"
"$tools/d8" --release --min-api 28 --lib "$platform" --output "$work/dex" \
    "$work/classes/app/bigthoughts/MapActivity.class"

"$ndk/llvm-strip" --strip-unneeded target/aarch64-linux-android/release/libbigthoughts.so \
    -o "$work/dex/lib/arm64-v8a/libbigthoughts.so"
(
    cd "$work/dex"
    zip -q -0 "$work/unaligned.apk" classes.dex lib/arm64-v8a/libbigthoughts.so
)
"$tools/zipalign" -f -P 16 4 "$work/unaligned.apk" dist/BigThoughts-android-unsigned.apk
