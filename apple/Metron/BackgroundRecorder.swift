import Foundation
import MetronKit
import Observation

/// Turns the background recorder on and off by running the bundled
/// `metron agent …`, so installing works the same here and in Terminal.
@MainActor @Observable
final class BackgroundRecorder {
    private(set) var status: AgentStatus?
    /// A command is running; installing can take a few seconds.
    private(set) var isBusy = false
    /// Why turning it on or off, or reading its status, failed.
    var failure: String? { commandFailure ?? statusFailure }

    private var commandFailure: String?
    private var statusFailure: String?

    @ObservationIgnored let location = AppLocation(path: Bundle.main.bundlePath)
    @ObservationIgnored let appVersion =
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"

    var problem: AgentStatus.Problem? { status?.problem(appVersion: appVersion) }

    func refresh() async {
        guard !isBusy else { return }
        do {
            let status = try AgentStatus.decode(try await Self.metron("agent", "status", "--json"))
            // A command that started meanwhile will read the status itself.
            if !isBusy, status != self.status { self.status = status }
            if statusFailure != nil { statusFailure = nil }
        } catch {
            statusFailure = error.localizedDescription
        }
    }

    /// Also repairs: installing again points the login item at this app and
    /// restarts the recorder.
    func turnOn() async {
        await perform([["install"]])
    }

    func turnOff() async {
        await perform([["uninstall"]])
    }

    func deleteHistory() async {
        // The recorder has the files open, so it stops for a moment.
        let stop = ["uninstall", "--delete-history"]
        await perform(status?.installed == true ? [stop, ["install"]] : [stop])
    }

    private func perform(_ commands: [[String]]) async {
        guard !isBusy else { return }
        isBusy = true
        commandFailure = nil
        do {
            for command in commands { _ = try await Self.metron(["agent"] + command) }
        } catch {
            commandFailure = error.localizedDescription
        }
        isBusy = false
        await refresh()
    }

    private struct CommandError: LocalizedError {
        let errorDescription: String?
    }

    private nonisolated static func metron(_ arguments: String...) async throws -> Data {
        try await metron(arguments)
    }

    /// Runs the bundled command and returns what it printed.
    private nonisolated static func metron(_ arguments: [String]) async throws -> Data {
        let process = Process()
        process.executableURL = Bundle.main.bundleURL.appending(path: "Contents/Helpers/metron")
        process.arguments = arguments
        let (output, errors) = (Pipe(), Pipe())
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = output
        process.standardError = errors
        try await withCheckedThrowingContinuation { (done: CheckedContinuation<Void, any Error>) in
            process.terminationHandler = { _ in done.resume() }
            do {
                try process.run()
            } catch {
                process.terminationHandler = nil
                done.resume(throwing: error)
            }
        }
        // Both are far smaller than a pipe's buffer.
        let data = try output.fileHandleForReading.readToEnd() ?? Data()
        guard process.terminationStatus == 0 else {
            let message = String(decoding: try errors.fileHandleForReading.readToEnd() ?? Data(), as: UTF8.self)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            throw CommandError(errorDescription: message.hasPrefix("Error: ") ? String(message.dropFirst(7)) : message)
        }
        return data
    }
}
