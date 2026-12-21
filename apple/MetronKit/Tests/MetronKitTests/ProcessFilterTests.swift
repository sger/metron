import Testing
@testable import MetronKit

@Suite struct ProcessFilterTests {
    private let renderer = row(
        2140, "Orbit Helper (Renderer)", user: "alex", cpu: 46, path: "/Applications/Orbit.app/x",
        app: 1, memory: 1_500 << 20, gpu: 3
    )

    private func matches(_ filter: String, _ row: ProcessRow? = nil, app: String? = "Orbit") -> Bool {
        ProcessFilter(filter).matches(row ?? renderer, app: app)
    }

    @Test func wordsMatchAnywhereAndAllOfThem() {
        #expect(matches("orbit") && matches("RENDER") && matches("alex") && matches("applications"))
        #expect(matches("214") && !matches("140"))
        #expect(matches("renderer orbit"))
        #expect(!matches("renderer safari"))
        #expect(matches("\"orbit helper\"") && !matches("\"helper orbit\""))
    }

    @Test func appAndScript() {
        let python = row(7, "python3", script: "train.py")
        #expect(matches("train", python, app: "iTerm"))
        #expect(matches("app:iterm", python, app: "iTerm"))
        #expect(!matches("app:python", python, app: "iTerm"))
        #expect(matches("app:python", python, app: nil)) // on its own
        #expect(!matches("name:orbit", python, app: "Orbit"))
        #expect(matches("app:\"orbit\" user:alex path:/app name:render"))
    }

    @Test func figures() {
        #expect(matches("cpu:>45") && matches("cpu:>=46%") && matches("cpu:46") && !matches("cpu:>46"))
        #expect(matches("mem:>1g") && matches("mem:<1,5g") && !matches("mem:>1.5gb"))
        #expect(matches("mem:>1000")) // megabytes
        #expect(matches("gpu:>0") && !matches("gpu:=2"))
        // Not known is neither above nor below.
        #expect(!matches("disk:>0") && !matches("net:<1k"))
    }

    @Test func leavingOut() {
        #expect(!matches("!renderer") && matches("!safari") && matches("orbit !cpu:>90"))
        #expect(!matches("orbit !app:orbit"))
    }

    /// Half-typed conditions must not empty the list.
    @Test(arguments: ["", "  ", "!", "cpu:", "cpu:>", "mem:>x", "mem:>1q", "app:", "\"\""])
    func unfinished(_ text: String) {
        #expect(ProcessFilter(text).isEmpty)
        #expect(matches(text))
    }

    @Test func aColonOnItsOwnIsText() {
        #expect(matches("std::sync", row(1, "std::sync worker")))
    }

    @Test func whatHasToBeRead() {
        #expect(ProcessFilter("gpu:>0").needsGpu && !ProcessFilter("gpu:>0").needsNetwork)
        #expect(ProcessFilter("!net:>1k").needsNetwork && !ProcessFilter("gpu").needsGpu)
    }
}
