// swift-tools-version: 6.0
// MetronKit: the Rust core (MetronFFI.xcframework) plus its UniFFI Swift
// bindings. Run scripts/build-xcframework.sh first; it generates both.
import PackageDescription

let package = Package(
    name: "MetronKit",
    platforms: [.macOS(.v15)],
    products: [
        .library(name: "MetronKit", targets: ["MetronKit"]),
    ],
    targets: [
        .binaryTarget(name: "MetronFFI", path: "MetronFFI.xcframework"),
        .target(
            name: "MetronKit",
            dependencies: ["MetronFFI"],
            linkerSettings: [
                // What the Rust static library needs at link time
                // (`cargo rustc -- --print native-static-libs`).
                .linkedFramework("IOKit"),
                .linkedFramework("CoreFoundation"),
                .linkedLibrary("IOReport"),
                .linkedLibrary("iconv"),
            ]
        ),
        .testTarget(name: "MetronKitTests", dependencies: ["MetronKit"]),
    ]
)
