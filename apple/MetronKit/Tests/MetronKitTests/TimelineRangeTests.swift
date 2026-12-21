import Foundation
import Testing
@testable import MetronKit

@Suite struct TimelineRangeTests {
    /// 15 Jan 2026 10:00:20 UTC.
    private let now = Date(timeIntervalSince1970: 1_768_471_220)

    @Test func spansEndNowAndFollow() {
        for span in TimelineRange.Span.allCases {
            let range = TimelineRange(span, endingAt: now)
            #expect(range.to == now)
            #expect(range.length == span.seconds)
            #expect(range.span == span)
            #expect(range.follows)
        }
        #expect(TimelineRange(from: now, to: now.addingTimeInterval(90)).span == nil)
    }

    @Test func movingStopsAtNow() {
        let hour = TimelineRange(.hour, endingAt: now)
        let earlier = hour.moved(-1, limit: now)
        #expect(earlier.to == hour.from)
        #expect(earlier.length == 3600)
        #expect(!earlier.follows)
        // Time passes: one step forward isn't quite "now" any more.
        let later = now.addingTimeInterval(600)
        let back = earlier.moved(1, limit: later)
        #expect(back.to == now)
        #expect(!back.follows)
        let end = back.moved(1, limit: later)
        #expect(end.to == later)
        #expect(end.follows)
        #expect(end.endingNow(later.addingTimeInterval(5)).to == later.addingTimeInterval(5))
    }

    @Test func aRecordingHasAnEndInsteadOfNow() {
        let range = TimelineRange(from: now, to: now.addingTimeInterval(120))
        let moved = range.moved(3, limit: now.addingTimeInterval(300), following: false)
        #expect(moved.to == now.addingTimeInterval(300))
        #expect(!moved.follows)
    }

    @Test func tooShortARangeIsWidened() {
        #expect(TimelineRange(from: now, to: now.addingTimeInterval(2)).length == 60)
    }

    @Test func selectionsAreWholeMinutes() {
        let range = TimelineRange(.hour, endingAt: now)
        let minute = Date(timeIntervalSince1970: 1_768_470_600) // 9:50:00
        // 9:50:10 to 9:52:01, dragged backwards.
        let drag = range.selection(minute.addingTimeInterval(121), minute.addingTimeInterval(10))
        #expect(drag == minute...minute.addingTimeInterval(180))
        // A tiny drag is still one minute.
        #expect(range.selection(minute, minute) == minute...minute.addingTimeInterval(60))
        // Past the end: the minute under way counts.
        let end = range.selection(minute, now.addingTimeInterval(500))
        #expect(end.upperBound == Date(timeIntervalSince1970: 1_768_471_260))
    }

    @Test func labelsNameTheDay() {
        var utc = Calendar(identifier: .gregorian)
        utc.timeZone = .gmt
        func label(_ hoursAgo: Double, _ length: Double) -> String {
            let from = now.addingTimeInterval(-hoursAgo * 3600)
            return TimelineRange.label(from, from.addingTimeInterval(length * 3600), now: now, calendar: utc)
        }
        #expect(label(1, 1).hasPrefix("Today "))
        #expect(!label(1, 1).dropFirst(6).contains("Today"))
        #expect(label(11, 2).hasPrefix("Yesterday "))
        #expect(label(11, 2).contains("– Today "))
        #expect(!label(100, 1).contains("day "))
    }
}
