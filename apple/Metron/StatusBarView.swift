import MetronKit
import SwiftUI

/// CPU %, power, temperature, memory pressure and process/thread counts.
struct StatusBarView: View {
    let snapshot: Snapshot?
    /// Processes matching the grid's scope and filter.
    let shown: Int?
    let error: String?

    var body: some View {
        HStack(spacing: 16) {
            if let s = snapshot {
                item("CPU", String(format: "%.0f%%", s.cpuTotalPct))
                if let power = s.power {
                    item("Chip", String(format: "%.1f W", power.chipW))
                } else {
                    Label("Power unavailable", systemImage: "bolt.slash")
                        .help(s.powerUnavailableReason ?? "")
                }
                if let temp = s.temps?.cpuC {
                    item("CPU temp", String(format: "%.0f °C", temp))
                }
                if let pressure = s.memory?.pressurePct {
                    item("Memory pressure", "\(pressure)%")
                }
                item("Processes", "\(s.processCount)")
                if let shown, shown != s.processCount {
                    item("Shown", "\(shown)")
                }
                item("Threads", "\(s.threadCount)")
            }
            Spacer()
            if let error {
                Label(error, systemImage: "exclamationmark.triangle")
                    .foregroundStyle(.red)
                    .lineLimit(1)
            }
        }
        .font(.caption)
        .monospacedDigit()
        .padding(.horizontal)
        .padding(.vertical, 6)
        .background(.bar)
    }

    private func item(_ label: String, _ value: String) -> some View {
        HStack(spacing: 4) {
            Text(label).foregroundStyle(.secondary)
            Text(value)
        }
    }
}
