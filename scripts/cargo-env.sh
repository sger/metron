# Sourced by the build scripts: finds cargo, and runs it with a minimal
# environment, so that what somebody has set for other projects doesn't reach
# rustc and the linker.

# Cargo may not be on the PATH of what started the script.
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"

# MACOSX_DEPLOYMENT_TARGET is the oldest macOS Metron runs on. Rust writes the
# paths of source files into programs; a released one needn't name whose Mac
# it was built on.
cargo() {
    env -i \
        HOME="$HOME" USER="${USER:-}" PATH="$PATH" TMPDIR="${TMPDIR:-/tmp}" \
        ${DEVELOPER_DIR:+DEVELOPER_DIR="$DEVELOPER_DIR"} \
        ${CARGO_HOME:+CARGO_HOME="$CARGO_HOME"} \
        ${RUSTUP_HOME:+RUSTUP_HOME="$RUSTUP_HOME"} \
        ${RUSTUP_TOOLCHAIN:+RUSTUP_TOOLCHAIN="$RUSTUP_TOOLCHAIN"} \
        MACOSX_DEPLOYMENT_TARGET=15.0 \
        CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/build" \
        cargo "$@"
}
