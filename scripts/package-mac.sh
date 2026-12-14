#!/usr/bin/env bash
# Usage: ./scripts/package-mac.sh   (makes target/package/EdgeMon.dmg, Apple Silicon)
#        ./scripts/package-mac.sh --app   (only target/package/mac/dmg/EdgeMon.app)
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
PATH="$HOME/.cargo/bin:$PATH"

out="$root/target/package/mac"
app="$out/dmg/EdgeMon.app"
rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources"

# The build also says where it put the music card's helper library.
built="$(cargo build --release -p edgemon-native --message-format=json | python3 -c '
import json, sys
for line in sys.stdin:
    message = json.loads(line)
    if message.get("reason") == "build-script-executed" and "edgemon-core" in message["package_id"]:
        print(message["out_dir"])')"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' crates/native/Cargo.toml)"

cp target/release/edgemon-native "$app/Contents/MacOS/"
cp "$built/media.dylib" "$app/Contents/Frameworks/"
cp assets/EdgeMon.icns "$app/Contents/Resources/"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>app.edgemon.Native</string>
  <key>CFBundleName</key><string>EdgeMon</string>
  <key>CFBundleExecutable</key><string>edgemon-native</string>
  <key>CFBundleIconFile</key><string>EdgeMon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

# Signed without an Apple account: enough to run, not enough to skip the warning.
# With our own certificate (signing-cert-mac.sh) macOS also keeps the app's
# permissions from one build to the next. Only the app needs it, so macOS asks
# about the key once a build.
identity="-"
if [[ "$(security find-identity -p codesigning)" == *'"EdgeMon Local Signing"'* ]]; then
  identity="EdgeMon Local Signing"
  echo "Signing with our own certificate: answer Allow if macOS asks."
fi
codesign --force --sign - "$app/Contents/Frameworks/media.dylib"
codesign --force --sign "$identity" "$app"
codesign --verify --strict --deep "$app"

if [ "${1:-}" = "--app" ]; then
  echo "Made $app (version $version)"
  exit 0
fi

ln -s /Applications "$out/dmg/Applications"
hdiutil create -quiet -volname EdgeMon -srcfolder "$out/dmg" -format UDZO "$root/target/package/EdgeMon.dmg"
echo "Made target/package/EdgeMon.dmg (version $version)"
