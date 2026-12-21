import MetronKit
import Testing

/// What "What Metron Can Read Here" says, and what it leaves out.
struct SourceReportTests {
    private func line(_ name: String, _ snapshot: Snapshot, _ topology: Topology = Fixture.topology)
        -> SourceReport.Line? {
        SourceReport(snapshot, topology: topology).lines.first { $0.name == name }
    }

    @Test func everythingWorks() {
        let report = SourceReport(Fixture.snapshot(), topology: Fixture.topology)
        #expect(report.lines.filter { $0.state != .works }.map(\.name) == ["Battery"])
        #expect(line("Battery", Fixture.snapshot())?.state == .absent)
        #expect(line("Core tiers", Fixture.snapshot())?.detail == "Super: 5 cores, Performance: 10 cores in 2 clusters.")
    }

    /// One reason for all that IOReport answers; the rest is untouched.
    @Test func withoutIOReport() {
        let report = SourceReport(Fixture.snapshot(power: .unavailable), topology: Fixture.topology)
        let failing = report.lines.filter { $0.state == .fails }
        #expect(failing.map(\.name) == ["Core frequency", "Power", "Temperatures", "Fans", "Memory", "GPU load"])
        #expect(failing.allSatisfy { $0.detail == "IOReport refused the subscription" })
    }

    @Test func partly() {
        var snapshot = Fixture.snapshot()
        snapshot.power?.cpuW = nil
        #expect(line("Power", snapshot)?.state == .partly)
        snapshot.fans = []
        #expect(line("Fans", snapshot)?.state == .absent)
        snapshot.disk?.drives.append(DriveInfo(name: "Backup", internal: false, health: nil))
        #expect(line("Drives", snapshot)?.detail == "Traffic, and health of 1 of 2 drives.")
        var topology = Fixture.topology
        (topology.source, topology.note) = (.assumed, "no cluster-type in the device tree")
        #expect(line("Core tiers", snapshot, topology)?.state == .partly)
        #expect(line("Core tiers", snapshot, topology)?.detail.contains("device tree") == true)
    }

    @Test func perProcessFiguresCanBeMissing() {
        var snapshot = Fixture.snapshot()
        (snapshot.processGpu, snapshot.processNetwork) = (
            nil, UsageReading(status: .unavailable(reason: "no such library"), intervalMs: nil)
        )
        #expect(line("GPU per process", snapshot)?.state == .waiting)
        #expect(line("Network per process", snapshot)?.detail == "no such library")
    }

    /// It is made to be pasted in public.
    @Test func theTextHasNoNames() {
        var snapshot = Fixture.snapshot(battery: Fixture.battery)
        snapshot.disk?.drives.append(DriveInfo(name: "Holiday photos", internal: false, health: nil))
        let text = SourceReport(snapshot, topology: Fixture.topology)
            .text(version: "0.2.0", model: "Mac0,0", macOS: "27.0.0", chip: "Apple M5 Pro")
        #expect(text.hasPrefix("Metron 0.2.0 on Mac0,0, Apple M5 Pro, macOS 27.0.0\n\nProcesses: Works."))
        #expect(text.contains("\nBattery: Works. Not tested"))
        let names = Set(snapshot.processes.map(\.name) + snapshot.processes.compactMap(\.user))
            .union(snapshot.apps.map(\.name)).union(snapshot.disk!.drives.map(\.name))
        for name in names where name != "root" { #expect(!text.contains(name), "\(name)") }
    }
}
