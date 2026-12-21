import MetronKit

/// Owns the Rust sampler off the main thread. Each `tick()` blocks for a few
/// tens of milliseconds (process table + IOReport), so it never runs on the
/// main actor.
actor SamplerActor {
    /// What the model wants from the next tick. Rules and the Insights reset
    /// travel with it, so they reach Rust in the order the user made them.
    struct Request: Sendable {
        /// The process whose QoS split is wanted.
        var inspecting: Int32?
        var alertRules: [AlertRule] = []
        /// Start the Insights totals again with this tick.
        var resetInsights = false
        /// The Insights window is open.
        var insights = false
        /// GPU and network per process, only read while something shows them.
        var extras = Extras.none
        /// Frequency, power, temperatures and memory, likewise.
        var power = true
    }

    struct Tick: Sendable {
        let snapshot: Snapshot
        /// Process starts, exits and spikes.
        var events: [MetronEvent] = []
        var alerts: [AlertFiring] = []
        /// Nil unless asked for.
        var insights: Insights?
        let duration: Duration
        let recording: RecordingStatus?
        let qosTimes: [QosTime]
    }

    private let sampler: Sampler
    /// The rules Rust has now.
    private var alertRules: [AlertRule] = []
    private var extras = Extras.none
    private var power = true

    init(power: Bool = true) throws {
        sampler = try Sampler(power: power)
    }

    /// The next snapshot with its events and alerts, how long the Rust tick
    /// plus FFI conversion took, and the recording's state after this tick
    /// was written.
    func tick(_ request: Request) throws -> Tick {
        if request.alertRules != alertRules {
            alertRules = request.alertRules
            sampler.setAlertRules(rules: alertRules)
        }
        if request.extras != extras {
            extras = request.extras
            sampler.setExtras(extras: extras)
        }
        if request.power != power {
            power = request.power
            sampler.setPower(on: power)
        }
        if request.resetInsights { sampler.resetInsights() }
        let (tick, duration) = try Perf.timed("tick") { try sampler.tick() }
        return Tick(
            snapshot: tick.snapshot, events: tick.events, alerts: tick.alerts,
            insights: request.insights ? sampler.insights() : nil,
            duration: duration, recording: sampler.recordingStatus(),
            qosTimes: request.inspecting.map(sampler.qosTimes) ?? []
        )
    }

    /// The totals as of the last tick.
    func insights() -> Insights {
        sampler.insights()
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
