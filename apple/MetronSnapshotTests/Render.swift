import AppKit
import SnapshotTesting
import SwiftUI
import Testing

enum Look: String, CaseIterable, Sendable {
    case light, dark

    @MainActor var appearance: NSAppearance { NSAppearance(named: self == .light ? .aqua : .darkAqua)! }
}

/// The macOS version the pictures were recorded on. Fonts and controls
/// change between versions, so they only count on that one.
enum Recorded {
    private static let file = URL(filePath: #filePath).deletingLastPathComponent()
        .appending(path: "__Snapshots__/recorded-on.txt")

    static let version = (try? String(contentsOf: file, encoding: .utf8))?
        .trimmingCharacters(in: .whitespacesAndNewlines) ?? "none"

    static let current: String = {
        let v = ProcessInfo.processInfo.operatingSystemVersion
        return "\(v.majorVersion).\(v.minorVersion)" + (v.patchVersion > 0 ? ".\(v.patchVersion)" : "")
    }()

    static let isThisMacOS = version == current
}

/// Reports a Retina display, so the pictures are 2× on every monitor.
private final class RetinaWindow: NSWindow {
    override var backingScaleFactor: CGFloat { 2 }
}

/// Draws `view` in an off-screen window. It needs no Screen Recording
/// permission, because the view draws itself.
@MainActor func render(_ view: some View, width: CGFloat, height: CGFloat, look: Look) -> NSImage {
    forgetSavedState()
    let size = NSSize(width: width, height: height)
    let host = NSHostingView(
        rootView: view
            .environment(\.locale, Locale(identifier: "en_US"))
            .environment(\.timeZone, .gmt)
            .frame(width: width, height: height)
            .background(Color(nsColor: .windowBackgroundColor))
    )
    return picture(of: host, size: size, look: look)
}

/// The same for a view that isn't SwiftUI's.
@MainActor func picture(of host: NSView, size: NSSize, look: Look) -> NSImage {
    host.frame = NSRect(origin: .zero, size: size)
    let window = RetinaWindow(contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.appearance = look.appearance
    window.colorSpace = .sRGB
    window.contentView = host
    defer { window.contentView = nil; window.close() }

    // Tables and charts finish their layout on later turns of the run loop.
    for _ in 0..<10 {
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.03))
    }

    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: Int(size.width * 2), pixelsHigh: Int(size.height * 2),
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
    )!.retagging(with: .sRGB)!
    rep.size = size
    host.cacheDisplay(in: host.bounds, to: rep)
    let image = NSImage(size: size)
    image.addRepresentation(rep)
    return image
}

/// Settings the views save; a leftover one would change the next picture.
@MainActor func forgetSavedState() {
    for key in UserDefaults.standard.dictionaryRepresentation().keys
    where key.contains("ProcessGrid") || ["showGraph", "showEvents", "showMenuBarItem"].contains(key) {
        UserDefaults.standard.removeObject(forKey: key)
    }
}

/// Compares `view` with its saved picture. Every pixel must match, but a
/// difference the eye can't see (under 2 %) counts as a match.
@MainActor func expectPicture(
    _ view: some View, _ name: String, _ look: Look, width: CGFloat, height: CGFloat,
    fileID: StaticString = #fileID, file: StaticString = #filePath, line: UInt = #line, column: UInt = #column
) {
    assertSnapshot(
        of: render(view, width: width, height: height, look: look),
        as: .image(precision: 1, perceptualPrecision: 0.98),
        named: look.rawValue,
        fileID: fileID, file: file, testName: name, line: line, column: column
    )
}

@MainActor func expectPicture(
    of view: NSView, _ name: String, _ look: Look,
    fileID: StaticString = #fileID, file: StaticString = #filePath, line: UInt = #line, column: UInt = #column
) {
    assertSnapshot(
        of: picture(of: view, size: view.frame.size, look: look),
        as: .image(precision: 1, perceptualPrecision: 0.98),
        named: look.rawValue,
        fileID: fileID, file: file, testName: name, line: line, column: column
    )
}
