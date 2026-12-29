#!/usr/bin/env bash
# usage: bundle.sh PROGRAM FOLDER   ->  FOLDER/Vezeria.app plus the license files
set -euo pipefail
bin=$1; out=$2
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app="$out/Vezeria.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources"
cp "$bin" "$app/MacOS/vezeria"
sed "s/@VERSION@/$version/" packaging/macos/Info.plist > "$app/Info.plist"
set=$(mktemp -d)/vezeria.iconset
mkdir -p "$set"
for s in 16 32 128 256 512; do
  sips -z $s $s packaging/macos/icon.png --out "$set/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) packaging/macos/icon.png --out "$set/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$set" -o "$app/Resources/vezeria.icns"
# a local signature: Apple Silicon refuses programs without any
codesign --force --sign - "$out/Vezeria.app"
cp LICENSE THIRD_PARTY_NOTICES.html README.md "$out/"
