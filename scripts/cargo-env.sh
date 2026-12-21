# Sourced by the build scripts: finds cargo and full Xcode, and runs cargo
# with a minimal environment. Xcode's build settings (SDKROOT, SWIFT_*, LD_*
# and hundreds more) would otherwise reach rustc and the linker, which then
# warn or cross-compile oddly.

# xcodebuild needs full Xcode, not the Command Line Tools.
if [[ -z "${DEVELOPER_DIR:-}" ]] && [[ "$(xcode-select -p 2>/dev/null)" == *CommandLineTools* ]]; then
    export DEVELOPER_DIR="/Applications/Xcode.app/Contents/Developer"
fi

# Cargo may not be on Xcode's PATH.
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"

# MACOSX_DEPLOYMENT_TARGET matches the app's minimum macOS.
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
