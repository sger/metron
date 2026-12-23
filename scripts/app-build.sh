#!/usr/bin/env bash
# Builds Metron.app from app/ (Release), with the `metron` command inside, and
# signs it ad hoc with the hardened runtime: build/app/Metron.app.
#
# Needs Rust and the Command Line Tools, no Xcode project and no Metal
# Toolchain.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP="$ROOT/build/app/Metron.app"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/app/Cargo.toml" | head -1)"

source "$ROOT/scripts/cargo-env.sh"

(cd "$ROOT/app" && cargo build --release --locked)

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$ROOT/app/target/release/metron-app" "$APP/Contents/MacOS/Metron"
iconutil --convert icns --output "$APP/Contents/Resources/Metron.icns" "$ROOT/app/Metron.iconset"
"$ROOT/scripts/licenses.py" "$APP/Contents/Resources/Third-Party Licenses.txt"

cat >"$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Metron</string>
<key>CFBundleDisplayName</key><string>Metron</string>
<key>CFBundleExecutable</key><string>Metron</string>
<key>CFBundleIdentifier</key><string>com.spirosgerokostas.metron</string>
<key>CFBundleIconFile</key><string>Metron</string>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$VERSION</string>
<key>CFBundleVersion</key><string>$VERSION</string>
<key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
<key>LSMinimumSystemVersion</key><string>15.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSHumanReadableCopyright</key><string>Copyright © 2026 Spiros Gerokostas. MIT License.</string>
</dict></plist>
PLIST
plutil -lint -s "$APP/Contents/Info.plist"
# `metron`, which records in the background. From the inside out: the app's
# signature covers it.
"$ROOT/scripts/build-cli.sh" "$APP/Contents" >/dev/null
codesign --force --options runtime --sign - "$APP" 2>/dev/null
echo "$APP"
