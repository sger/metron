import AppKit
import Observation

/// What SwiftUI's scenes don't decide: when closing the last window quits,
/// and when Metron has a Dock icon.
@MainActor @Observable final class AppDelegate: NSObject, NSApplicationDelegate {
    /// macOS restores a closed window as closed. That is right at login, but
    /// whoever starts Metron themselves expects to see it.
    private(set) var opensMainWindow = false

    func applicationDidFinishLaunching(_ notification: Notification) {
        opensMainWindow = !Self.startedAtLogin && !Self.isMenuBarOnly
        NotificationCenter.default.addObserver(
            self, selector: #selector(windowCloses), name: NSWindow.willCloseNotification, object: nil
        )
        if Self.isMenuBarOnly {
            // SwiftUI opens the main one whatever its scene says.
            Task { for window in NSApp.windows where Self.isUsersWindow(window) { window.close() } }
        }
    }

    /// Started with `-menuBarOnly` (scripts/live-cost.sh): no window stays open.
    private static let isMenuBarOnly = ProcessInfo.processInfo.arguments.contains("-menuBarOnly")

    private static var startedAtLogin: Bool {
        let event = NSAppleEventManager.shared().currentAppleEvent
        return event?.eventID == AEEventID(kAEOpenApplication)
            && event?.paramDescriptor(forKeyword: AEKeyword(keyAEPropData))?.enumCodeValue
                == OSType(keyAELaunchedAsLogInItem)
    }

    /// With the menu-bar item on, Metron stays there.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        !MenuBarItem.isOn
    }

    /// Windows the user would call one: not panels, nor the menu-bar item.
    static var hasWindows: Bool {
        NSApp.windows.contains {
            isUsersWindow($0) && ($0.isVisible || $0.isMiniaturized)
        }
    }

    private static func isUsersWindow(_ window: NSWindow) -> Bool {
        window.styleMask.contains(.titled) && !(window is NSPanel)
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
