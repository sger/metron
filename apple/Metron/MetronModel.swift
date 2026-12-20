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
                snapshot = try await sampler.tick()
                error = nil
            } catch {
                self.error = String(describing: error)
            }
        }
    }
}
