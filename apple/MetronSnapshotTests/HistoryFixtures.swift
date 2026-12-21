import Foundation

/// A made-up history on disk for the Timeline's pictures: a week of
/// minutes and one hour of samples, both ending at `Fixture.now`, in the
/// background recorder's own format. The Rust side reads it like a real one.
///
/// The Mac sleeps from 02:00 to 06:00, builds at 09:35 every day, and was
/// not recorded from 09:12 to 09:18 today. syncd spikes at 09:28:30 and an
/// alert fires at 09:38.
enum HistoryFixture {
    static let gap = Fixture.now.addingTimeInterval(-45 * 60)
    static let spike = Fixture.now.addingTimeInterval(-31 * 60 - 30)

    /// Written once per run, into a folder of its own.
    static let folder: URL = {
        let folder = FileManager.default.temporaryDirectory
            .appending(path: "metron-history-\(ProcessInfo.processInfo.processIdentifier)", directoryHint: .isDirectory)
        try? FileManager.default.removeItem(at: folder)
        try! FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let end = Int(Fixture.now.timeIntervalSince1970)

        var days: [String: [String]] = [:]
        for t in stride(from: end - 7 * 86_400, to: end, by: 60) where isRecorded(t) {
            days[day(t), default: []].append(minute(t))
        }
        for (day, lines) in days { write(lines, folder.appending(path: "minutes-\(day).ndjson")) }

        let samples = stride(from: end - 3600 + 2, to: end, by: 2).filter(isRecorded).map(sample)
        write(samples, folder.appending(path: "samples-\(day(end))T09.ndjson"))
        return folder
    }()

    /// Ten minutes from the Record button, with its process file.
    static let recording: URL = {
        let url = folder.appending(path: "metron-2026-01-15-093000.csv")
        let start = Int(Fixture.now.timeIntervalSince1970) - 30 * 60
        var system = ["t_ms,elapsed_s,interval_ms,cpu_pct,cpu_user_pct,cpu_sys_pct,super_load_pct,super_mhz,performance_load_pct,performance_mhz,cpu_w,gpu_w,ane_w,ram_w,chip_w,system_w,mem_pressure_pct"]
        var procs = ["t_ms,elapsed_s,pid,ppid,name,user,cpu_pct"]
        for t in start...start + 600 {
            let l = load(t)
            system.append("\(t)000,\(t - start),1000,\(l.cpu),\(l.cpu),0,\(l.top),3900,\(l.rest),2100,\(l.watts),0.4,0,0.3,\(l.watts + 0.7),\(l.watts + 6),\(l.pressure)")
            for p in processes(t) { procs.append("\(t)000,\(t - start),\(p.pid),1,\(p.name),alex,\(p.cpu)") }
        }
        try! (system.joined(separator: "\n") + "\n").write(to: url, atomically: true, encoding: .utf8)
        let sibling = folder.appending(path: "metron-2026-01-15-093000-procs.csv")
        try! (procs.joined(separator: "\n") + "\n").write(to: sibling, atomically: true, encoding: .utf8)
        return url
    }()

    // MARK: Records

    private struct Load {
        var cpu, top, rest, watts: Double
        var pressure: Int
    }

    private struct Process {
        var pid: Int
        var name: String
        var cpu: Double
        var share: Double
        var megabytes: Int
        var qos: String
    }

    private static func isRecorded(_ t: Int) -> Bool {
        let hour = t % 86_400 / 3600
        let away = Int(Fixture.now.timeIntervalSince1970) - t
        return !(2..<6).contains(hour) && !(42 * 60..<48 * 60).contains(away)
    }

    private static func isBuilding(_ t: Int) -> Bool { (575..<583).contains(t % 86_400 / 60) }

    private static func isSpiking(_ t: Int) -> Bool {
        (0..<6).contains(t - Int(spike.timeIntervalSince1970))
    }

    private static func processes(_ t: Int) -> [Process] {
        let wave = 1 + 0.35 * sin(Double(t) / 97) + 0.2 * sin(Double(t) / 13)
        let day = (7..<20).contains(t % 86_400 / 3600) ? 1 : 0.3
        var all = [
            Process(pid: 2140, name: "Quill Helper (Renderer)", cpu: 34 * wave * day, share: 0.9, megabytes: 612, qos: "user_interactive"),
            Process(pid: 2101, name: "Quill", cpu: 12 * wave * day, share: 0.8, megabytes: 215, qos: "user_initiated"),
            Process(pid: 1830, name: "Tuner", cpu: 6.5 * day, share: 0.6, megabytes: 148, qos: "default"),
            Process(pid: 940, name: "syncd", cpu: isSpiking(t) ? 164 : 1.2, share: isSpiking(t) ? 0.7 : 0, megabytes: 22, qos: "background"),
        ]
        if isBuilding(t) {
            for i in 0..<6 {
                all.append(Process(pid: 3311 + i, name: "compiler", cpu: 88 + 9 * sin(Double(t + i) / 5), share: 0.55, megabytes: 340 + 21 * i, qos: "utility"))
            }
        }
        return all.map { p in
            var p = p
            p.cpu = round(p.cpu)
            return p
        }.sorted { $0.cpu > $1.cpu }
    }

    private static func load(_ t: Int) -> Load {
        let all = processes(t)
        let top = all.reduce(0) { $0 + $1.cpu * $1.share } / 5
        let rest = all.reduce(0) { $0 + $1.cpu * (1 - $1.share) } / 10
        let cpu = (top * 5 + rest * 10) / 15
        return Load(
            cpu: round(cpu), top: round(top), rest: round(rest), watts: round(1.1 + cpu * 0.6),
            pressure: isBuilding(t) ? 58 : 34
        )
    }

    private static func sample(_ t: Int) -> String {
        let l = load(t)
        let procs = processes(t).filter { $0.cpu >= 0.5 }.map {
            #"{"pid":\#($0.pid),"start":1768400000000,"name":"\#($0.name)","cpu":\#($0.cpu),"top":\#(round($0.cpu * $0.share)),"mem":\#($0.megabytes),"qos":"\#($0.qos)"}"#
        }
        let watts = #"{"cpu":\#(l.watts),"gpu":0.4,"ane":0,"ram":0.3,"chip":\#(round(l.watts + 0.7)),"sys":\#(round(l.watts + 6))}"#
        return #"{"t":\#(t)000,"dt":2000,"cpu":\#(l.cpu),"user":\#(l.cpu),"tiers":[{"load":\#(l.top),"mhz":3900,"cap":\#(round(l.top * 0.85))},{"load":\#(l.rest),"mhz":2100,"cap":\#(round(l.rest * 0.48))}],"clusters":[],"w":\#(watts),"gpu":7,"cpu_c":\#(round(44 + l.cpu * 0.4)),"rpm":[1200],"mem":{"used":19660,"swap":0,"press":\#(l.pressure)},"thermal":"nominal","procs":[\#(procs.joined(separator: ","))]\#(events(t - 1...t))}"#
    }

    /// The minute that starts at `t`. A name's processes count together.
    private static func minute(_ t: Int) -> String {
        let times = Array(stride(from: t, to: t + 60, by: 2))
        func mean(_ value: (Load) -> Double) -> String {
            let all = times.map { value(load($0)) }
            return #"{"avg":\#(round(all.reduce(0, +) / Double(all.count))),"max":\#(all.max()!)}"#
        }
        var totals: [String: (seconds: Double, peak: Double)] = [:]
        for time in times {
            for (name, all) in Dictionary(grouping: processes(time), by: \.name) {
                let cpu = round(all.reduce(0) { $0 + $1.cpu })
                totals[name, default: (0, 0)].seconds += cpu / 50
                totals[name]!.peak = max(totals[name]!.peak, cpu)
            }
        }
        let procs = totals.sorted { $0.key < $1.key }.map { name, total in
            let spiked = name == "syncd" && times.contains(where: isSpiking) ? #","spikes":1,"last_spike":\#(Int(spike.timeIntervalSince1970))000"# : ""
            return #"{"name":"\#(name)","s":\#(round(total.seconds)),"peak":\#(total.peak)\#(spiked)}"#
        }
        return #"{"t":\#(t)000,"dt":60000,"cpu":\#(mean(\.cpu)),"tiers":[{"load":\#(mean(\.top))},{"load":\#(mean(\.rest))}],"cpu_w":\#(mean(\.watts)),"chip_w":\#(mean { $0.watts + 0.7 }),"press":\#(mean { Double($0.pressure) }),"thermal":"nominal","procs":[\#(procs.joined(separator: ","))]\#(events(t...t + 59))}"#
    }

    private static func events(_ seconds: ClosedRange<Int>) -> String {
        let end = Int(Fixture.now.timeIntervalSince1970)
        let all = [
            (Int(spike.timeIntervalSince1970), #""kind":"spike","pid":940,"name":"syncd","detail":"164% CPU, was 1%""#),
            (end - 22 * 60, #""kind":"alert","name":"compiler","detail":"≥ 400% CPU for 30 s""#),
        ]
        let found = all.filter { seconds.contains($0.0) }.map { #"{"t":\#($0.0)000,\#($0.1)}"# }
        return found.isEmpty ? "" : #","events":[\#(found.joined(separator: ","))]"#
    }

    private static func round(_ v: Double) -> Double { (v * 10).rounded() / 10 }

    private static func day(_ t: Int) -> String {
        Date(timeIntervalSince1970: Double(t)).formatted(.iso8601.year().month().day())
    }

    private static func write(_ lines: [String], _ url: URL) {
        let header = #"{"schema":1,"metron":"0.2.0","chip":"Apple M5 Pro","tiers":["Super","Performance"]}"#
        try! ([header] + lines).map { $0 + "\n" }.joined().write(to: url, atomically: true, encoding: .utf8)
    }
}
