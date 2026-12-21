#!/usr/bin/env bash
# Build the `metron` command line tool, put it into an app bundle and sign it
# there. The app uses it to record in the background.
#
# Usage: scripts/build-cli.sh <Metron.app>/Contents
#
# Always a release build, also for a Debug app: launchd may run it for days.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET="aarch64-apple-darwin"
CONTENTS="${1:?usage: $0 <Metron.app>/Contents}"
SOURCE="$ROOT/target/$TARGET/release/metron"
HELPER="$CONTENTS/Helpers/metron"
source "$ROOT/scripts/cargo-env.sh"

cd "$ROOT"
echo "==> cargo build -p metron-cli (release, $TARGET)"
cargo build --release -p metron-cli --target "$TARGET"

mkdir -p "$CONTENTS/Helpers"
# A new file, not an overwrite: a recorder may be running the old one, and
# macOS kills a process whose signed file changes under it.
cp "$SOURCE" "$HELPER.new"
codesign --force --options runtime --identifier com.spirosgerokostas.metron.cli --sign - "$HELPER.new"
mv -f "$HELPER.new" "$HELPER"
