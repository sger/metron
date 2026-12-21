import MetronKit

/// Owns the Rust sampler off the main thread. Each `tick()` blocks for a few
/// tens of milliseconds (process table + IOReport), so it never runs on the
/// main actor.
actor SamplerActor {
    struct Tick: Sendable {
        let snapshot: Snapshot
        let duration: Duration
        let recording: RecordingStatus?
        let qosTimes: [QosTime]
    }

    private let sampler: Sampler

    init(power: Bool = true) throws {
        sampler = try Sampler(power: power)
    }

    /// The next snapshot, how long the Rust tick plus FFI conversion took,
    /// and the recording's state after this tick was written. `inspecting` is
    /// the process whose QoS split is wanted.
    func tick(inspecting pid: Int32?) throws -> Tick {
        let (snapshot, duration) = try Perf.timed("tick") { try sampler.tick() }
        return Tick(
            snapshot: snapshot, duration: duration, recording: sampler.recordingStatus(),
            qosTimes: pid.map(sampler.qosTimes) ?? []
        )
    }

    func topology() -> Topology {
        sampler.topology()
    }

    /// Creates the files; every following tick is written to them.
    func startRecording(system: String, procs: String?, procsMinCpu: Double) throws -> RecordingStatus? {
        try sampler.startRecording(systemPath: system, procsPath: procs, procsMinCpu: procsMinCpu)
        return sampler.recordingStatus()
    }

    /// Closes the files and returns the session's totals.
    func stopRecording() -> RecordingStatus? {
        sampler.stopRecording()
    }
}
