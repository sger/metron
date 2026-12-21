import AppKit
import MetronKit
import SwiftUI

/// Settings › Recording: the background recorder's switch, state and history.
struct RecordingSettings: View {
    let recorder: BackgroundRecorder

    var body: some View {
        RecordingSettingsContent(
            status: recorder.status, problem: recorder.problem, location: recorder.location,
            isBusy: recorder.isBusy, failure: recorder.failure,
            turnOn: { Task { await recorder.turnOn() } },
            turnOff: { Task { await recorder.turnOff() } },
            deleteHistory: { Task { await recorder.deleteHistory() } }
        )
        .task {
            while !Task.isCancelled {
                await recorder.refresh()
                try? await Task.sleep(for: .seconds(5))
            }
        }
    }
}

struct RecordingSettingsContent: View {
    let status: AgentStatus?
    let problem: AgentStatus.Problem?
    let location: AppLocation
    var isBusy = false
    var failure: String?
    var turnOn: () -> Void = {}
    var turnOff: () -> Void = {}
    var deleteHistory: () -> Void = {}

    @State private var confirmsDelete = false

    private var isOn: Bool { status?.installed == true }

    var body: some View {
        Form {
            Section {
                Toggle(isOn: Binding(get: { isOn }, set: { $0 ? turnOn() : turnOff() })) {
                    Text("Record in the background")
                    Text("Keeps a history while Metron is closed: every 2 seconds the core, power and temperature figures and the busiest processes, plus spikes and alerts. It only reads, and everything stays on this Mac.")
                }
                .disabled(isBusy || status == nil || (location == .temporary && !isOn))
                if location == .temporary {
                    note("Move Metron to Applications first. This copy is running from a temporary place that won't be there at the next login.")
                }
                state
                if let failure { note(failure) }
            }
            Section("History") {
                LabeledContent {
                    Button("Show in Finder") {
                        if let status { NSWorkspace.shared.open(URL(filePath: status.history)) }
                    }
                    Button("Delete History…", role: .destructive) { confirmsDelete = true }
                        .disabled(isBusy)
                } label: {
                    Text(size)
                    Text("Keeps the last 7 days, up to 500 MB.")
                }
                .disabled(status?.historyBytes ?? 0 == 0)
            }
        }
        .formStyle(.grouped)
        .confirmationDialog("Delete the recorded history?", isPresented: $confirmsDelete) {
            Button("Delete History", role: .destructive, action: deleteHistory)
        } message: {
            Text("This can't be undone. CSV recordings aren't affected.")
        }
    }

    @ViewBuilder private var state: some View {
        if isBusy {
            HStack(spacing: 6) {
                ProgressView().controlSize(.small)
                Text("Working…").foregroundStyle(.secondary)
            }
        } else if let problem {
            HStack(alignment: .firstTextBaseline) {
                note(text(for: problem))
                Spacer()
                if problem.canRepair, location == .permanent {
                    Button(repairTitle(for: problem), action: turnOn)
                }
            }
        } else if status?.state == .recording {
            Label {
                Text(isOn ? "Recording" : "Recording, started with `metron agent run` in Terminal")
            } icon: {
                Image(systemName: "record.circle").foregroundStyle(.red)
            }
        }
    }

    private func note(_ text: String) -> some View {
        Label {
            Text(text).fixedSize(horizontal: false, vertical: true)
        } icon: {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
        }
    }

    private func repairTitle(for problem: AgentStatus.Problem) -> String {
        switch problem {
        case .notRunning: "Start"
        case .waitingForApproval: "Try Again"
        default: "Fix"
        }
    }

    private func text(for problem: AgentStatus.Problem) -> String {
        switch problem {
        case .programMissing:
            "The copy of Metron it runs is gone; it was probably moved."
        case .waitingForApproval:
            "It hasn't started. macOS may be asking whether it may run: allow it in System Settings › Privacy & Security."
        case .notRunning:
            "It isn't running."
        case .outdated(let version):
            "It is still running version \(version)."
        case .failing(let reason):
            "Recording is paused: \(reason)"
        }
    }

    private var size: String {
        guard let status, status.historyBytes > 0 else { return "Nothing recorded yet" }
        let size = Int64(status.historyBytes).formatted(.byteCount(style: .file))
        guard let first = status.firstRecord else { return size }
        return "\(size) since \(first.formatted(date: .abbreviated, time: .shortened))"
    }
}
