import MetronKit
import SwiftUI
import UserNotifications

/// Opens the Timeline window at something. Every window has it in its
/// environment, so a click anywhere leads there.
struct ShowInTimeline {
    enum Subject: Equatable {
        /// A moment, with these names (or an alert's pattern) drawn.
        case moment(Date, about: [String])
        /// These names, in whatever time the Timeline shows.
        case processes([String])
    }

    fileprivate var open: @MainActor (Subject) -> Void = { _ in }

    init(open: @escaping @MainActor (Subject) -> Void = { _ in }) { self.open = open }

    @MainActor func callAsFunction(_ subject: Subject) { open(subject) }

    @MainActor func callAsFunction(_ event: MetronEvent) { open(.moment(event.time, about: event.processNames)) }
}

extension EnvironmentValues {
    @Entry var showInTimeline = ShowInTimeline()
}

extension MetronEvent {
    /// Whose lines the Timeline draws for it. An alert's name is its rule's
    /// pattern. A summary line ("25 processes started") is about nobody.
    var processNames: [String] {
        switch kind {
        case .spike, .alert: [name]
        case .started, .exited, .quit, .action: pid == nil ? [] : [name]
        case .thermal, .frontmost, .recording: []
        }
    }
}

extension View {
    /// Gives this window's views a way to open the Timeline.
    func opensTimeline(_ timeline: TimelineModel) -> some View {
        modifier(TimelineOpener(timeline: timeline))
    }
}

private struct TimelineOpener: ViewModifier {
    let timeline: TimelineModel
    @Environment(\.openWindow) private var openWindow

    func body(content: Content) -> some View {
        content.environment(\.showInTimeline, ShowInTimeline { subject in
            openWindow(id: "timeline")
            Task { await timeline.show(subject) }
        })
    }
}

/// Posts alert notifications, and shows them even while Metron is in front.
@MainActor @Observable
final class Notifier {
    static let shared = Notifier()

    /// The alert whose notification was clicked last, until the app has
    /// opened it. A click can also launch Metron.
    var clicked: MetronEvent?

    @ObservationIgnored private let delegate = Delegate()

    private init() {
        UNUserNotificationCenter.current().delegate = delegate
    }

    /// Asks once; macOS remembers the answer.
    func requestPermission() {
        Task {
            _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])
        }
    }

    func post(_ alert: MetronEvent) {
        let content = UNMutableNotificationContent()
        content.title = "Metron alert: \(alert.name)"
        content.body = alert.detail
        content.sound = .default
        content.userInfo = Self.userInfo(alert)
        let request = UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil)
        Task { try? await UNUserNotificationCenter.current().add(request) }
    }

    nonisolated static func userInfo(_ alert: MetronEvent) -> [String: Any] {
        ["time": NSNumber(value: alert.timeMs), "name": alert.name, "detail": alert.detail]
    }

    nonisolated static func alert(_ userInfo: [AnyHashable: Any]) -> MetronEvent? {
        guard let time = userInfo["time"] as? NSNumber, let name = userInfo["name"] as? String else { return nil }
        return MetronEvent(
            timeMs: time.uint64Value, kind: .alert, pid: nil, name: name, detail: userInfo["detail"] as? String ?? ""
        )
    }

    private final class Delegate: NSObject, UNUserNotificationCenterDelegate, Sendable {
        nonisolated func userNotificationCenter(
            _ center: UNUserNotificationCenter, willPresent notification: UNNotification
        ) async -> UNNotificationPresentationOptions {
            [.banner, .sound]
        }

        nonisolated func userNotificationCenter(
            _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
        ) async {
            guard response.actionIdentifier == UNNotificationDefaultActionIdentifier,
                  let alert = Notifier.alert(response.notification.request.content.userInfo)
            else { return }
            await MainActor.run { Notifier.shared.clicked = alert }
        }
    }
}
