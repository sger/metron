import AppKit
import Foundation
import MetronKit
import Observation
import os

/// UI state. The view layer only reads it; `run()` pulls snapshots from the
/// sampler actor (pull, not push: nothing calls back across the FFI), once a
/// second for a window and every three while nobody can see one.
@MainActor @Observable
final class MetronModel {
    /// The newest one. Views are told about it only while somebody can see
    /// them: redrawing what is hidden costs as much as on screen.
    var snapshot: Snapshot? {
        _ = drawnTicks
        return latest
    }
    @ObservationIgnored private var latest: Snapshot?
    /// Goes up when the views should draw the newest figures.
    private var drawnTicks = 0
    private(set) var topology: Topology?
    private(set) var error: String?

    /// Tint new processes and keep exited ones in the grid for a moment
    /// (View menu, saved across launches).
    var highlightChanges: Bool {
        didSet {
            guard highlightChanges != oldValue else { return }
            UserDefaults.standard.set(highlightChanges, forKey: "highlightChanges")
            rearrange()
        }
    }
    /// Shade the grid's cells by how much a process uses (View menu, saved
    /// across launches).
    var shadesCells: Bool {
        didSet {
            guard shadesCells != oldValue else { return }
            UserDefaults.standard.set(shadesCells, forKey: "shadesCells")
            rearrange()
        }
    }
    @ObservationIgnored private var linger = RowLinger()
    /// Pids the grid tints as new.
    var freshPids: Set<Int32> { highlightChanges ? linger.fresh : [] }

    /// The process grid's rows for the current snapshot and query.
    private(set) var arrangement = ProcessArrangement()
    /// The figures above the grid's columns.
    var columnTotals: [ProcessColumn: ColumnTotal] {
        guard let snapshot else { return [:] }
        return MetronKit.columnTotals(snapshot, listed: arrangement.matchedCount, matched: arrangement.matched)
    }
    /// Bumped on every re-arrange, so the grid skips redundant updates.
    private(set) var arrangementVersion = 0
    /// When the rows were last put in order.
    @ObservationIgnored private var orderedAt = Date.distantPast
    /// The figures change every second, the order only every other: moving
    /// rows makes AppKit lay out the whole list again, and rows that keep
    /// their place are easier to read. Anything the user changes shows at once.
    private static let orderEvery: TimeInterval = 1.5

    /// Scope, layout, filter, sort and pinned names of the process grid.
    /// Everything but the filter persists across launches.
    var query: ProcessQuery {
        didSet {
            guard query != oldValue else { return }
            QueryDefaults.save(query)
            // A held order survives a search, but not another sort or layout.
            var searched = oldValue
            (searched.filter, searched.scope) = (query.filter, query.scope)
            rearrange(reorders: query != searched)
        }
    }

    /// Rows keep their places while their figures go on (Space in the list).
    var holdsOrder = false {
        didSet { if holdsOrder != oldValue { rearrange() } }
    }

    /// Rows of the tree the user closed; they show totals.
    @ObservationIgnored var collapsed: Set<Int32> = [] {
        didSet { if collapsed != oldValue, query.layout == .tree { rearrange() } }
    }

    /// The columns on screen are part of what decides `extras`.
    @ObservationIgnored var shownColumns: Set<ProcessColumn> = []
    /// What the main window shows that costs extra to read.
    var extras: Extras {
        let filter = ProcessFilter(query.filter)
        let used = shownColumns.union([query.sort])
        // The inspector shows both.
        let inspecting = selectedPid != nil
        let tile = openTile?.needs ?? .none
        return Extras(
            processGpu: inspecting || used.contains(.gpu) || filter.needsGpu || tile.processGpu,
            processNetwork: inspecting || used.contains(.network) || filter.needsNetwork || tile.processNetwork
        )
    }

    /// The same for every window: the one on sources tries both.
    private var wantedExtras: Extras {
        if visibleWindows.contains(.sources) { return Extras(processGpu: true, processNetwork: true) }
        return visibleWindows.contains(.main) ? extras : .none
    }

    /// The tile whose details are open.
    var openTile: Tile?
    /// Tiles the user hid (View › Tiles), saved across launches.
    var hiddenTiles: Set<TileKind> {
        didSet {
            guard hiddenTiles != oldValue else { return }
            UserDefaults.standard.set(hiddenTiles.map(\.rawValue).sorted(), forKey: "hiddenTiles")
        }
    }
    /// Set once: a menu that read `snapshot` would be rebuilt every tick.
    private(set) var hasBattery = false

    /// The selected process, shown in the inspector.
    var selectedPid: Int32? {
        didSet {
            guard selectedPid != oldValue else { return }
            inspectedQos = []
            selectedTarget = nil
            updateInspected()
        }
    }

    /// The inspected process's latest row. It outlives the process, so the
    /// inspector can show its last values after it exits.
    private(set) var inspected: ProcessRow?
    /// True once the inspected process has exited.
    private(set) var inspectedExited = false

    /// What the menus can do with it. Set only when it changes, so the menu
    /// bar isn't rebuilt every tick.
    private(set) var offer: ProcessActions.Offer?
    @ObservationIgnored private var selectedTarget: Result<ProcessActions.Target, ProcessActions.Refusal>?
    /// What the user paused here and nobody has resumed. Metron resumes it
    /// before it quits: nobody else would know why it stands still.
    private(set) var paused: [ProcessActions.Target] = []
    @ObservationIgnored private var resumesBeforeQuitting = false

    /// The inspected process's CPU time per QoS class, most urgent first.
    /// Empty until the tick after it is selected, and when macOS hides it.
    private(set) var inspectedQos: [QosTime] = []

    /// Five minutes of system figures for the graphs.
    var systemHistory: SystemHistory {
        _ = drawnTicks
        return history
    }
    @ObservationIgnored private var history = SystemHistory()
    /// The last 60 s of every process's CPU %. Not observed: it changes
    /// with `snapshot`, which views already observe.
    @ObservationIgnored private(set) var processHistory = ProcessHistory()

    /// Not observed (2,000 entries); `eventCount` changes when it does and
    /// somebody can see it.
    @ObservationIgnored private(set) var eventLog = EventLog()
    private(set) var eventCount = 0
    @ObservationIgnored private var loggedEvents = 0

    private(set) var thermalState: ProcessInfo.ThermalState
    /// The open recording, updated every tick.
    private(set) var recording: RecordingStatus? {
        didSet { if isRecording != (recording != nil) { isRecording = recording != nil } }
    }
    /// Changes only when a recording starts or stops, unlike `recording`.
    private(set) var isRecording = false
    /// Why the last Record click failed, until the next one.
    private(set) var recordingError: String?
    /// Recordings of the last five minutes, shaded on the graph. Changes
    /// only when one starts or stops.
    private(set) var recordingSpans: [RecordingSpan] = []

    /// Per-name session totals, counted in Rust. Only fetched while the
    /// Insights window is open; nil until they arrive.
    private(set) var insights: Insights?
    @ObservationIgnored private var insightsOpen = false
    /// Reset was clicked and no tick has carried it to Rust yet.
    @ObservationIgnored private var insightsResetPending = false

    /// CPU alerts, edited in Settings and saved across launches.
    var alertRules: [AlertRule] {
        didSet {
            guard alertRules != oldValue else { return }
            AlertDefaults.save(alertRules)
            if sampler != nil { AlertDefaults.share(alertRules) }
            if alertRules.contains(where: { $0.enabled && $0.notify }) { Notifier.shared.requestPermission() }
        }
    }

    // MARK: Menu bar

    /// The menu-bar item is on.
    @ObservationIgnored var menuBar = false {
        didSet { if menuBar != oldValue { updateSampling() } }
    }
    /// Its panel is open.
    @ObservationIgnored var panel = false {
        didSet {
            guard panel != oldValue else { return }
            if panel { schedule.hurry() }
            updateSampling()
        }
    }
    /// The last spikes and alerts, for its panel.
    private(set) var activity = MenuBarActivity()
    /// What its icon's colour says.
    private(set) var attention: MenuBarActivity.Attention?
    /// Total CPU as it shows it. Set only when the number changes, so most
    /// ticks leave the menu bar alone.
    private(set) var menuBarCpu: Int?

    // MARK: Who is looking

    /// Windows that show live figures.
    enum LiveWindow { case main, insights, sources }
    @ObservationIgnored private var openWindows: Set<LiveWindow> = []
    /// Those of which at least a part is on screen.
    @ObservationIgnored private var seenWindows: Set<LiveWindow> = []
    private var visibleWindows: Set<LiveWindow> { openWindows.intersection(seenWindows) }
    @ObservationIgnored private var sampling: Task<Void, Never>?
    @ObservationIgnored private var schedule = TickSchedule(start: .now)
    /// Waits for the next sample; cancelled when that is due sooner or later.
    @ObservationIgnored private var nap: Task<Void, Never>?

    /// Whom a tick is for.
    enum Audience {
        /// A window that can be seen: everything.
        case window
        /// Only windows nobody can see: histories, events and alerts go on,
        /// but nothing is arranged or drawn.
        case hiddenWindow
        /// The menu-bar item or a recording: no histories of processes.
        case none
    }

    private var audience: Audience {
        !visibleWindows.isEmpty ? .window : !openWindows.isEmpty ? .hiddenWindow : .none
    }

    @ObservationIgnored private var sampler: SamplerActor?
    @ObservationIgnored private var recordingFiles: [URL] = []

    private var pace: SamplingPace? {
        SamplingPace(
            visible: !visibleWindows.isEmpty, hidden: !openWindows.isEmpty, panel: panel, menuBar: menuBar,
            recording: isRecording
        )
    }

    private static let eventLogger = Logger(subsystem: Perf.subsystem, category: "events")

    init(thermal: ProcessInfo.ThermalState = ProcessInfo.processInfo.thermalState) {
        thermalState = thermal
        query = QueryDefaults.load()
        hiddenTiles = Set((UserDefaults.standard.stringArray(forKey: "hiddenTiles") ?? []).compactMap(TileKind.init))
        highlightChanges = UserDefaults.standard.object(forKey: "highlightChanges") as? Bool ?? true
        shadesCells = UserDefaults.standard.object(forKey: "shadesCells") as? Bool ?? true
        alertRules = AlertDefaults.load()
        if alertRules.contains(where: { $0.enabled && $0.notify }) { Notifier.shared.requestPermission() }
    }

    /// Start the Insights totals again from the next tick.
    func resetInsights() {
        insights = .empty
        insightsResetPending = true
    }

    /// The Insights window opened: show the totals so far at once, and keep
    /// them current from the next tick on.
    func openInsights() async {
        insightsOpen = true
        guard let sampler else { return }
        show(await sampler.insights())
    }

    func closeInsights() {
        insightsOpen = false
        insights = nil
    }

    /// Totals read before a pending reset are out of date.
    private func show(_ insights: Insights) {
        if !insightsResetPending { self.insights = insights }
    }

    func opened(_ window: LiveWindow) {
        if openWindows.isEmpty {
            // Without a window the grid and the per-process histories stood
            // still. Start them again instead of showing the time between
            // as a burst of new and exited processes.
            linger = RowLinger()
            processHistory = ProcessHistory()
            rearrange()
        }
        openWindows.insert(window)
        updateSampling()
    }

    /// The window is on screen again, or nobody can see it any more.
    func seen(_ window: LiveWindow, _ isSeen: Bool) {
        if isSeen {
            if visibleWindows.isEmpty {
                // Started and ended while nobody looked, not just now.
                linger = RowLinger()
            }
            seenWindows.insert(window)
            schedule.hurry()
        } else {
            seenWindows.remove(window)
        }
        updateSampling()
    }

    func closed(_ window: LiveWindow) {
        openWindows.remove(window)
        updateSampling()
    }

    /// Starts sampling when someone is looking and stops it when nobody is.
    private func updateSampling() {
        if pace == nil {
            sampling?.cancel()
            sampling = nil
            sampler = nil
        } else if sampling == nil {
            sampling = Task {
                await run()
                // It couldn't start, or nobody is looking any more. The next
                // window starts it again.
                if !Task.isCancelled { (sampling, self.sampler) = (nil, nil) }
            }
        } else {
            nap?.cancel() // the next sample may be due at another time now
        }
    }

    private func run() async {
        let sampler: SamplerActor
        do {
            // Creating the sampler reads the topology and starts IOReport
            // (~120 ms), so do it off the main actor.
            sampler = try await Task.detached { try SamplerActor() }.value
        } catch {
            self.error = String(describing: error)
            return
        }
        if Task.isCancelled { return }
        self.sampler = sampler
        AlertDefaults.share(alertRules)
        apply(topology: await sampler.topology())
        let frontmost = Task { await watchFrontmostApp() }
        defer { frontmost.cancel() }

        let clock = ContinuousClock()
        schedule = TickSchedule(start: clock.now)
        while !Task.isCancelled, let pace {
            let due = schedule.due(every: pace.seconds)
            if due > clock.now {
                let nap = Task { _ = try? await Task.sleep(until: due, clock: clock) }
                self.nap = nap
                await withTaskCancellationHandler { await nap.value } onCancel: { nap.cancel() }
                continue // the pace may have changed meanwhile
            }
            schedule.ticked(at: clock.now, every: pace.seconds)
            do {
                let isLive = audience == .window
                let request = SamplerActor.Request(
                    inspecting: isLive ? selectedPid.flatMap { $0 > 0 ? $0 : nil } : nil, alertRules: alertRules,
                    resetInsights: insightsResetPending, insights: insightsOpen && visibleWindows.contains(.insights),
                    extras: wantedExtras,
                    // Half the cost of a sample, and the menu-bar item doesn't show it.
                    power: !openWindows.isEmpty || panel
                )
                insightsResetPending = false
                let tick = try await sampler.tick(request)
                // Stopped meanwhile; a new loop may already be running.
                if Task.isCancelled { return }
                apply(
                    tick, inspecting: request.inspecting, thermal: ProcessInfo.processInfo.thermalState,
                    for: audience
                )
                // Power was off until now, and somebody waits for it.
                if tick.snapshot.powerStatus == .notRead, isLive || panel { schedule.hurry() }
            } catch {
                self.error = String(describing: error)
            }
        }
    }

    // MARK: Per tick

    /// Takes over the topology, once, before the first tick.
    func apply(topology: Topology) {
        self.topology = topology
    }

    /// Everything one tick changes. `run()` calls it with live samples and
    /// the snapshot tests with made-up ones, so it reads no clock and no
    /// system state itself. `inspecting` is the process that
    /// `tick.qosTimes` belongs to.
    func apply(
        _ tick: SamplerActor.Tick, inspecting: Int32?, thermal: ProcessInfo.ThermalState, for audience: Audience = .window
    ) {
        let snapshot = tick.snapshot
        PerfStats.shared.record("tick", tick.duration)
        if latest == nil {
            // Once per launch, in every build: shows a release build
            // is sampling (and whether IOReport works) without Debug logging.
            let power = switch snapshot.powerStatus {
            case .available: "available"
            case .unavailable(let reason): "unavailable (\(reason))"
            case .notRead: "not read"
            }
            Perf.log.notice(
                "first snapshot: \(snapshot.processes.count) processes, \(snapshot.restrictedCount) restricted, power \(power, privacy: .public)"
            )
        }
        // The first one also gives the closed panel its size.
        let isDrawn = audience == .window || panel || latest == nil
        latest = snapshot
        if error != nil { error = nil }
        forgetResumed()
        if hasBattery != (snapshot.battery != nil) { hasBattery = snapshot.battery != nil }
        let cpu = Int(snapshot.cpuTotalPct.rounded())
        if cpu != menuBarCpu { menuBarCpu = cpu }
        defer { if isDrawn { drawnTicks &+= 1 } }
        guard audience == .window else {
            record(tick, thermal: thermal, for: audience)
            return
        }
        linger.ingest(snapshot)
        // An exited process keeps its last split, like its last row.
        if inspecting == selectedPid, !tick.qosTimes.isEmpty { inspectedQos = tick.qosTimes }
        rearrange(keepsOrder: snapshot.date.timeIntervalSince(orderedAt) < Self.orderEvery)
        let (_, historyDuration) = Perf.timed("history") {
            record(tick, thermal: thermal, for: audience)
        }
        if eventCount != loggedEvents { eventCount = loggedEvents }
        PerfStats.shared.record("history", historyDuration)
        PerfStats.shared.tickDone(
            processes: snapshot.processes.count,
            shown: arrangement.matchedCount
        )
    }

    /// Histories, events, thermal state, recording and the inspected row.
    private func record(_ tick: SamplerActor.Tick, thermal: ProcessInfo.ThermalState, for audience: Audience) {
        let (snapshot, recording) = (tick.snapshot, tick.recording)
        history.append(snapshot, pinned: query.pinned)
        if audience != .none { processHistory.append(snapshot) }

        var events = tick.events
        if thermal != thermalState {
            events.append(MetronEvent(
                time: snapshot.date, kind: .thermal, name: "Thermal state \(thermal.name)",
                detail: "was \(thermalState.name)"
            ))
            thermalState = thermal
        }
        if let recording, !recording.active, self.recording?.active == true {
            events.append(MetronEvent(
                time: snapshot.date, kind: .recording, name: "Recording stopped",
                detail: recording.error ?? ""
            ))
            endRecordingSpan()
        }
        // Its rows count up every tick, which only the status bar shows.
        if recording != self.recording, audience == .window || recording?.active != self.recording?.active {
            self.recording = recording
        }
        for alert in tick.alerts {
            events.append(alert.event)
            if alert.notify { Notifier.shared.post(alert.event) }
        }
        if let insights = tick.insights { show(insights) }
        log(events)
        if activity.note(events) || attention != nil { updateAttention(at: snapshot.date) }
        if audience == .window { updateInspected() }
    }

    /// The panel opened or closed: whatever happened has been seen.
    func markActivitySeen() {
        activity.markSeen()
        if attention != nil { attention = nil }
    }

    private func updateAttention(at now: Date) {
        let attention = activity.attention(at: now)
        if attention != self.attention { self.attention = attention }
    }

    /// The background recorder is installed but needs the user's help.
    func reportStoppedRecorder() {
        log([MetronEvent(
            time: .now, kind: .recording, name: "Background recording needs attention",
            detail: "see Settings › Recording"
        )])
    }

    private func log(_ events: [MetronEvent]) {
        guard !events.isEmpty else { return }
        eventLog.append(events)
        loggedEvents += events.count
        // What the user did without a tick; `apply` tells about the others.
        if !visibleWindows.isEmpty { eventCount = loggedEvents }
        #if DEBUG
        for e in events {
            let pid = e.pid.map(String.init) ?? "-"
            Self.eventLogger.debug(
                "\(String(describing: e.kind), privacy: .public) \(pid, privacy: .public) \(e.name, privacy: .public) · \(e.detail, privacy: .public)"
            )
        }
        #endif
    }

    private func updateInspected() {
        defer { updateOffer() }
        guard let pid = selectedPid else {
            inspected = nil
            inspectedExited = false
            return
        }
        let row = arrangement.rows[pid]
        if let row, !arrangement.exited.contains(pid) {
            if let old = inspected, old.pid == pid, old.startTimeMs != row.startTimeMs {
                inspectedExited = true // the pid now belongs to another process
            } else {
                inspected = row
                inspectedExited = false
            }
        } else if inspected?.pid == pid {
            inspectedExited = true
        } else if let row {
            // Selected while its last row is still in the grid.
            inspected = row
            inspectedExited = true
        } else {
            inspected = nil
            inspectedExited = false
        }
    }

    private func rearrange(keepsOrder: Bool = false, reorders: Bool = false) {
        let rows = snapshot?.processes ?? []
        let (result, duration) = Perf.timed("arrange") {
            let new = arrange(
                rows, exited: highlightChanges ? linger.exited : [], apps: snapshot?.apps ?? [],
                query: query, collapsed: collapsed
            )
            if keepsOrder { return new.keepingOrder(of: arrangement) }
            return holdsOrder && !reorders ? new.holdingOrder(of: arrangement) : new
        }
        if !keepsOrder { orderedAt = snapshot?.date ?? .distantPast }
        PerfStats.shared.record("arrange", duration)
        arrangement = result
        arrangementVersion &+= 1
    }

    /// Selects an app of the menu-bar panel, or its busiest process where the
    /// list has no apps.
    func select(_ app: BusyApp) {
        selectedPid = query.layout == .apps && app.count > 1 ? app.rowId : app.pid
    }

    // MARK: Pinning

    func togglePin(_ name: String) {
        if query.pinned.contains(name) {
            query.pinned.remove(name)
        } else {
            query.pinned.insert(name)
        }
    }

    // MARK: Quitting

    /// Asks first; see `ProcessActions`.
    func quit(_ pid: Int32, force: Bool) {
        let name = arrangement.rows[pid]?.name ?? inspected?.name ?? "PID \(pid)"
        switch ProcessActions.target(pid, in: arrangement) {
        case .failure(let refusal):
            ProcessActions.explain(refusal, name: name)
        case .success(let target):
            ProcessActions.ask(target, force: force) { [weak self] outcome in
                self?.log([MetronEvent(
                    time: .now, kind: .quit, pid: target.pid, name: target.name,
                    detail: Self.describe(outcome, force: force)
                )])
                if case .failure(let refusal) = outcome { ProcessActions.explain(refusal, name: target.name) }
            }
        }
    }

    // MARK: Pausing, Background Mode

    /// Both are done at once: the same menu item undoes them.
    func setPaused(_ pid: Int32, _ pauses: Bool) {
        change(pid, "paused it", undo: "resumed it", on: pauses, what: pauses ? "paused" : "resumed") {
            target throws(ProcessActions.Refusal) in
            if pauses {
                try ProcessActions.pause(target)
                paused.append(target)
                resumeBeforeQuitting()
            } else {
                try ProcessActions.resume(target)
            }
        }
    }

    func setBackground(_ pid: Int32, _ on: Bool) {
        change(
            pid, "turned Background Mode on", undo: "turned Background Mode off", on: on,
            what: on ? "put in Background Mode" : "taken out of Background Mode"
        ) { target throws(ProcessActions.Refusal) in try ProcessActions.setBackground(on, for: target) }
    }

    /// Everything that was paused here.
    func resumeAll() {
        for target in paused {
            let outcome = Result { () throws(ProcessActions.Refusal) in try ProcessActions.resume(target) }
            // Otherwise it has ended.
            if case .success = outcome { logAction(target, "you resumed it") }
        }
        forgetResumed()
        updateOffer()
    }

    private func change(
        _ pid: Int32, _ done: String, undo: String, on: Bool, what: String,
        _ action: (ProcessActions.Target) throws(ProcessActions.Refusal) -> Void
    ) {
        do throws(ProcessActions.Refusal) {
            let target = try ProcessActions.target(pid, in: arrangement).get()
            try action(target)
            logAction(target, "you \(on ? done : undo)")
        } catch {
            let name = arrangement.rows[pid]?.name ?? inspected?.name ?? "PID \(pid)"
            ProcessActions.explain(error, name: name, what: what)
        }
        forgetResumed()
        updateOffer()
    }

    private func logAction(_ target: ProcessActions.Target, _ detail: String) {
        log([MetronEvent(time: .now, kind: .action, pid: target.pid, name: target.name, detail: detail)])
    }

    /// They may have ended, or something else resumed them.
    private func forgetResumed() {
        guard !paused.isEmpty else { return }
        let still = paused.filter {
            let offer = ProcessActions.offer(.success($0))
            return offer.refusal == nil && offer.state.isPaused
        }
        if still != paused { paused = still }
    }

    private func resumeBeforeQuitting() {
        guard !resumesBeforeQuitting else { return }
        resumesBeforeQuitting = true
        NotificationCenter.default.addObserver(
            forName: NSApplication.willTerminateNotification, object: nil, queue: nil
        ) { [weak self] _ in MainActor.assumeIsolated { self?.resumeAll() } }
    }

    private func updateOffer() {
        var new: ProcessActions.Offer?
        if let pid = selectedPid, !inspectedExited {
            // Finding an app's helpers takes a while; its state doesn't.
            if let selectedTarget { new = ProcessActions.offer(selectedTarget) }
            if new == nil || new?.refusal == .gone {
                let target = ProcessActions.target(pid, in: arrangement)
                (selectedTarget, new) = (target, ProcessActions.offer(target))
            }
        }
        if new != offer { offer = new }
    }

    private static func describe(_ outcome: Result<Void, ProcessActions.Refusal>, force: Bool) -> String {
        switch outcome {
        case .success: force ? "you forced it to quit" : "you asked it to quit"
        case .failure(let refusal): "not quit: \(refusal.reason)"
        }
    }

    // MARK: Frontmost app

    private func watchFrontmostApp() async {
        let center = NSWorkspace.shared.notificationCenter
        for await note in center.notifications(named: NSWorkspace.didActivateApplicationNotification) {
            guard let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication else {
                continue
            }
            log([MetronEvent(
                time: .now, kind: .frontmost, pid: app.processIdentifier,
                name: app.localizedName ?? app.bundleIdentifier ?? "pid \(app.processIdentifier)",
                detail: app.bundleIdentifier ?? ""
            )])
        }
    }

    // MARK: Recording

    func toggleRecording() async {
        if isRecording {
            await stopRecording()
        } else {
            await startRecording()
        }
    }

    /// Records to `~/Documents/Metron/metron-<date-time>.csv` plus
    /// `…-procs.csv`, in the same format as `metron record --procs`.
    private func startRecording() async {
        guard let sampler else { return }
        recordingError = nil
        do {
            let folder = URL.documentsDirectory.appending(path: "Metron", directoryHint: .isDirectory)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let stamp = Self.fileStamp.string(from: .now)
            let system = folder.appending(path: "metron-\(stamp).csv")
            let procs = folder.appending(path: "metron-\(stamp)-procs.csv")
            recording = try await sampler.startRecording(
                system: system.path, procs: procs.path, procsMinCpu: 0.5
            )
            recordingFiles = [system, procs]
            let cutoff = Date.now.addingTimeInterval(-Double(SystemHistory.capacity))
            recordingSpans.removeAll { ($0.end ?? .now) < cutoff }
            recordingSpans.append(RecordingSpan(start: .now))
            log([MetronEvent(
                time: .now, kind: .recording, name: "Recording started", detail: system.lastPathComponent
            )])
        } catch {
            let message = String(describing: error)
            recordingError = message
            log([MetronEvent(time: .now, kind: .recording, name: "Recording failed", detail: message)])
        }
    }

    private func stopRecording() async {
        guard let sampler else { return }
        let summary = await sampler.stopRecording()
        recording = nil
        endRecordingSpan()
        if let summary {
            log([MetronEvent(
                time: .now, kind: .recording, name: "Recording saved", detail: Self.describe(summary)
            )])
        }
        if !recordingFiles.isEmpty {
            NSWorkspace.shared.activateFileViewerSelecting(recordingFiles)
        }
        recordingFiles = []
        updateSampling()
    }

    private func endRecordingSpan() {
        if let last = recordingSpans.indices.last, recordingSpans[last].end == nil {
            recordingSpans[last].end = .now
        }
    }

    /// `2026-12-20-153012`, in local time.
    private static let fileStamp: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "yyyy-MM-dd-HHmmss"
        return f
    }()

    private static func describe(_ s: RecordingStatus) -> String {
        var parts = ["\(s.rows) rows over \(duration(s.seconds))"]
        if let cpu = s.cpuAvgPct { parts.append(String(format: "CPU avg %.1f%%", cpu)) }
        if let w = s.chipAvgW { parts.append(String(format: "chip avg %.1f W", w)) }
        if let j = s.energyJ { parts.append(String(format: "%.0f J", j)) }
        if let e = s.error { parts.append("stopped early: \(e)") }
        return parts.joined(separator: " · ")
    }
}

/// `ProcessQuery` in UserDefaults (the filter is not saved).
/// Alert rules as JSON in UserDefaults.
private enum AlertDefaults {
    static let key = "alertRules"

    static func load() -> [AlertRule] {
        guard let data = UserDefaults.standard.data(forKey: key) else { return [] }
        return (try? JSONDecoder().decode([AlertRule].self, from: data)) ?? []
    }

    static func save(_ rules: [AlertRule]) {
        if let data = try? JSONEncoder().encode(rules) {
            UserDefaults.standard.set(data, forKey: key)
        }
    }

    /// Copies the rules to where the background recorder looks for them. It
    /// reads the file again whenever it changes.
    static func share(_ rules: [AlertRule]) {
        if HistoryFolder.isElsewhere { return } // a trial run, not the user's recorder
        let file = URL.applicationSupportDirectory.appending(path: "Metron/alert-rules.json")
        let files = FileManager.default
        guard !rules.isEmpty || files.fileExists(atPath: file.path) else { return }
        do {
            let data = try JSONEncoder().encode(rules)
            // Unchanged: leave the file, and its date, alone.
            if (try? Data(contentsOf: file)) == data { return }
            try files.createDirectory(
                at: file.deletingLastPathComponent(), withIntermediateDirectories: true,
                attributes: [.posixPermissions: 0o700]
            )
            try data.write(to: file, options: .atomic)
        } catch {
            Perf.log.error("can't share the alert rules: \(error)")
        }
    }
}

private enum QueryDefaults {
    static func load() -> ProcessQuery {
        let d = UserDefaults.standard
        var q = ProcessQuery()
        if let v = d.string(forKey: "processScope").flatMap(ProcessScope.init) { q.scope = v }
        if let v = d.string(forKey: "processLayout").flatMap(ProcessLayout.init) { q.layout = v }
        if let v = d.string(forKey: "processSort").flatMap(ProcessColumn.init) {
            q.sort = v
            q.ascending = d.bool(forKey: "processAscending")
        }
        q.pinned = Set(d.stringArray(forKey: "pinnedNames") ?? [])
        return q
    }

    static func save(_ q: ProcessQuery) {
        let d = UserDefaults.standard
        d.set(q.scope.rawValue, forKey: "processScope")
        d.set(q.layout.rawValue, forKey: "processLayout")
        d.set(q.sort.rawValue, forKey: "processSort")
        d.set(q.ascending, forKey: "processAscending")
        d.set(q.pinned.sorted(), forKey: "pinnedNames")
    }
}
