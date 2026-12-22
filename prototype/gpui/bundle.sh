#!/usr/bin/env bash
# Builds the prototype and puts it into an app bundle, with a name and settings
# of its own. Usage: ./bundle.sh [official|fast]  ->  build/gpui/Metron GPUI <kind>.app
set -euo pipefail
KIND="${1:-official}"
HERE="$(cd "$(dirname "$0")" && pwd)"
BUILD="$HERE/../../build/gpui"
export MACOSX_DEPLOYMENT_TARGET=15.0 CARGO_TARGET_DIR="$BUILD/$KIND"
(cd "$HERE" && cargo build --release --locked --no-default-features --features "$KIND")
APP="$BUILD/Metron GPUI $KIND.app"
mkdir -p "$APP/Contents/MacOS"
cp "$BUILD/$KIND/release/metron-gpui" "$APP/Contents/MacOS/metron-gpui"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Metron GPUI</string>
<key>CFBundleExecutable</key><string>metron-gpui</string>
<key>CFBundleIdentifier</key><string>com.spirosgerokostas.metron.gpui-prototype</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSMinimumSystemVersion</key><string>15.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
codesign --force --sign - "$APP" 2>/dev/null
echo "$APP"
