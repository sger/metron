#!/usr/bin/env bash
# Builds the GPUI app (app/) and puts it into a bundle: build/app/Metron Next.app.
# It has a name, an id and settings of its own, so it runs beside Metron.
# No Xcode project and no Metal Toolchain needed.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP="$ROOT/build/app/Metron Next.app"
ICONS="$ROOT/apple/Metron/Assets.xcassets/AppIcon.appiconset"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/app/Cargo.toml" | head -1)"

export MACOSX_DEPLOYMENT_TARGET=15.0
(cd "$ROOT/app" && cargo build --release --locked)

mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$ROOT/app/target/release/metron-app" "$APP/Contents/MacOS/metron-app"

ICONSET="$(mktemp -d)/Metron.iconset"
mkdir "$ICONSET"
cp "$ICONS"/icon_*.png "$ICONSET"
iconutil --convert icns --output "$APP/Contents/Resources/Metron.icns" "$ICONSET"
rm -r "$(dirname "$ICONSET")"

cat >"$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Metron Next</string>
<key>CFBundleExecutable</key><string>metron-app</string>
<key>CFBundleIdentifier</key><string>com.spirosgerokostas.metron.next</string>
<key>CFBundleIconFile</key><string>Metron</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$VERSION</string>
<key>CFBundleVersion</key><string>$VERSION</string>
<key>LSMinimumSystemVersion</key><string>15.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
# `metron`, which records in the background.
"$ROOT/scripts/build-cli.sh" "$APP/Contents" >/dev/null
codesign --force --options runtime --sign - "$APP" 2>/dev/null
echo "$APP"
