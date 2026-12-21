import AppKit

/// What SwiftUI's scenes don't decide: when closing the last window quits,
/// and when Metron has a Dock icon.
@MainActor final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationDidFinishLaunching(_ notification: Notification) {
        NotificationCenter.default.addObserver(
            self, selector: #selector(windowCloses), name: NSWindow.willCloseNotification, object: nil
        )
    }

    /// With the menu-bar item on, Metron stays there.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        !MenuBarItem.isOn
    }

    /// Windows the user would call one: not panels, nor the menu-bar item.
    static var hasWindows: Bool {
        NSApp.windows.contains {
            $0.styleMask.contains(.titled) && !($0 is NSPanel) && ($0.isVisible || $0.isMiniaturized)
        }
    }

    /// Every window calls this when it appears: AppKit reports nothing for one
    /// that opens behind another app's windows.
    static func showInDock() {
        if NSApp.activationPolicy() != .regular { NSApp.setActivationPolicy(.regular) }
    }

    @objc private func windowCloses(_ note: Notification) {
        // The window is still there during this notification.
        Task { @MainActor in
            if MenuBarItem.isOn, !Self.hasWindows { NSApp.setActivationPolicy(.accessory) }
        }
    }
}
