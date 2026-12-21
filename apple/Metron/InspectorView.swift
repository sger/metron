import Charts
import MetronKit
import SwiftUI

/// The selected process: its CPU % next to each tier's load over the last
/// 60 s, every figure the sampler has for it, and its parent chain.
///
/// macOS says how much of a process's CPU ran on the fastest tier (on Macs
/// with two), but not which cluster; the chart adds each tier's load.
struct InspectorView: View {
    let model: MetronModel
    @Environment(\.showInTimeline) private var showInTimeline

    var body: some View {
        if let row = model.inspected {
            let app = model.arrangement.groups[row.pid]
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    Header(
                        model: model,
                        row: row,
                        exited: model.inspectedExited,
                        pinned: model.query.pinned.contains(row.name),
                        processes: app?.count,
                        now: model.snapshot?.takenAtMs,
                        togglePin: { model.togglePin(row.name) },
                        quit: { model.quit(row.pid, force: $0) }
                    )
                    CpuChart(
                        process: model.processHistory.points(for: ProcessKey(row)),
                        system: model.systemHistory,
                        name: row.pid < 0 ? "This app" : "This process",
                        restricted: row.cpuPct == nil,
                        // Redraw once per tick, when the snapshot changes.
                        tick: model.snapshot?.takenAtMs ?? 0,
                        showInTimeline: {
                            // An exited one has left the list.
                            let names = model.arrangement.historyNames(row.pid)
                            showInTimeline(.processes(names.isEmpty || model.inspectedExited ? [row.name] : names))
                        }
                    )
                    Details(row: row, app: appName(of: row), topTier: model.topology?.splitTierName)
                    if !model.inspectedQos.isEmpty { QosSection(times: model.inspectedQos) }
                    if row.pid < 0 {
                        AppProcesses(app: row, arrangement: model.arrangement) { model.selectedPid = $0 }
                    } else {
                        ParentChain(row: row, rows: model.arrangement.rows) { model.selectedPid = $0 }
                    }
                    if let path = row.path { SignatureSection(path: path).id(path) }
                    if row.pid > 0, !row.restricted, !model.inspectedExited, let start = row.startTimeMs {
                        VStack(alignment: .leading, spacing: 14) {
                            OpenFilesSection { openFiles(pid: row.pid, startTimeMs: start) }
                            CommandLineSection { commandLine(pid: row.pid, startTimeMs: start) }
                        }
                        // Another process starts hidden again.
                        .id(ProcessKey(row))
                    }
                }
                .padding()
            }
        } else {
            ContentUnavailableView(
                "No Process Selected",
                systemImage: "sidebar.right",
                description: Text("Select a process in the list to inspect it.")
            )
        }
    }

    /// The app a process belongs to, unless it is that app's own row.
    private func appName(of row: ProcessRow) -> String? {
        guard row.pid > 0, let id = row.appId else { return nil }
        return model.snapshot?.apps.first { $0.id == id }?.name
    }
}

/// Pause or Resume, and Background Mode, for the selected process.
struct PauseButtons: View {
    let model: MetronModel

    var body: some View {
        let offer = model.offer
        let state = offer?.state ?? .init()
        Button(state.isPaused ? "Resume" : "Pause") {
            if let pid = model.selectedPid { model.setPaused(pid, !state.isPaused) }
        }
        .disabled(offer == nil || offer?.pauseRefusal != nil)
        .help(offer?.pauseRefusal?.reason ?? ProcessActions.pauseHelp)
        Toggle("Background Mode", isOn: Binding(
            get: { state.background != .off },
            set: { on in if let pid = model.selectedPid { model.setBackground(pid, on) } }
        ))
        .disabled(offer == nil || offer?.refusal != nil || state.background == .chosen)
        .help(offer?.refusal?.reason
            ?? (state.background == .chosen
                ? ProcessActions.ownBackgroundHelp
                : ProcessActions.backgroundHelp(topTier: model.topology?.splitTierName)))
    }
}

private struct Header: View {
    let model: MetronModel
    let row: ProcessRow
    let exited: Bool
    let pinned: Bool
    /// How many processes it has, if this is an app.
    let processes: Int?
    /// The snapshot's time, for the uptime.
    let now: UInt64?
    let togglePin: () -> Void
    let quit: (_ force: Bool) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .center, spacing: 8) {
                Image(nsImage: ProcessIcons.icon(forPath: row.path))
                    .resizable()
                    .frame(width: 32, height: 32)
                    .accessibilityHidden(true)
                Text(row.name)
                    .font(.title3.weight(.semibold))
                    .lineLimit(2)
                    .textSelection(.enabled)
                Spacer(minLength: 0)
                Button(action: togglePin) {
                    Image(systemName: pinned ? "pin.slash" : "pin")
                }
                .accessibilityLabel(pinned ? "Unpin" : "Pin")
                .help(pinned ? "Stop keeping “\(row.name)” at the top" : "Keep every “\(row.name)” at the top and on the CPU graph")
                Menu {
                    PauseButtons(model: model)
                    Divider()
                    Button("Quit…") { quit(false) }
                    Button("Force Quit…") { quit(true) }
                } label: {
                    Image(systemName: "ellipsis.circle")
                }
                .fixedSize()
                .disabled(exited || row.restricted)
                .help("Pause, Background Mode, Quit")
                .accessibilityLabel("Actions")
            }
            HStack(spacing: 6) {
                // A bare number gets a thousands separator.
                Text(row.pid < 0 ? "\(processes ?? 0) processes" : "PID \(String(row.pid))")
                if let user = row.user { Text("· \(user)") }
                if !exited, let status = row.status {
                    Text("· \(ProcessFormat.status(status))")
                        .foregroundStyle(status == .zombie || status == .stopped ? .orange : .secondary)
                        .help(ProcessFormat.tooltip(.status, row) ?? "")
                }
                if exited {
                    Text("Exited")
                        .font(.caption.weight(.semibold))
                        .padding(.horizontal, 5)
                        .background(.red.opacity(0.15), in: .capsule)
                        .foregroundStyle(.red)
                }
            }
            .font(.callout)
            .foregroundStyle(.secondary)
            if let start = row.startTimeMs {
                let date = Date(timeIntervalSince1970: Double(start) / 1000)
                let running = now.flatMap { $0 >= start && !exited ? $0 - start : nil }
                Text("Started \(date.formatted(date: .abbreviated, time: .standard))"
                    + (running.map { " · running \(ProcessFormat.uptime(ms: $0))" } ?? ""))
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            if let path = row.path {
                HStack(alignment: .firstTextBaseline, spacing: 4) {
                    Text(path)
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                        .lineLimit(3)
                        .truncationMode(.middle)
                        .textSelection(.enabled)
                    Button {
                        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
                    } label: {
                        Image(systemName: "arrow.forward.circle.fill")
                    }
                    .buttonStyle(.borderless)
                    .help("Reveal in Finder")
                    .accessibilityLabel("Reveal in Finder")
                }
            }
        }
    }
}

private struct CpuChart: View {
    let process: [ProcessPoint]
    let system: SystemHistory
    /// What the process's line is called.
    let name: String
    let restricted: Bool
    let tick: UInt64
    let showInTimeline: () -> Void

    private struct Point: Identifiable {
        let id: Int
        let time: Date
        let series: String
        let value: Double
    }

    private func data() -> [Point] {
        let tiers = system.tierNames
        var data: [Point] = []
        for p in process {
            data.append(Point(id: data.count, time: p.time, series: name, value: p.cpuPct))
        }
        for p in system.points.suffix(ProcessHistory.capacity) {
            for (i, load) in p.tierLoadPct.enumerated() where i < tiers.count {
                data.append(Point(id: data.count, time: p.time, series: "\(tiers[i]) load", value: load))
            }
        }
        return data
    }

    var body: some View {
        let end = system.points.last?.time ?? .now
        let window = end.addingTimeInterval(-Double(ProcessHistory.capacity))...end
        let data = data()
        let maxValue = max(100, process.map(\.cpuPct).max() ?? 0)
        let series = [name] + system.tierNames.map { "\($0) load" }
        let colors: [Color] = [TierStyle.total] + system.tierNames.indices.map { TierStyle.color($0) }

        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline) {
                Text("CPU, last 60 s").font(.headline)
                Spacer()
                Button("Show in Timeline", action: showInTimeline)
                    .buttonStyle(.link)
                    .font(.callout)
                    .help("Draw \(name == "This app" ? "its busiest processes" : "its line") over the recorded hours and days")
            }
            if restricted {
                Text("macOS doesn't report CPU figures for this process without root.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Chart(data) { p in
                LineMark(x: .value("Time", p.time), y: .value("%", p.value), series: .value("Series", p.series))
                    .foregroundStyle(by: .value("Series", p.series))
                    .lineStyle(StrokeStyle(lineWidth: p.series == name ? 2 : 1))
            }
            .chartForegroundStyleScale(domain: series, range: colors)
            .chartXScale(domain: window)
            .chartYScale(domain: 0...(maxValue / 100).rounded(.up) * 100)
            .chartXAxis {
                AxisMarks(values: .stride(by: .second, count: 15)) { _ in AxisGridLine() }
            }
            .chartLegend(position: .bottom, alignment: .leading)
            .frame(height: 150)
            .transaction { $0.animation = nil }
            Text("\(name)'s CPU is % of one core (200% = two busy cores). Tier load is % of all the tier's cores.")
                .font(.caption2)
                .foregroundStyle(.secondary)
        }
    }
}

private struct Details: View {
    let row: ProcessRow
    let app: String?
    let topTier: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Details").font(.headline)
            Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 3) {
                item("CPU", text(.cpu, suffix: "%"))
                item("CPU avg (60 s)", text(.cpuAvg, suffix: "%"))
                item("CPU time", text(.cpuTime))
                if let topTier {
                    item("On \(topTier)", onTopTier)
                }
                item("GPU", text(.gpu, suffix: "%"))
                item("Threads", text(.threads))
                item("Memory", text(.footprint))
                if let neural = row.neuralBytes, neural > 0 { item("Neural Engine", ProcessFormat.bytes(neural)) }
                item("Network", network)
                item("Disk read", rate(row.diskReadPerS, total: row.diskRead))
                item("Disk written", rate(row.diskWrittenPerS, total: row.diskWritten))
                item("Wakeups", wakeups)
                item("Energy", energy)
                if row.pid > 0 {
                    item("QoS", text(.qos))
                    item("Nice", text(.nice))
                    item("In background", row.demoted.map { $0 ? "Yes" : "No" } ?? ProcessFormat.missing)
                }
                if let app { item("App", app) }
                if let ppid = row.ppid { item("Parent PID", String(ppid)) }
            }
            .font(.callout)
            if row.pid > 0, let why = ProcessFormat.tooltip(.name, row) {
                Text(why)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func item(_ label: String, _ value: String) -> some View {
        GridRow {
            Text(label).foregroundStyle(.secondary)
            Text(value).monospacedDigit().textSelection(.enabled)
        }
    }

    private func text(_ column: ProcessColumn, suffix: String = "") -> String {
        let t = ProcessFormat.text(column, row)
        return t == ProcessFormat.missing ? t : t + suffix
    }

    private func rate(_ perSecond: Double?, total: UInt64?) -> String {
        guard let total else { return ProcessFormat.missing }
        let now = perSecond.map(ProcessFormat.bytesPerSecond) ?? ProcessFormat.missing
        return "\(now) · \(ProcessFormat.bytes(total)) total"
    }

    /// "↓ 38.8 KB/s · ↑ 4.2 KB/s".
    private var network: String {
        guard let received = row.netInPerS, let sent = row.netOutPerS else { return ProcessFormat.missing }
        return "↓ \(ProcessFormat.bytesPerSecond(received)) · ↑ \(ProcessFormat.bytesPerSecond(sent))"
    }

    /// "12.3% now · 41% of its CPU time".
    private var onTopTier: String {
        guard let now = row.topTierCpuPct else { return ProcessFormat.missing }
        let share = ProcessFormat.topTierShare(row).map { " · \(Format.percent($0 * 100)) of its CPU time" } ?? ""
        return "\(ProcessFormat.percent(now))% now" + share
    }

    private var wakeups: String {
        guard let total = row.wakeups else { return ProcessFormat.missing }
        let now = row.wakeupsPerS.map { String(format: "%.0f/s", $0) } ?? ProcessFormat.missing
        return "\(now) · \(total) total"
    }

    private var energy: String {
        guard let nj = row.energyNj else { return ProcessFormat.missing }
        let now = row.powerW.map(ProcessFormat.power) ?? ProcessFormat.missing
        return "\(now) · " + String(format: "%.1f J total", Double(nj) / 1e9)
    }
}

/// The process's CPU time by QoS class since it started.
private struct QosSection: View {
    let times: [QosTime]

    var body: some View {
        let total = times.reduce(0) { $0 + $1.cpuNs }
        let used = times.filter { $0.cpuNs > 0 }
        VStack(alignment: .leading, spacing: 4) {
            Text("QoS").font(.headline)
                .help("How urgent macOS considers the process's work. Background work runs on the slower tier.")
            if used.isEmpty {
                Text("No CPU time yet.").font(.caption).foregroundStyle(.secondary)
            }
            Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 3) {
                ForEach(used, id: \.qos) { time in
                    let share = Double(time.cpuNs) / Double(max(total, 1))
                    GridRow {
                        Text(time.qos.name).foregroundStyle(.secondary)
                        ProgressView(value: share).frame(width: 80)
                        Text(share < 0.01 ? "<1%" : Format.percent(share * 100)).monospacedDigit()
                        Text(ProcessFormat.cpuTime(time.cpuNs)).monospacedDigit().foregroundStyle(.secondary)
                    }
                }
            }
            .font(.callout)
        }
    }
}

/// An app's busiest processes. Clicking one selects it.
private struct AppProcesses: View {
    let app: ProcessRow
    let arrangement: ProcessArrangement
    let select: (Int32) -> Void

    private static let limit = 10

    var body: some View {
        let all = arrangement.rows.values
            .filter { $0.pid > 0 && $0.appId == app.appId && !arrangement.exited.contains($0.pid) }
            .sorted { ($0.cpuAvgPct ?? -1, $1.pid) > ($1.cpuAvgPct ?? -1, $0.pid) }
        VStack(alignment: .leading, spacing: 4) {
            Text("Busiest processes, last 60 s").font(.headline)
            Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 3) {
                ForEach(all.prefix(Self.limit), id: \.pid) { row in
                    GridRow {
                        Button(row.name) { select(row.pid) }
                            .buttonStyle(.link)
                            .lineLimit(1)
                        Text(ProcessFormat.text(.cpuAvg, row) + (row.cpuAvgPct == nil ? "" : "%"))
                            .monospacedDigit()
                            .gridColumnAlignment(.trailing)
                    }
                }
            }
            .font(.callout)
        }
    }
}

/// The command line, read only when the user asks and forgotten when they
/// select something else: arguments can hold passwords.
struct CommandLineSection: View {
    let read: @Sendable () -> [String]?
    @State var text: String?
    @State private var isMissing = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text("Command line").font(.headline)
                Spacer()
                if let text {
                    Button("Copy") {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(text, forType: .string)
                    }
                    Button("Hide") { self.text = nil }
                } else {
                    Button("Show", action: show)
                        .help("Arguments can hold passwords, so Metron reads them only now and doesn't keep them")
                }
            }
            .controlSize(.small)
            if let text {
                ScrollView {
                    Text(text)
                        .font(.caption.monospaced())
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 160)
                .fixedSize(horizontal: false, vertical: true)
            } else if isMissing {
                Text("macOS doesn't show it.").font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private func show() {
        Task {
            let arguments = await Task.detached { [read] in read() }.value
            (text, isMissing) = (arguments.map(ProcessFormat.commandLine), arguments == nil)
        }
    }
}

/// The process and its ancestors, nearest first. Clicking one selects it.
private struct ParentChain: View {
    let row: ProcessRow
    let rows: [Int32: ProcessRow]
    let select: (Int32) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Parent chain").font(.headline)
            let chain = ancestors()
            if chain.isEmpty {
                Text("No parent in the process table.").font(.caption).foregroundStyle(.secondary)
            }
            ForEach(Array(chain.enumerated()), id: \.element.pid) { depth, ancestor in
                Button {
                    select(ancestor.pid)
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "arrow.turn.left.up")
                            .foregroundStyle(.tertiary)
                        Text(ancestor.name)
                        Text(String(ancestor.pid)).foregroundStyle(.secondary).monospacedDigit()
                    }
                }
                .buttonStyle(.link)
                .padding(.leading, CGFloat(depth) * 10)
            }
        }
    }

    /// Parents up to the root, nearest first; stops at a cycle.
    private func ancestors() -> [ProcessRow] {
        var chain: [ProcessRow] = []
        var seen: Set<Int32> = [row.pid]
        var next = row.ppid
        while let pid = next, seen.insert(pid).inserted, let parent = rows[pid] {
            chain.append(parent)
            next = parent.ppid
        }
        return chain
    }
}
