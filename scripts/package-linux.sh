#!/usr/bin/env bash
# Usage: ./scripts/package-linux.sh   (makes target/package/EdgeMon-x86_64.AppImage)
# GitHub runs this on Debian, which is old enough for the result to run widely.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

# The official packaging tool and the small program that starts an AppImage,
# pinned to exact releases and checked before use.
releases=https://github.com/AppImage
tool_url=$releases/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
tool_sha=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
runtime_url=$releases/type2-runtime/releases/download/20251108/runtime-x86_64
runtime_sha=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

out="$root/target/package/linux"
dir="$out/EdgeMon.AppDir"
rm -rf "$out"
cargo build --release --locked -p edgemon-native

install -Dm755 target/release/edgemon-native "$dir/usr/bin/edgemon-native"
ln -s usr/bin/edgemon-native "$dir/AppRun"
cp assets/icon.png "$dir/app.edgemon.Native.png"
ln -s app.edgemon.Native.png "$dir/.DirIcon"
cat > "$dir/app.edgemon.Native.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=EdgeMon
Comment=Edge-docked system monitor
Exec=edgemon-native
Icon=app.edgemon.Native
Categories=System;Monitor;
DESKTOP

curl -fsSL -o "$out/appimagetool" "$tool_url"
curl -fsSL -o "$out/runtime" "$runtime_url"
printf '%s  %s\n' "$tool_sha" "$out/appimagetool" "$runtime_sha" "$out/runtime" | sha256sum --check
chmod +x "$out/appimagetool"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$out/appimagetool" --no-appstream \
  --runtime-file "$out/runtime" "$dir" target/package/EdgeMon-x86_64.AppImage
