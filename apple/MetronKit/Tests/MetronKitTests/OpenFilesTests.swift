import Testing
@testable import MetronKit

@Suite struct OpenFilesTests {
    private func file(
        _ path: String, _ kind: OpenFileKind = .file, writable: Bool = false, deleted: Bool = false
    ) -> OpenFile {
        OpenFile(path: path, kind: kind, writable: writable, deleted: deleted)
    }

    @Test func searching() {
        let open = OpenFiles(
            files: [file("/Users/dev/Notes/a.txt"), file("/Users/dev/b.txt"), file("/", .workingFolder)],
            sockets: 0, pipes: 0, others: 0
        )
        #expect(open.matching("").count == 3)
        #expect(open.matching("notes DEV").map(\.name) == ["a.txt"])
        #expect(open.matching("nothing").isEmpty)
    }

    @Test func summary() {
        let open = OpenFiles(
            files: [file("/a"), file("/b"), file("/c", .folder), file("/d", .workingFolder), file("/dev/null", .device)],
            sockets: 1, pipes: 0, others: 4
        )
        #expect(open.summary == "2 files · 2 folders · 1 device · 1 socket · 4 others")
        #expect(OpenFiles(files: [], sockets: 0, pipes: 0, others: 0).summary == "Nothing is open")
    }

    @Test func rows() {
        #expect(file("/tmp/x", writable: true).note == "writes" && file("/tmp/x").note == nil)
        #expect(file("/tmp/x", writable: true, deleted: true).note == "deleted")
        #expect(file("/tmp", .workingFolder).note == "working folder")
        #expect(file("/").name == "/" && file("/tmp/x").folder == "/tmp" && file("/tmp/x").name == "x")
    }
}
