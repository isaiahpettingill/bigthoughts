#!/usr/bin/env bash
set -euo pipefail

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fetch() {
    local url=$1 checksum=$2 output=$3
    curl --fail --silent --show-error --location --retry 3 "$url" -o "$output"
    printf '%s  %s\n' "$checksum" "$output" | sha256sum --check --strict
}

fetch https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
    ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 "$work/appimagetool"
fetch https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
    2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d "$work/runtime"
chmod +x "$work/appimagetool"

appdir="$work/BigThoughts.AppDir"
install -Dm755 target/release/bigthoughts "$appdir/usr/bin/bigthoughts"
install -Dm644 packaging/linux/bigthoughts.desktop "$appdir/bigthoughts.desktop"
install -Dm644 packaging/linux/bigthoughts.xml "$appdir/usr/share/mime/packages/bigthoughts.xml"
install -Dm644 assets/bigthoughts.png "$appdir/bigthoughts.png"
install -Dm644 LICENSE "$appdir/usr/share/doc/bigthoughts/LICENSE"
install -m644 vendor/vello/LICENSE-MIT "$appdir/usr/share/doc/bigthoughts/VELLO-LICENSE.txt"
install -m644 assets/{LUCIDE-LICENSE,STIX-OFL,LATEX-RUST-NOTICE,TYLAX-LICENSE}.txt "$appdir/usr/share/doc/bigthoughts/"
install -d "$appdir/usr/share/doc/bigthoughts/typst"
install -m644 assets/typst/README.md assets/typst/*.tar.gz "$appdir/usr/share/doc/bigthoughts/typst/"
install -m644 assets/openclipart/CC0.txt "$appdir/usr/share/doc/bigthoughts/OPENCLIPART-CC0.txt"
install -m644 assets/openclipart/catalog.tsv "$appdir/usr/share/doc/bigthoughts/OPENCLIPART-SOURCES.tsv"
ln -s usr/bin/bigthoughts "$appdir/AppRun"

portable="$work/BigThoughts-Linux-x86_64"
install -Dm755 "$appdir/usr/bin/bigthoughts" "$portable/bigthoughts"
install -Dm644 packaging/linux/bigthoughts.desktop "$portable/share/applications/bigthoughts.desktop"
install -Dm644 packaging/linux/bigthoughts.xml "$portable/share/mime/packages/bigthoughts.xml"
cp -R "$appdir/usr/share/doc/bigthoughts" "$portable/licenses"

mkdir -p dist
tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner \
    -czf dist/BigThoughts-Linux-x86_64.tar.gz -C "$work" "${portable##*/}"
ARCH=x86_64 "$work/appimagetool" --appimage-extract-and-run --runtime-file "$work/runtime" \
    "$appdir" dist/BigThoughts-x86_64.AppImage
