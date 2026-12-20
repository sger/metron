//! Stops the build on anything but macOS with one clear message, instead of
//! a page of unresolved imports from the macOS-only code.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if os != "macos" {
        eprintln!(
            "error: metron-sampler reads macOS APIs and builds only for macOS (target OS: {os})"
        );
        std::process::exit(1);
    }
}
