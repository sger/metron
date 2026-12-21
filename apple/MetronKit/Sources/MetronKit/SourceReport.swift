import Foundation

/// What Metron can read on this Mac, one line per source, and why the rest
/// isn't there. For the window in the Help menu, and to paste into a bug
/// report: it holds no process, drive or user names.
public struct SourceReport: Equatable, Sendable {
    public enum State: Equatable, Sendable {
        case works
        /// Something of it is missing, or assumed.
        case partly
        case fails
        /// This Mac doesn't have it.
        case absent
        case waiting

        public var text: String {
            switch self {
            case .works: "Works"
            case .partly: "Partly"
            case .fails: "Not available"
            case .absent: "Not on this Mac"
            case .waiting: "Reading…"
            }
        }
    }

    public struct Line: Equatable, Identifiable, Sendable {
        public var name: String
        public var state: State
        public var detail: String
        public var id: String { name }
    }

    public var lines: [Line]

    public init(_ snapshot: Snapshot, topology: Topology) {
        lines = [
            Self.processes(snapshot), Self.fastTier(snapshot), Self.tiers(topology), Self.frequency(snapshot),
            Self.power(snapshot), Self.temperatures(snapshot), Self.fans(snapshot), Self.memory(snapshot),
            Self.gpu(snapshot), Self.perProcess("GPU per process", snapshot.processGpu, works: "Undocumented by Apple."),
            Self.network(snapshot),
            Self.perProcess(
                "Network per process", snapshot.processNetwork, works: "Your own processes only. Undocumented by Apple."
            ),
            Self.drives(snapshot), Self.battery(snapshot),
        ]
    }

    /// Plain text for a bug report.
    public func text(version: String, model: String, macOS: String, chip: String) -> String {
        (["Metron \(version) on \(model), \(chip), macOS \(macOS)", ""]
            + lines.map { "\($0.name): \($0.state.text)" + ($0.detail.isEmpty ? "" : ". \($0.detail)") })
            .joined(separator: "\n") + "\n"
    }

    // MARK: Lines

    private static func processes(_ s: Snapshot) -> Line {
        Line(
            name: "Processes", state: s.processes.isEmpty ? .fails : .works,
            detail: s.restrictedCount == 0 ? "" :
                "Some belong to root or other users. macOS shows only their name, owner and parent without root."
        )
    }

    private static func fastTier(_ s: Snapshot) -> Line {
        let name = "Time on the fastest cores"
        guard s.tiers.count == 2 else {
            return Line(name: name, state: .absent, detail: "macOS counts this for chips with two core tiers.")
        }
        let isRead = s.processes.contains { $0.topTierCpuPct != nil }
        return Line(name: name, state: isRead ? .works : .fails, detail: isRead ? "Your own processes only." : "")
    }

    private static func tiers(_ t: Topology) -> Line {
        let tiers = t.tiers.map { tier in
            let clusters = tier.clusterIds.count
            return "\(tier.name): \(tier.coreCount) cores" + (clusters > 1 ? " in \(clusters) clusters" : "")
        }.joined(separator: ", ")
        guard t.source == .assumed else { return Line(name: "Core tiers", state: .works, detail: tiers + ".") }
        let why = t.note ?? "macOS didn’t say which core belongs to which cluster."
        return Line(name: "Core tiers", state: .partly, detail: "\(tiers). Which core is in which is assumed: \(why)")
    }

    /// IOReport answers for everything below, or for nothing.
    private static func needsIOReport(_ name: String, _ s: Snapshot, _ line: () -> (State, String)) -> Line {
        if let reason = s.powerUnavailableReason { return Line(name: name, state: .fails, detail: reason) }
        // It was off while only the menu-bar item was there.
        if s.powerStatus == .notRead { return Line(name: name, state: .waiting, detail: "") }
        let (state, detail) = line()
        return Line(name: name, state: state, detail: detail)
    }

    private static func frequency(_ s: Snapshot) -> Line {
        needsIOReport("Core frequency", s) {
            // An idle tier has none.
            s.tiers.contains { $0.freqMhz != nil } ? (.works, "") : (.fails, "No core reports one.")
        }
    }

    private static func power(_ s: Snapshot) -> Line {
        needsIOReport("Power", s) {
            guard let power = s.power else { return (.fails, "") }
            guard power.cpuW != nil else { return (.partly, "The CPU counter reads zero while cores are busy.") }
            let source = power.cpuSource == .measured ? "CPU power is measured." : "CPU power is macOS’s estimate."
            return power.systemW == nil ? (.partly, source + " No figure for the whole Mac.") : (.works, source)
        }
    }

    private static func temperatures(_ s: Snapshot) -> Line {
        needsIOReport("Temperatures", s) {
            switch (s.temps?.cpuC, s.temps?.gpuC) {
            case (.some, .some): (.works, "")
            case (.some, nil): (.partly, "CPU only.")
            case (nil, .some): (.partly, "GPU only.")
            case (nil, nil): (.fails, "")
            }
        }
    }

    private static func fans(_ s: Snapshot) -> Line {
        needsIOReport("Fans", s) {
            switch s.fans.count {
            case 0: (.absent, "macOS lists none.")
            case 1: (.works, "1 fan.")
            case let n: (.works, "\(n) fans.")
            }
        }
    }

    private static func memory(_ s: Snapshot) -> Line {
        needsIOReport("Memory", s) {
            guard let memory = s.memory else { return (.fails, "") }
            return memory.pressurePct == nil ? (.partly, "No memory pressure.") : (.works, "")
        }
    }

    private static func gpu(_ s: Snapshot) -> Line {
        needsIOReport("GPU load", s) { s.gpu == nil ? (.fails, "") : (.works, "") }
    }

    private static func perProcess(_ name: String, _ reading: UsageReading?, works: String) -> Line {
        switch reading?.status {
        case nil, .notRead: Line(name: name, state: .waiting, detail: "")
        case .available: Line(name: name, state: .works, detail: works)
        case .unavailable(let reason): Line(name: name, state: .fails, detail: reason)
        }
    }

    private static func network(_ s: Snapshot) -> Line {
        Line(name: "Network", state: s.network == nil ? .fails : .works, detail: "")
    }

    private static func drives(_ s: Snapshot) -> Line {
        let name = "Drives"
        guard let disk = s.disk else { return Line(name: name, state: .fails, detail: "") }
        let (all, healthy) = (disk.drives.count, disk.drives.count { $0.health != nil })
        // The first answer about health takes a moment, and most external
        // drives never give one.
        if healthy == 0 { return Line(name: name, state: .partly, detail: "Traffic, but no drive health.") }
        return Line(
            name: name, state: .works,
            detail: healthy == all ? "Traffic and health." : "Traffic, and health of \(healthy) of \(all) drives."
        )
    }

    private static func battery(_ s: Snapshot) -> Line {
        guard let battery = s.battery else { return Line(name: "Battery", state: .absent, detail: "") }
        let missing = [
            (battery.powerW == nil, "power"), (battery.cycles == nil, "cycles"), (battery.tempC == nil, "temperature"),
            (battery.maxCapacityPct == nil, "maximum capacity"),
        ].filter(\.0).map(\.1)
        return Line(
            name: "Battery", state: missing.isEmpty ? .works : .partly,
            detail: (missing.isEmpty ? "" : "Without \(missing.joined(separator: ", ")). ")
                + "Not tested on a real battery yet: please report what looks wrong."
        )
    }
}
