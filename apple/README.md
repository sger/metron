# apple/

The macOS app. It is SwiftUI with Swift 6 strict concurrency, and requires macOS 15 or later on Apple Silicon.

| Path | What |
| --- | --- |
| `project.yml` | XcodeGen spec for `Metron.xcodeproj`. The project is generated, so edit this file and never the project itself. |
| `Metron/` | App sources: the window, the core grid and the status bar. |
| `MetronKit/` | Swift package that wraps the Rust core (`MetronFFI.xcframework`) and its UniFFI-generated bindings. |

## Build and run

You need full Xcode, Rust 1.88 or later and XcodeGen (`brew install xcodegen`).

```sh
scripts/build-xcframework.sh    # from the repo root: Rust static lib + Swift bindings
cd apple
xcodegen                        # writes Metron.xcodeproj
open Metron.xcodeproj           # then Run (⌘R)
```

Run the script once by hand. After that, Xcode runs it on every build, both as a scheme pre-action and as a build phase, so Rust changes reach the next Run. When nothing has changed it takes well under a second.

`MetronFFI.xcframework`, `MetronKit/Sources/MetronKit/Generated/` and `Metron.xcodeproj` are generated and not checked in.

If `xcode-select -p` points to the Command Line Tools, the script still finds Xcode at `/Applications/Xcode.app`. For your own `xcodebuild` or `swift test` runs, set `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer`.

## Tests

```sh
cd apple/MetronKit
swift test              # ticks the real Rust sampler through the xcframework
```

## Notes

- **No App Sandbox.** The sandbox blocks `proc_pidinfo` on other processes and the IOKit/IOReport clients Metron reads, so Metron ships outside the Mac App Store.
- **Signing.** Builds are ad-hoc signed with the hardened runtime; libproc, IOKit and IOReport work under it without entitlements. Releases are deliberately not notarized (Metron is open source, for developers). `scripts/package-app.sh` makes the release DMG (see the root README, Releasing).
- **Icon.** `swift scripts/make-icon.swift` (from the repository root) draws every AppIcon size into `Metron/Assets.xcassets`.
- **Linking.** The Rust static library needs IOKit, CoreFoundation, `libIOReport` and `libiconv`; `MetronKit/Package.swift` declares them.
- **Data flow.** The app pulls data rather than receiving it. An actor owns the Rust `Sampler` and calls `tick()` once a second; the main-actor model only stores the immutable `Snapshot` it gets back. No callbacks cross the FFI.
