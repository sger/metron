import Testing
@testable import MetronKit

/// Replays changes the way NSOutlineView would and checks every step is
/// legal: the parent is in the tree, indexes are in range, and no pid is ever
/// in the tree twice. Inserted items take their children from `final`, as the
/// outline view asks the (already updated) data source for them.
private struct OutlineSimulator {
    var lists: [Int32?: [Int32]] = [:]
    /// Items whose children come from the data source, not from `lists`.
    var lazy = Set<Int32>()
    let final: ProcessArrangement.Shape
    /// Collapsed items: nothing below them may be edited.
    let opaque: Set<Int32>

    init(_ start: ProcessArrangement.Shape, final: ProcessArrangement.Shape, opaque: Set<Int32> = []) {
        self.final = final
        self.opaque = opaque
        lists[nil] = start.roots
        for (parent, list) in start.children { lists[parent] = list }
    }

    /// Children as the outline view sees them. Below an inserted item,
    /// everything comes from the data source (`final`).
    func kids(_ parent: Int32?, fromDataSource: Bool = false) -> [Int32] {
        if fromDataSource { return children(final, parent) }
        return lists[parent] ?? []
    }

    /// Every pid in the tree, depth first, indented by depth.
    func rendered() -> [String] {
        var out: [String] = []
        func walk(_ p: Int32?, _ depth: Int, _ fromDataSource: Bool) {
            for pid in kids(p, fromDataSource: fromDataSource) {
                out.append(String(repeating: " ", count: depth) + String(pid))
                walk(pid, depth + 1, fromDataSource || lazy.contains(pid))
            }
        }
        walk(nil, 0, false)
        return out
    }

    func reachable() -> [Int32] {
        rendered().map { Int32($0.trimmingCharacters(in: .whitespaces))! }
    }

    /// Items whose children may be edited: not inserted, not below an
    /// insert, not inside a collapsed item.
    func live() -> Set<Int32> {
        var out = Set<Int32>()
        func walk(_ p: Int32?) {
            for pid in kids(p) where !lazy.contains(pid) && !opaque.contains(pid) {
                out.insert(pid)
                walk(pid)
            }
        }
        walk(nil)
        return out
    }

    mutating func apply(_ change: OutlineChange) throws {
        let all = Set(reachable())
        let editable = live()
        func checkParent(_ p: Int32?) throws {
            if let p, !all.contains(p) { throw Failure("parent \(p) not in tree for \(change)") }
            if let p, !editable.contains(p) { throw Failure("edit inside an inserted subtree: \(change)") }
        }
        switch change {
        case let .remove(p, i):
            try checkParent(p)
            var l = lists[p] ?? []
            guard l.indices.contains(i) else { throw Failure("remove out of range: \(change)") }
            l.remove(at: i)
            lists[p] = l
        case let .insert(p, i, pid):
            try checkParent(p)
            var l = lists[p] ?? []
            guard i <= l.count else { throw Failure("insert out of range: \(change)") }
            guard !all.contains(pid) else { throw Failure("pid \(pid) inserted twice: \(change)") }
            l.insert(pid, at: i)
            lists[p] = l
            lazy.insert(pid)
        case let .move(p, from, to):
            try checkParent(p)
            var l = lists[p] ?? []
            guard l.indices.contains(from), to <= l.count - 1 else { throw Failure("move out of range: \(change)") }
            l.insert(l.remove(at: from), at: to)
            lists[p] = l
        }
        let now = reachable()
        if Set(now).count != now.count { throw Failure("duplicate pid after \(change)") }
    }

    struct Failure: Error, CustomStringConvertible {
        let description: String
        init(_ d: String) { description = d }
    }
}

private func shape(_ roots: [Int32], _ children: [Int32: [Int32]] = [:]) -> ProcessArrangement.Shape {
    var s = ProcessArrangement.Shape()
    s.roots = roots
    s.children = children.filter { !$0.value.isEmpty }
    return s
}

/// Depth-first rendering of a shape, for comparison.
private func flatten(_ s: ProcessArrangement.Shape) -> [String] {
    var out: [String] = []
    func walk(_ p: Int32?, _ depth: Int) {
        for pid in children(s, p) {
            out.append(String(repeating: " ", count: depth) + String(pid))
            walk(pid, depth + 1)
        }
    }
    walk(nil, 0)
    return out
}

private func check(
    _ old: ProcessArrangement.Shape,
    _ new: ProcessArrangement.Shape,
    opaque: Set<Int32> = []
) throws -> [OutlineChange] {
    let changes = outlineChanges(from: old, to: new, opaque: opaque)
    var sim = OutlineSimulator(old, final: new, opaque: opaque)
    for change in changes { try sim.apply(change) }
    #expect(sim.rendered() == flatten(new))
    return changes
}

@Suite struct OutlineDiffTests {
    @Test func sameShapeNeedsNoChanges() throws {
        let s = shape([1, 2], [1: [10, 11], 11: [20]])
        #expect(try check(s, s).isEmpty)
    }

    @Test func reorderIsMovesOnly() throws {
        let changes = try check(shape([1, 2, 3]), shape([3, 1, 2]))
        #expect(changes == [.move(parent: nil, from: 2, to: 0)])
    }

    /// Rows that keep their order must not be moved: hundreds of needless
    /// moves once made the grid reload itself every second.
    @Test func aRowThatSinksIsOneMove() throws {
        let changes = try check(shape([1, 2, 3, 4, 5]), shape([2, 3, 4, 5, 1]))
        #expect(changes == [.move(parent: nil, from: 0, to: 4)])
    }

    @Test func onlyRowsOutOfOrderMove() throws {
        let old = Array(Int32(1)...700)
        var new = old
        for (from, to) in [(3, 600), (650, 0), (40, 41), (300, 20)] { new.insert(new.remove(at: from), at: to) }
        #expect(try check(shape(old), shape(new)).count == 4)
    }

    @Test func exitAndLaunch() throws {
        let changes = try check(shape([1], [1: [10, 11, 12]]), shape([1], [1: [10, 12, 13]]))
        #expect(changes == [
            .remove(parent: 1, index: 1),
            .insert(parent: 1, index: 2, pid: 13),
        ])
    }

    @Test func exitingParentTakesItsSubtree() throws {
        // 10 exits; its child 20 is re-parented to launchd (1).
        let changes = try check(shape([1], [1: [10], 10: [20, 21]]), shape([1], [1: [20, 21]]))
        #expect(changes.first == .remove(parent: 1, index: 0))
        #expect(!changes.contains(.remove(parent: 10, index: 0)))
    }

    @Test func reparentRemovesBeforeInserting() throws {
        // 30 moves from under 2 to under 1, and 1 is visited first.
        _ = try check(shape([1, 2], [2: [30]]), shape([1, 2], [1: [30]]))
    }

    @Test func treeToFlatAndBack() throws {
        let tree = shape([0], [0: [1], 1: [100, 200], 200: [201]])
        let flat = shape([201, 200, 100, 1, 0])
        _ = try check(tree, flat)
        _ = try check(flat, tree)
    }

    @Test func collapsedItemIsReinsertedWhenItsSubtreeChanges() throws {
        let old = shape([1], [1: [10, 20], 10: [11]])
        // Unchanged below the collapsed 10: no edits at all.
        #expect(try check(old, old, opaque: [10]).isEmpty)
        // 11 exits under the collapsed 10: 10 is replaced, not edited inside.
        let changes = try check(old, shape([1], [1: [10, 20]]), opaque: [10])
        #expect(changes == [
            .remove(parent: 1, index: 0),
            .insert(parent: 1, index: 0, pid: 10),
        ])
    }

    @Test func aNewSiblingTakesOverTheRowOfOneThatIsGone() throws {
        // 12 and 13 end, 14 starts, all under 10.
        let old = shape([1], [1: [10, 11], 10: [12, 13]])
        let new = shape([1], [1: [10, 11], 10: [14]])
        #expect(handovers(from: old, to: new) == [12: 14])
        #expect(try check(old.handingOver([12: 14]), new) == [.remove(parent: 10, index: 1)])
        #expect(handovers(from: old, to: new, except: [12]) == [13: 14]) // 12 is selected
    }

    @Test func rowsWithChildrenOrOtherParentsArentHandedOver() {
        #expect(handovers(from: shape([1], [1: [10], 10: [11]]), to: shape([1], [1: [12]])).isEmpty)
        #expect(handovers(from: shape([1], [1: [10]]), to: shape([1], [1: [12], 12: [13]])).isEmpty)
        #expect(handovers(from: shape([1, 2], [1: [10]]), to: shape([1, 2], [2: [12]])).isEmpty)
        // 10 is still there, only under another parent.
        #expect(handovers(from: shape([1, 2], [1: [10]]), to: shape([1, 2], [1: [12], 2: [10]])).isEmpty)
    }

    @Test func randomShapesAlwaysReplayCleanly() throws {
        var rng = SplitMix(seed: 42)
        for _ in 0..<500 {
            let a = randomShape(&rng)
            let b = randomShape(&rng)
            _ = try check(a, b)
            let pids = handovers(from: a, to: b)
            #expect(Set(pids.values).count == pids.count)
            _ = try check(a.handingOver(pids), b)
            // Collapse a random third of a's parents.
            let opaque = Set(a.children.keys.filter { _ in rng.next() % 3 == 0 })
            _ = try check(a, b, opaque: opaque)
        }
    }
}

/// Random forests over a small pid range, so consecutive shapes overlap.
private func randomShape(_ rng: inout SplitMix) -> ProcessArrangement.Shape {
    let pids = (1...40).filter { _ in rng.next() % 3 != 0 }.map(Int32.init).shuffled(using: &rng)
    var roots: [Int32] = []
    var children: [Int32: [Int32]] = [:]
    var placed: [Int32] = []
    for pid in pids {
        if placed.isEmpty || rng.next() % 4 == 0 {
            roots.append(pid)
        } else {
            let parent = placed[Int(rng.next() % UInt64(placed.count))]
            children[parent, default: []].append(pid)
        }
        placed.append(pid)
    }
    return shape(roots, children)
}

private struct SplitMix: RandomNumberGenerator {
    var state: UInt64
    init(seed: UInt64) { state = seed }
    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        return z ^ (z >> 31)
    }
}
