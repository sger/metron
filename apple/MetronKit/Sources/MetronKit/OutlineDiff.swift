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

    // Pass 2: inserts and moves into the new order.
    func orderPass(_ parent: Int32?) {
        var current = children(old, parent).filter(survivors.contains)
        let target = children(new, parent)
        for (index, pid) in target.enumerated() {
            if index < current.count, current[index] == pid { continue }
            if let from = current.firstIndex(of: pid) {
                changes.append(.move(parent: parent, from: from, to: index))
                current.remove(at: from)
                current.insert(pid, at: index)
            } else {
                changes.append(.insert(parent: parent, index: index, pid: pid))
                current.insert(pid, at: index)
            }
        }
        for pid in target where survivors.contains(pid) && !opaque.contains(pid) {
            orderPass(pid)
        }
    }
    orderPass(nil)
    return changes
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
