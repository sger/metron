import Foundation
import MetronKit
import Observation

/// UI state. The view layer only reads it; `run()` pulls one snapshot per
/// second from the sampler actor (pull, not push: nothing calls back across
/// the FFI).
@MainActor @Observable
final class MetronModel {
    private(set) var snapshot: Snapshot?
    private(set) var topology: Topology?
    private(set) var error: String?

    /// The process grid's rows for the current snapshot and query.
    private(set) var arrangement = ProcessArrangement()
    /// Bumped on every re-arrange, so the grid skips redundant updates.
    private(set) var arrangementVersion = 0

    /// Scope, layout, filter and sort of the process grid. Everything but the
    /// filter persists across launches.
    var query: ProcessQuery {
        didSet {
            guard query != oldValue else { return }
            QueryDefaults.save(query)
            rearrange()
        }
    }

    /// The selected process, for the inspector (M5).
    var selectedPid: Int32?

    init() {
        query = QueryDefaults.load()
    }

    func run() async {
        let sampler: SamplerActor
        do {
            // Creating the sampler reads the topology and starts IOReport
            // (~120 ms), so do it off the main actor.
            sampler = try await Task.detached { try SamplerActor() }.value
        } catch {
            self.error = String(describing: error)
            return
        }
        topology = await sampler.topology()

        // Tick on a fixed 1 s grid so the interval doesn't drift by the time
        // each sample takes.
        let clock = ContinuousClock()
        var next = clock.now
        while !Task.isCancelled {
            next += .seconds(1)
            do {
                try await Task.sleep(until: next, clock: clock)
            } catch {
                return // cancelled
            }
            do {
                let (snapshot, duration) = try await sampler.tick()
                PerfStats.shared.record("tick", duration)
                self.snapshot = snapshot
                error = nil
                rearrange()
                PerfStats.shared.tickDone(
                    processes: snapshot.processes.count,
                    shown: arrangement.matchedCount
                )
            } catch {
                self.error = String(describing: error)
            }
        }
    }

    private func rearrange() {
        let rows = snapshot?.processes ?? []
        let (result, duration) = Perf.timed("arrange") { arrange(rows, query: query) }
        PerfStats.shared.record("arrange", duration)
        arrangement = result
        arrangementVersion &+= 1
    }
}

/// `ProcessQuery` in UserDefaults (the filter is not saved).
private enum QueryDefaults {
    static func load() -> ProcessQuery {
        let d = UserDefaults.standard
        var q = ProcessQuery()
        if let v = d.string(forKey: "processScope").flatMap(ProcessScope.init) { q.scope = v }
        if let v = d.string(forKey: "processLayout").flatMap(ProcessLayout.init) { q.layout = v }
        if let v = d.string(forKey: "processSort").flatMap(ProcessColumn.init) {
            q.sort = v
            q.ascending = d.bool(forKey: "processAscending")
        }
        return q
    }

    static func save(_ q: ProcessQuery) {
        let d = UserDefaults.standard
        d.set(q.scope.rawValue, forKey: "processScope")
        d.set(q.layout.rawValue, forKey: "processLayout")
        d.set(q.sort.rawValue, forKey: "processSort")
        d.set(q.ascending, forKey: "processAscending")
    }
}
