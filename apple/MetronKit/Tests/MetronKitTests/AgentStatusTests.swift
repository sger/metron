import Foundation
import Testing
@testable import MetronKit

@Suite struct AgentStatusTests {
    /// As printed by `metron agent status --json`.
    @Test func decodesTheCommandsOutput() throws {
        let json = """
        {
          "error": null, "first_record_ms": 1797843707000, "history": "/h", "history_bytes": 34601,
          "installed": true, "last_record_ms": 1797843756000, "pid": 45377,
          "program": "/Applications/Metron.app/Contents/Helpers/metron", "program_exists": true,
          "state": "recording", "version": "0.1.0"
        }
        """
        let status = try AgentStatus.decode(Data(json.utf8))
        #expect(status.state == .recording)
        #expect(status.programExists)
        #expect(status.historyBytes == 34601)
        #expect(status.firstRecord == Date(timeIntervalSince1970: 1_797_843_707))
        #expect(status.problem(appVersion: "0.1.0") == nil)

        let off = """
        {"error": null, "first_record_ms": null, "history": "/h", "history_bytes": 0, "installed": false,
         "last_record_ms": null, "pid": null, "program": null, "program_exists": false, "state": "off", "version": null}
        """
        #expect(try AgentStatus.decode(Data(off.utf8)) == AgentStatus(state: .off, installed: false, history: "/h"))
    }

    private func installed(_ state: AgentStatus.State, version: String? = nil, exists: Bool = true, error: String? = nil) -> AgentStatus {
        AgentStatus(
            state: state, installed: true, program: "/metron", programExists: exists,
            version: version, error: error, history: "/h"
        )
    }

    @Test func problems() {
        func problem(_ status: AgentStatus) -> AgentStatus.Problem? { status.problem(appVersion: "0.10.0") }
        #expect(problem(installed(.recording, version: "0.10.0")) == nil)
        #expect(problem(installed(.recording, version: "0.9.1")) == .outdated("0.9.1"))
        #expect(problem(installed(.recording, version: "0.11.0")) == nil) // a newer CLI is fine
        #expect(problem(installed(.recording, exists: false)) == .programMissing)
        #expect(problem(installed(.recording, version: "0.9.1", error: "disk full")) == .failing("disk full"))
        #expect(problem(installed(.waiting)) == .waitingForApproval)
        #expect(problem(installed(.stopped)) == .notRunning)
        // Started by hand in Terminal: nothing to repair.
        #expect(problem(AgentStatus(state: .recording, installed: false, history: "/h")) == nil)
        #expect(!AgentStatus.Problem.failing("disk full").canRepair)
        #expect(AgentStatus.Problem.notRunning.canRepair)
    }

    @Test func locations() {
        #expect(AppLocation(path: "/Applications/Metron.app") == .permanent)
        #expect(AppLocation(path: "/Users/dev/Applications/Metron.app") == .permanent)
        #expect(AppLocation(path: "/Volumes/Metron 0.2.0/Metron.app") == .temporary)
        #expect(AppLocation(path: "/private/var/folders/x/T/AppTranslocation/1/d/Metron.app") == .temporary)
    }
}
