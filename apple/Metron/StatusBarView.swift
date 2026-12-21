import MetronKit
import SwiftUI

/// CPU %, load, power, temperature, memory, thermal state, process/thread
/// counts, uptime and the recording indicator.
struct StatusBarView: View {
    let snapshot: Snapshot?
    /// Add each tier's load.
    let showTiers: Bool
    /// Metron's own process.
    let own: ProcessRow?
    /// Processes matching the grid's scope and filter.
    let shown: Int?
    /// What the search found, added up.
    var matched: ProcessTotals?
    /// Who uses the most CPU right now.
    var busiest: BusyName?
    /// Selects a process.
    var select: (Int32) -> Void = { _ in }
    /// What the user paused, by name.
    var paused: [String] = []
    var resumeAll: () -> Void = {}
    let thermal: ProcessInfo.ThermalState
    let recording: RecordingStatus?
    let recordingError: String?
    let error: String?

    var body: some View {
        HStack(spacing: 16) {
            // Scrolls when the window is too narrow for all of it.
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 16) { figures }.fixedSize()
            }
            .fixedSize(horizontal: false, vertical: true)
            if !paused.isEmpty {
                HStack(spacing: 6) {
                    Label(
                        paused.count == 1 ? "\(paused[0]) paused" : "\(paused.count) paused",
                        systemImage: "pause.circle.fill"
                    )
                    .foregroundStyle(.orange)
                    .lineLimit(1)
                    .help(paused.joined(separator: ", ") + "\nMetron resumes what it paused when you quit it.")
                    Button(paused.count == 1 ? "Resume" : "Resume All", action: resumeAll)
                        .controlSize(.mini)
                }
                .frame(maxWidth: 260)
                .fixedSize(horizontal: true, vertical: false)
            }
            // Outside the scrolling part, so its changing length moves nothing.
            if let busiest {
                Button { select(busiest.pid) } label: {
                    item("Busy", "\(busiest.name), \(busiest.load)").lineLimit(1).truncationMode(.middle)
                }
                .buttonStyle(.plain)
                .frame(maxWidth: 220, alignment: .trailing)
                .help(busiest.count > 1
                    ? "\(busiest.count) processes with this name. Click to select the busiest."
                    : "Uses the most CPU right now. Click to select it.")
            }
            if let own, let cpu = own.cpuAvgPct {
                item(
                    "Metron",
                    "\(ProcessFormat.percent(cpu))%"
                        + (own.footprintBytes.map { " · \(ProcessFormat.bytes($0))" } ?? "")
                )
                .help("What Metron itself uses: CPU as % of one core over the last 60 s, and memory")
            }
            if let recording {
                RecordingIndicator(status: recording)
            } else if let recordingError {
                Label(recordingError, systemImage: "record.circle")
                    .foregroundStyle(.red)
                    .lineLimit(1)
            }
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

    @ViewBuilder private var figures: some View {
        if let s = snapshot {
            item("CPU", String(format: "%.0f%%", s.cpuTotalPct))
            if showTiers {
                ForEach(s.tiers, id: \.index) { tier in
                    item(tier.name, Format.percent(tier.loadPct))
                        .help("Load of the \(tier.coreCount) \(tier.name) cores")
                }
            }
            if let load = s.loadAvg {
                item("Load", ProcessFormat.loadAverage(load))
                    .help("Load average over 1, 5 and 15 minutes: runnable threads, "
                        + "averaged (\(s.cores.count) cores)")
            }
            if let power = s.power {
                item("Chip", String(format: "%.1f W", power.chipW))
            } else if s.powerStatus == .notRead {
                item("Chip", "–") // comes with the next sample
            } else {
                Label("Power unavailable", systemImage: "bolt.slash")
                    .help(s.powerUnavailableReason ?? "")
            }
            if let temp = s.temps?.cpuC {
                item("CPU temp", String(format: "%.0f °C", temp))
            }
            if let m = s.memory {
                item("RAM", String(format: "%.1f / %.1f GB", Double(m.ramUsed) / 1_073_741_824, Double(m.ramTotal) / 1_073_741_824))
                    .help("Memory in use of the installed total; swap \(Format.gigabytes(m.swapUsed))")
                if let pressure = m.pressurePct {
                    item("Pressure", "\(pressure)%")
                        .help("Memory pressure, as Activity Monitor reports it")
                }
            }
            item("Processes", "\(s.processCount)")
            if let matched {
                item("Found", Self.summary(matched))
                    .help("The processes the search found, added up. Memory they share counts more than once.")
            } else if let shown, shown != s.processCount {
                item("Shown", "\(shown)")
            }
            item("Threads", "\(s.threadCount)")
            if let boot = s.bootTimeMs {
                item("Uptime", ProcessFormat.uptime(ms: s.takenAtMs &- min(boot, s.takenAtMs)))
                    .help("Since \(Date(timeIntervalSince1970: Double(boot) / 1000).formatted())")
            }
        }
        HStack(spacing: 4) {
            Text("Thermal").foregroundStyle(.secondary)
            Text(thermal.name)
                .foregroundStyle(thermal == .serious || thermal == .critical ? .red : .primary)
        }
        .help("macOS thermal state (ProcessInfo.thermalState)")
    }

    /// "12 · 45.3% CPU · 1.2 GB".
    private static func summary(_ t: ProcessTotals) -> String {
        [
            String(t.count),
            t.cpuPct.map { "\(ProcessFormat.percent($0))% CPU" },
            t.footprintBytes.map(ProcessFormat.bytes),
        ].compactMap(\.self).joined(separator: " · ")
    }

    private func item(_ label: String, _ value: String) -> some View {
        HStack(spacing: 4) {
            Text(label).foregroundStyle(.secondary)
            Text(value)
        }
    }
}

/// A red dot, the elapsed time and the row count; red text if writing failed.
private struct RecordingIndicator: View {
    let status: RecordingStatus

    var body: some View {
        HStack(spacing: 4) {
            Image(systemName: status.active ? "record.circle.fill" : "exclamationmark.triangle.fill")
                .foregroundStyle(.red)
            if let error = status.error {
                Text("Recording stopped: \(error)").foregroundStyle(.red).lineLimit(1)
            } else {
                Text("REC \(duration(status.seconds)) · \(status.rows) rows")
            }
        }
        .help(status.procsPath.map { "\(status.systemPath)\n\($0)" } ?? status.systemPath)
    }
}
