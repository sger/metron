import MetronKit
import SwiftUI

/// Process starts and exits, CPU spikes, thermal, frontmost-app and
/// recording events, newest first. Clicking a process event selects it; the
/// clock beside a spike or an alert, or the menu of any event, opens its
/// moment in the Timeline.
struct EventLogView: View {
    /// Newest first.
    let entries: [EventLog.Entry]
    let select: (Int32) -> Void
    @Environment(\.showInTimeline) private var showInTimeline

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("Events").font(.caption.weight(.semibold))
                Spacer()
                Text("\(entries.count)").font(.caption).foregroundStyle(.secondary).monospacedDigit()
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
            Divider()
            if entries.isEmpty {
                Text("Nothing yet. Process starts and exits, CPU spikes, alerts and app switches appear here.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                List(entries) { entry in
                    EventRow(event: entry.event)
                        .contentShape(.rect)
                        .onTapGesture {
                            if let pid = entry.event.pid, entry.event.kind != .exited, entry.event.kind != .quit { select(pid) }
                        }
                        .contextMenu { Button("Show in Timeline") { showInTimeline(entry.event) } }
                }
                .listStyle(.plain)
                .environment(\.defaultMinListRowHeight, 18)
            }
        }
    }
}

private struct EventRow: View {
    let event: MetronEvent
    @Environment(\.showInTimeline) private var showInTimeline

    var body: some View {
        HStack(spacing: 8) {
            Text(event.time, format: .dateTime.hour().minute().second())
                .foregroundStyle(.secondary)
                .frame(width: 64, alignment: .leading)
            Image(systemName: Self.symbol(event.kind))
                .foregroundStyle(Self.color(event.kind))
                .frame(width: 14)
            Text(event.name).lineLimit(1)
            if let pid = event.pid {
                Text(String(pid)).foregroundStyle(.secondary)
            }
            Text(event.detail).foregroundStyle(.secondary).lineLimit(1).truncationMode(.tail)
            if event.kind == .spike || event.kind == .alert {
                Button("Show in Timeline", systemImage: "clock.arrow.circlepath") { showInTimeline(event) }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.plain)
                    .foregroundStyle(.secondary)
                    .help("Show in Timeline")
            }
            Spacer(minLength: 0)
        }
        .font(.caption)
        .monospacedDigit()
    }

    private static func symbol(_ kind: MetronEvent.Kind) -> String {
        switch kind {
        case .started: "plus.circle"
        case .exited: "minus.circle"
        case .spike: "bolt.fill"
        case .thermal: "thermometer.medium"
        case .frontmost: "macwindow"
        case .recording: "record.circle"
        case .alert: "bell.fill"
        case .quit: "xmark.octagon"
        case .action: "hand.point.up.left"
        }
    }

    private static func color(_ kind: MetronEvent.Kind) -> Color {
        switch kind {
        case .started: .green
        case .exited: .secondary
        case .spike: .orange
        case .thermal: .red
        case .frontmost: .blue
        case .recording: .red
        case .alert: .red
        case .quit, .action: .secondary
        }
    }
}
