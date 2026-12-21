import AppKit
import SwiftUI

/// Reports when the window it is in starts and stops being on screen.
/// SwiftUI doesn't tell: the views stay alive while a window is covered, and
/// those of the menu-bar panel while it is closed.
struct WindowWatcher: NSViewRepresentable {
    enum Question {
        /// Open, wherever it is.
        case isOpen
        /// Any part of it can be seen: not minimised, not covered by other
        /// windows, not on another Space, not hidden with the app.
        case isSeen
    }

    let question: Question
    let changed: @MainActor (NSWindow, _ answer: Bool) -> Void

    func makeNSView(context: Context) -> WatchingView {
        WatchingView(question, changed: changed)
    }

    func updateNSView(_ view: WatchingView, context: Context) {
        view.changed = changed
    }

    final class WatchingView: NSView {
        private let question: Question
        var changed: @MainActor (NSWindow, Bool) -> Void
        private var answer = false

        init(_ question: Question, changed: @escaping @MainActor (NSWindow, Bool) -> Void) {
            self.question = question
            self.changed = changed
            super.init(frame: .zero)
        }

        @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

        override func viewDidMoveToWindow() {
            NotificationCenter.default.removeObserver(self)
            guard let window else { return }
            NotificationCenter.default.addObserver(
                self, selector: #selector(check), name: NSWindow.didChangeOcclusionStateNotification, object: window
            )
            check()
        }

        @objc private func check() {
            guard let window else { return }
            let new = switch question {
            case .isOpen: window.isVisible
            case .isSeen: window.occlusionState.contains(.visible)
            }
            guard new != answer else { return }
            answer = new
            changed(window, new)
        }
    }
}
