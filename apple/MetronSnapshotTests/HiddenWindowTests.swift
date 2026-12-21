import AppKit
import MetronKit
import Observation
import SwiftUI
import Testing

/// What happens while nobody can see a window: the figures go on, the
/// drawing stops.
@Suite(.serialized) @MainActor struct HiddenWindowTests {
    /// So many seconds after the last one of `Fixture.model`.
    private func tick(_ second: Int, _ events: [MetronEvent] = []) -> SamplerActor.Tick {
        var snapshot = Fixture.snapshot()
        snapshot.takenAtMs += UInt64(second) * 1000
        return SamplerActor.Tick(
            snapshot: snapshot, events: events, duration: .zero, recording: nil, qosTimes: []
        )
    }

    private let start = MetronEvent(time: Fixture.now, kind: .started, pid: 1, name: "someone", detail: "")

    /// Whether a view that reads `read` would be drawn again after `change`.
    private func redraws(_ read: () -> Void, _ change: () -> Void) -> Bool {
        final class Flag: @unchecked Sendable { var isSet = false }
        let flag = Flag()
        withObservationTracking(read) { flag.isSet = true }
        change()
        return flag.isSet
    }

    @Test func aHiddenWindowIsNotDrawnButGoesOn() throws {
        let model = Fixture.model()
        let key = ProcessKey(try #require(model.arrangement.rows[940]))
        let (version, points) = (model.arrangementVersion, model.systemHistory.points.count)
        let everything = {
            _ = (model.snapshot, model.systemHistory, model.arrangement, model.eventCount, model.recording)
            _ = (model.inspected, model.thermalState, model.error, model.insights)
        }
        #expect(!redraws(everything) { model.apply(tick(3, [start]), inspecting: nil, thermal: .nominal, for: .hiddenWindow) })
        #expect(model.arrangementVersion == version)
        // The lines have no gap, and nothing that happened is lost.
        #expect(model.systemHistory.points.last?.time == model.snapshot?.date)
        #expect(model.systemHistory.points.count >= points - 3)
        #expect(model.processHistory.points(for: key).last?.time == model.snapshot?.date)
        #expect(model.eventLog.entries.last?.event.name == "someone")

        // Shown again: all of it with the next tick.
        let events = model.eventCount
        #expect(redraws(everything) { model.apply(tick(4), inspecting: nil, thermal: .nominal) })
        #expect(model.eventCount == events + 1)
        #expect(model.arrangementVersion > version)
    }

    /// With only the menu-bar item, its number is all that changes.
    @Test func theMenuBarItemNeedsOnlyItsNumber() {
        let model = Fixture.model()
        let label = { _ = (model.menuBarCpu, model.attention) }
        let same = tick(3)
        model.apply(same, inspecting: nil, thermal: .nominal, for: .none)
        #expect(!redraws(label) { model.apply(same, inspecting: nil, thermal: .nominal, for: .none) })
        var busier = same.snapshot
        busier.cpuTotalPct = 99
        #expect(redraws(label) {
            model.apply(
                SamplerActor.Tick(snapshot: busier, duration: .zero, recording: nil, qosTimes: []),
                inspecting: nil, thermal: .nominal, for: .none
            )
        })
        #expect(model.menuBarCpu == 99)
    }

    /// A real window, covered by another one and shown again. macOS tells
    /// only while the display is on.
    @Test func coveringAWindowIsNoticed() {
        final class Answers { var all: [Bool] = [] }
        let answers = Answers()
        let frame = NSRect(x: 60, y: 60, width: 200, height: 120)
        func window(_ content: some View, _ frame: NSRect) -> NSWindow {
            let window = NSWindow(contentRect: frame, styleMask: .borderless, backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = NSHostingView(rootView: content)
            window.level = .floating
            return window
        }
        func settled(_ expected: [Bool]) -> Bool {
            for _ in 0..<60 where answers.all != expected {
                // Nobody else handles events in a test, and this comes as one.
                while let event = NSApp.nextEvent(
                    matching: .any, until: Date(timeIntervalSinceNow: 0.05), inMode: .default, dequeue: true
                ) { NSApp.sendEvent(event) }
            }
            return answers.all == expected
        }
        let watched = window(Color.gray.background(WindowWatcher(question: .isSeen) { answers.all.append($1) }), frame)
        let cover = window(Color.black, frame.insetBy(dx: -20, dy: -20))
        cover.isOpaque = true
        defer { cover.close(); watched.close() }

        #expect(answers.all.isEmpty)
        watched.orderFrontRegardless()
        guard settled([true]) else {
            withKnownIssue("The display is off, or something covers its corner") { Issue.record("not on screen") }
            return
        }
        cover.orderFrontRegardless()
        #expect(settled([true, false]))
        cover.orderOut(nil)
        #expect(settled([true, false, true]))
        watched.orderOut(nil)
        #expect(settled([true, false, true, false]))
    }
}
