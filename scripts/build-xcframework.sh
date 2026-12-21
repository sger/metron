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

# xcodebuild needs full Xcode, not the Command Line Tools.
if [[ -z "${DEVELOPER_DIR:-}" ]] && [[ "$(xcode-select -p 2>/dev/null)" == *CommandLineTools* ]]; then
    export DEVELOPER_DIR="/Applications/Xcode.app/Contents/Developer"
fi

# Cargo may not be on Xcode's PATH.
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"

# Run cargo with a minimal environment. Xcode's build settings (SDKROOT,
# SWIFT_*, LD_* and hundreds more) would otherwise reach rustc and the
# linker, which then warn or cross-compile oddly. MACOSX_DEPLOYMENT_TARGET
# matches the app's minimum macOS.
cargo() {
    env -i \
        HOME="$HOME" USER="${USER:-}" PATH="$PATH" TMPDIR="${TMPDIR:-/tmp}" \
        ${DEVELOPER_DIR:+DEVELOPER_DIR="$DEVELOPER_DIR"} \
        ${CARGO_HOME:+CARGO_HOME="$CARGO_HOME"} \
        ${RUSTUP_HOME:+RUSTUP_HOME="$RUSTUP_HOME"} \
        ${RUSTUP_TOOLCHAIN:+RUSTUP_TOOLCHAIN="$RUSTUP_TOOLCHAIN"} \
        MACOSX_DEPLOYMENT_TARGET=15.0 \
        command cargo "$@"
}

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
