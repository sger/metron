import AppKit
import Foundation
import SwiftUI
import Testing

/// Signatures of real files: some of macOS, and some these tests make.
@Suite(.serialized) @MainActor struct SignatureTests {
    private let folder = FileManager.default.temporaryDirectory.appending(path: "metron-signature-\(UUID())")

    init() throws { try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true) }

    private func codesign(_ arguments: String...) throws {
        let process = Process()
        process.executableURL = URL(filePath: "/usr/bin/codesign")
        process.arguments = arguments
        process.standardError = Pipe()
        try process.run()
        process.waitUntilExit()
        try #require(process.terminationStatus == 0)
    }

    /// An app with one file in it, signed the way a build on a Mac is. It is
    /// never started.
    private func madeUpApp(_ options: String...) throws -> URL {
        let app = folder.appending(path: "Quill.app"), contents = app.appending(path: "Contents")
        for name in ["MacOS", "Resources"] {
            try FileManager.default.createDirectory(at: contents.appending(path: name), withIntermediateDirectories: true)
        }
        try FileManager.default.copyItem(at: URL(filePath: "/usr/bin/true"), to: contents.appending(path: "MacOS/Quill"))
        let info = ["CFBundleExecutable": "Quill", "CFBundleIdentifier": "com.example.quill", "CFBundlePackageType": "APPL"]
        try PropertyListSerialization.data(fromPropertyList: info, format: .xml, options: 0)
            .write(to: contents.appending(path: "Info.plist"))
        try Data("text".utf8).write(to: contents.appending(path: "Resources/words.txt"))
        let process = ["--force", "--sign", "-"] + options + [app.path]
        let run = Process()
        (run.executableURL, run.arguments, run.standardError) = (URL(filePath: "/usr/bin/codesign"), process, Pipe())
        try run.run()
        run.waitUntilExit()
        try #require(run.terminationStatus == 0)
        return app
    }

    @Test func whoSignedIt() throws {
        defer { try? FileManager.default.removeItem(at: folder) }
        #expect(SignatureReader.read("/bin/ls") == Signature(signer: .apple, identifier: "com.apple.ls"))
        #expect(SignatureReader.read("/nowhere/at/all") == nil)
        let script = folder.appending(path: "script.sh")
        try Data("#!/bin/sh\n".utf8).write(to: script)
        #expect(SignatureReader.read(script.path) == Signature(signer: .unsigned))

        let app = try madeUpApp("--options", "runtime")
        let expected = Signature(signer: .unknown, identifier: "com.example.quill", hardenedRuntime: true)
        // The app and the program in it are the same thing.
        #expect(SignatureReader.read(app.path) == expected)
        #expect(SignatureReader.read(app.path + "/Contents/MacOS/Quill") == expected)
    }

    @Test func checkingAllFilesFindsAChange() throws {
        defer { try? FileManager.default.removeItem(at: folder) }
        let app = try madeUpApp()
        #expect(SignatureReader.problem(with: app.path) == nil)
        try Data("other text".utf8).write(to: app.appending(path: "Contents/Resources/words.txt"))
        // Only reading all of it shows that.
        #expect(SignatureReader.read(app.path)?.signer == .unknown)
        #expect(SignatureReader.problem(with: app.path)?.isEmpty == false)
        #expect(SignatureReader.problem(with: "/nowhere/at/all") != nil)
        #expect(SignatureReader.problem(with: "/bin/ls") == nil)
    }

    @Test func aReplacedFileIsReadAgain() async throws {
        defer { try? FileManager.default.removeItem(at: folder) }
        let file = folder.appending(path: "tool"), reader = SignatureReader()
        try FileManager.default.copyItem(at: URL(filePath: "/usr/bin/true"), to: file)
        #expect(await reader.signature(of: file.path)?.signer == .apple)
        try codesign("--force", "--sign", "-", file.path)
        #expect(await reader.signature(of: file.path)?.signer == .unknown)
        try FileManager.default.removeItem(at: file)
        #expect(await reader.signature(of: file.path) == nil)
    }

    /// The section is empty until its file was read.
    @Test func theSectionAppearsOnceRead() async {
        let host = NSHostingView(rootView: SignatureSection(path: "/bin/ls").frame(width: 300))
        let window = NSWindow(contentRect: NSRect(x: -20000, y: -20000, width: 300, height: 300), styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.orderFrontRegardless()
        defer { window.contentView = nil; window.close() }
        for _ in 0..<200 where host.fittingSize.height < 60 { try? await Task.sleep(for: .milliseconds(10)) }
        #expect(host.fittingSize.height >= 60)
    }
}
