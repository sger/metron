// Turns one arrangement shape into the next with NSOutlineView-style edits,
// so the grid can move rows instead of reloading them. A reload rebuilds every
// visible row and cell; sorting by CPU reorders rows on almost every tick.

/// One edit, applied in order: each index refers to the list as left by the
/// edits before it (NSOutlineView's `beginUpdates`/`endUpdates` semantics).
/// `parent == nil` means the top level.
public enum OutlineChange: Equatable, Sendable {
    /// Remove the child at `index`, with its whole subtree.
    case remove(parent: Int32?, index: Int)
    /// Insert `pid` at `index`. Its children are not listed: the outline view
    /// asks the data source for them, as it does for any new item.
    case insert(parent: Int32?, index: Int, pid: Int32)
    case move(parent: Int32?, from: Int, to: Int)
}

/// Rows that can change hands: a process that is gone, and a new one under
/// the same parent that takes over its row. Removing a row and inserting
/// another makes AppKit take all its cells apart and build them again, and on
/// a Mac that is compiling, dozens of processes come and go every second.
///
/// Only childless processes take part, and never one in `except`.
public func handovers(
    from old: ProcessArrangement.Shape, to new: ProcessArrangement.Shape, except: Set<Int32> = []
) -> [Int32: Int32] {
    let (oldPids, newPids) = (Set(parents(of: old).keys), Set(parents(of: new).keys))
    var result: [Int32: Int32] = [:]
    let lists = [(old.roots, new.roots)] + old.children.map { ($0.value, children(new, $0.key)) }
    for (before, after) in lists {
        let gone = before.lazy.filter { !newPids.contains($0) && !except.contains($0) && children(old, $0).isEmpty }
        let arrived = after.lazy.filter { !oldPids.contains($0) && children(new, $0).isEmpty }
        for (a, b) in zip(gone, arrived) { result[a] = b }
    }
    return result
}

extension ProcessArrangement.Shape {
    /// The same rows, some of them now belonging to another process.
    public func handingOver(_ pids: [Int32: Int32]) -> Self {
        guard !pids.isEmpty else { return self }
        var result = self
        result.roots = roots.map { pids[$0] ?? $0 }
        result.children = children.mapValues { $0.map { pids[$0] ?? $0 } }
        return result
    }
}

/// The edits that turn `old` into `new`.
///
/// All removals come first, so a process that changed parent is never in the
/// tree twice. Then, level by level, children are inserted or moved into
/// their new order. Only parents that existed before and kept their place are
/// visited; a newly inserted subtree comes from the data source.
///
/// `opaque` items (collapsed rows, whose children the outline view may have
/// cached) are never edited inside. If such an item's subtree changed, the
/// item itself is removed and inserted again, so its children load fresh.
public func outlineChanges(
    from old: ProcessArrangement.Shape,
    to new: ProcessArrangement.Shape,
    opaque: Set<Int32> = []
) -> [OutlineChange] {
    let newParent = parents(of: new)
    var changes: [OutlineChange] = []

    func sameSubtree(_ pid: Int32) -> Bool {
        let a = children(old, pid)
        return a == children(new, pid) && a.allSatisfy(sameSubtree)
    }

    // Pass 1: removals, deepest index first within each parent. Survivors are
    // the items that stay under the same parent (and whose ancestors stay).
    var survivors = Set<Int32>()
    func removePass(_ parent: Int32?) {
        let list = children(old, parent)
        let keep = list.map { pid in
            newParent[pid] == .some(parent) && (!opaque.contains(pid) || sameSubtree(pid))
        }
        for (index, kept) in keep.enumerated().reversed() where !kept {
            changes.append(.remove(parent: parent, index: index))
        }
        for (pid, kept) in zip(list, keep) where kept {
            survivors.insert(pid)
            if !opaque.contains(pid) { removePass(pid) }
        }
    }
    removePass(nil)

    // Pass 2: inserts and moves into the new order. As many children as
    // possible stay where they are; each other one goes right behind the
    // child before it. (Filling the places from the top instead moves every
    // row below one that sank.)
    func orderPass(_ parent: Int32?) {
        var current = children(old, parent).filter(survivors.contains)
        let target = children(new, parent)
        if current != target {
            let staying = longestCommonOrder(current, target)
            var previous: Int32?
            for pid in target {
                defer { previous = pid }
                if staying.contains(pid) { continue }
                let from = survivors.contains(pid) ? current.firstIndex(of: pid) : nil
                if let from { current.remove(at: from) }
                let index = previous.flatMap(current.firstIndex(of:)).map { $0 + 1 } ?? 0
                current.insert(pid, at: index)
                if let from {
                    if from != index { changes.append(.move(parent: parent, from: from, to: index)) }
                } else {
                    changes.append(.insert(parent: parent, index: index, pid: pid))
                }
            }
        }
        for pid in target where survivors.contains(pid) && !opaque.contains(pid) {
            orderPass(pid)
        }
    }
    orderPass(nil)
    return changes
}

/// The most pids that are in the same order in both lists: the longest
/// increasing run of their places in `old`, read in the order of `new`.
private func longestCommonOrder(_ old: [Int32], _ new: [Int32]) -> Set<Int32> {
    let place = Dictionary(zip(old, old.indices), uniquingKeysWith: { first, _ in first })
    let items = new.compactMap { pid in place[pid].map { (pid: pid, place: $0) } }
    // `ends[n]`: the item with the lowest place that ends a run of n + 1.
    var ends: [Int] = []
    var before: [Int?] = []
    for (i, item) in items.enumerated() {
        var (low, high) = (0, ends.count)
        while low < high {
            let middle = (low + high) / 2
            if items[ends[middle]].place < item.place { low = middle + 1 } else { high = middle }
        }
        before.append(low > 0 ? ends[low - 1] : nil)
        if low == ends.count { ends.append(i) } else { ends[low] = i }
    }
    var result = Set<Int32>()
    var next = ends.last
    while let i = next {
        result.insert(items[i].pid)
        next = before[i]
    }
    return result
}

func children(_ shape: ProcessArrangement.Shape, _ parent: Int32?) -> [Int32] {
    guard let parent else { return shape.roots }
    return shape.children[parent] ?? []
}

/// Each pid's parent in `shape`; `.some(nil)` for a root.
private func parents(of shape: ProcessArrangement.Shape) -> [Int32: Int32?] {
    var result: [Int32: Int32?] = [:]
    for pid in shape.roots { result[pid] = .some(nil) }
    for (parent, list) in shape.children {
        for pid in list { result[pid] = .some(parent) }
    }
    return result
}
