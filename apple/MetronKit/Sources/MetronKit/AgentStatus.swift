import Foundation

/// The background recorder, as `metron agent status --json` describes it.
public struct AgentStatus: Decodable, Equatable, Sendable {
    public enum State: String, Decodable, Sendable {
        case off, recording
        /// Its process exists but can't start: macOS is asking the user.
        case waiting
        /// Installed, but not running.
        case stopped
    }

    public var state: State
    public var installed: Bool
    /// What starts at login.
    public var program: String?
    public var programExists: Bool
    /// The running recorder's version.
    public var version: String?
    /// Why it isn't writing at the moment.
    public var error: String?
    /// The history folder.
    public var history: String
    public var historyBytes: UInt64
    public var firstRecordMs: UInt64?
    public var lastRecordMs: UInt64?

    public init(
        state: State, installed: Bool, program: String? = nil, programExists: Bool = false,
        version: String? = nil, error: String? = nil, history: String, historyBytes: UInt64 = 0,
        firstRecordMs: UInt64? = nil, lastRecordMs: UInt64? = nil
    ) {
        self.state = state
        self.installed = installed
        self.program = program
        self.programExists = programExists
        self.version = version
        self.error = error
        self.history = history
        self.historyBytes = historyBytes
        self.firstRecordMs = firstRecordMs
        self.lastRecordMs = lastRecordMs
    }

    public static func decode(_ json: Data) throws -> AgentStatus {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try decoder.decode(AgentStatus.self, from: json)
    }

    public var firstRecord: Date? { firstRecordMs.map { Date(timeIntervalSince1970: Double($0) / 1000) } }
    public var lastRecord: Date? { lastRecordMs.map { Date(timeIntervalSince1970: Double($0) / 1000) } }

    /// What keeps an installed recorder from doing its job.
    public enum Problem: Equatable, Sendable {
        /// The app was moved or deleted since.
        case programMissing
        case waitingForApproval
        case notRunning
        /// Still running the version from before an update.
        case outdated(String)
        case failing(String)

        /// Installing again, from this app, fixes it.
        public var canRepair: Bool {
            if case .failing = self { false } else { true }
        }
    }

    public func problem(appVersion: String) -> Problem? {
        guard installed else { return nil }
        // The file can be gone while the process that came from it runs on.
        if !programExists { return .programMissing }
        switch state {
        case .waiting: return .waitingForApproval
        case .off, .stopped: return .notRunning
        case .recording:
            if let error { return .failing(error) }
            if let version, version.compare(appVersion, options: .numeric) == .orderedAscending {
                return .outdated(version)
            }
            return nil
        }
    }
}

/// Whether this copy of the app can install a login item that will still
/// find it later.
public enum AppLocation: Equatable, Sendable {
    case permanent
    /// On the disk image, or where macOS runs a downloaded app that wasn't
    /// moved ("translocation").
    case temporary

    public init(path: String) {
        self = path.contains("/AppTranslocation/") || path.hasPrefix("/Volumes/") ? .temporary : .permanent
    }
}
