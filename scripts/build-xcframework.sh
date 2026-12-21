#!/usr/bin/env bash
# Build the Rust core as a static library, generate its Swift bindings with
# UniFFI, and package both for the MetronKit Swift package:
#
#   apple/MetronKit/MetronFFI.xcframework            (libmetron_ffi.a + C header + modulemap)
#   apple/MetronKit/Sources/MetronKit/Generated/      (metron_ffi.swift)
#
# Both outputs are generated; they are not checked in.
#
# Usage: scripts/build-xcframework.sh [--debug]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET="aarch64-apple-darwin"
PROFILE="release"
CARGO_FLAGS=(--release)
if [[ "${1:-}" == "--debug" ]]; then
    PROFILE="debug"
    CARGO_FLAGS=()
fi

KIT="$ROOT/apple/MetronKit"
XCFRAMEWORK="$KIT/MetronFFI.xcframework"
GENERATED="$KIT/Sources/MetronKit/Generated"
LIB="$ROOT/target/$TARGET/$PROFILE/libmetron_ffi.a"

source "$ROOT/scripts/cargo-env.sh"

cd "$ROOT"

echo "==> cargo build -p metron-ffi ($PROFILE, $TARGET)"
cargo build "${CARGO_FLAGS[@]}" -p metron-ffi --lib --target "$TARGET"

STAMP="$KIT/.ffi-stamp"
if [[ -d "$XCFRAMEWORK" && -f "$GENERATED/metron_ffi.swift" && -f "$STAMP" && ! "$LIB" -nt "$STAMP" \
    && ! "$ROOT/scripts/patch-bindings.py" -nt "$STAMP" ]]; then
    echo "==> MetronFFI.xcframework is up to date"
    exit 0
fi

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

echo "==> uniffi-bindgen generate (swift)"
cargo run -q "${CARGO_FLAGS[@]}" -p metron-ffi --features bindgen --bin uniffi-bindgen -- \
    generate --library "$LIB" --language swift --out-dir "$TMP/out"

python3 "$ROOT/scripts/patch-bindings.py" "$TMP/out/metron_ffi.swift"

mkdir -p "$TMP/include"
cp "$TMP/out/metron_ffiFFI.h" "$TMP/include/"
cp "$TMP/out/metron_ffiFFI.modulemap" "$TMP/include/module.modulemap"

echo "==> xcodebuild -create-xcframework"
rm -rf "$XCFRAMEWORK"
xcodebuild -create-xcframework \
    -library "$LIB" \
    -headers "$TMP/include" \
    -output "$XCFRAMEWORK" >/dev/null

mkdir -p "$GENERATED"
cp "$TMP/out/metron_ffi.swift" "$GENERATED/metron_ffi.swift"
touch "$STAMP"

echo "==> done: $XCFRAMEWORK"
