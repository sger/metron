import MetronKit

/// Owns the Rust sampler off the main thread. Each `tick()` blocks for a few
/// tens of milliseconds (process table + IOReport), so it never runs on the
/// main actor.
actor SamplerActor {
    private let sampler: Sampler

    init(power: Bool = true) throws {
        sampler = try Sampler(power: power)
    }

    func tick() throws -> Snapshot {
        try sampler.tick()
    }

    func topology() -> Topology {
        sampler.topology()
    }
}
