import NativeViewHost

extension NvRuntimeTables {
    public struct AccessibilityNodeInfo: Equatable, Sendable {
        public let role: NvAriaRole?
        public let level: Int
        public let label: String?
        public let hint: String?
        public let keyShortcuts: String?
        public let value: String?
        public let hidden: Bool
        public let required: Bool
        public let current: NvAriaCurrent?
        public let selected: NvAriaTriState?
        public let checked: NvAriaTriState?
        public let expanded: NvAriaTriState?
        public let live: NvAriaLive?
        public let valueNow: Float?
        public let valueMin: Float?
        public let valueMax: Float?
        public let posInSet: Int
        public let setSize: Int
        public let listItemCount: Int
    }

    private func effectiveVisibilityHidden(_ i: Int) -> Bool {
        var cur = i
        for _ in 0..<scene.nodeCapacity {
            switch visibility(cur) {
            case .hidden: return true
            case .visible: return false
            case .inherit: break
            }
            guard let p = scene.row(cur)?.parentId, let next = scene.index(of: p), next != cur else { break }
            cur = next
        }
        return false
    }

    @inline(__always)
    internal func ownInert(_ i: Int) -> Bool {
        guard let interaction, let r = row(interaction, i) else { return false }
        return interaction.bool(r, NvTables.Interaction.inert) == true
    }

    internal func isInert(_ i: Int) -> Bool {
        guard interaction != nil else { return false }
        var cur = i
        for _ in 0..<scene.nodeCapacity {
            if ownInert(cur) { return true }
            guard let p = scene.row(cur)?.parentId, let next = scene.index(of: p), next != cur else { break }
            cur = next
        }
        return false
    }

    @inline(__always)
    private func childVisibilityHidden(_ i: Int, parentHidden: Bool) -> Bool {
        switch visibility(i) {
        case .hidden: return true
        case .visible: return false
        case .inherit: return parentHidden
        }
    }

    @inline(__always)
    private func isOwnCountedListItem(_ i: Int) -> Bool {
        guard i > 0, let accessibility, let r = row(accessibility, i) else { return false }
        if accessibility.bool(r, NvTables.Accessibility.hidden) == true
            || accessibility.bool(r, NvTables.Accessibility.untilFound) == true { return false }
        return accessibility.enumValue(r, NvTables.Accessibility.role).flatMap(NvAriaRole.init(rawValue:)) == .listItem
    }

    @inline(__always)
    private func isCountedSiblingListItem(_ i: Int, parentVisHidden: Bool) -> Bool {
        i > 0 && !isDisplayNone(i) && !childVisibilityHidden(i, parentHidden: parentVisHidden)
            && !ownInert(i) && isOwnCountedListItem(i)
    }

    private func listItemSetPosition(_ i: Int) -> (pos: Int, size: Int) {
        guard i > 0, !isDisplayNone(i), !isInert(i), !effectiveVisibilityHidden(i), isOwnCountedListItem(i),
              let pId = scene.row(i)?.parentId, let parent = scene.index(of: pId),
              parent != i, let kids = scene.children(of: parent) else { return (0, 0) }
        // Hoist parent's inherited visibility check once outside the sibling loop (O(N), not O(N^2*D)).
        let parentVisHidden = effectiveVisibilityHidden(parent)
        var count = 0, pos = 0
        for kid in kids {
            guard let ci = scene.index(of: NodeId(raw: kid)),
                  isCountedSiblingListItem(ci, parentVisHidden: parentVisHidden) else { continue }
            count += 1
            if ci == i { pos = count }
        }
        return pos == 0 ? (0, 0) : (pos, count)
    }

    private func listItemCount(_ listIdx: Int) -> Int {
        guard !isInert(listIdx), let kids = scene.children(of: listIdx) else { return 0 }
        let parentVisHidden = effectiveVisibilityHidden(listIdx)
        var count = 0
        for kid in kids {
            if let ci = scene.index(of: NodeId(raw: kid)),
               isCountedSiblingListItem(ci, parentVisHidden: parentVisHidden) { count += 1 }
        }
        return count
    }

    public func accessibility(_ i: Int) -> AccessibilityNodeInfo? {
        guard let accessibility, let r = row(accessibility, i) else { return nil }
        func optFinite(_ f: FieldSpec) -> Float? {
            guard accessibility.isPresent(r, f), let v = accessibility.f32(r, f), v.isFinite else { return nil }
            return v
        }
        let role = accessibility.enumValue(r, NvTables.Accessibility.role).flatMap(NvAriaRole.init(rawValue:))
        var (pos, size) = NvSetSemantics.read(scene: scene, table: setSemantics, index: i)
        if role == .listItem && (pos == 0 || size == 0) {
            let implicit = listItemSetPosition(i)
            if pos == 0 { pos = implicit.pos }
            if size == 0 { size = implicit.size }
        }
        let itemCount = role == .list ? listItemCount(i) : 0
        return AccessibilityNodeInfo(
            role: role,
            level: Int(accessibility.u32(r, NvTables.Accessibility.level) ?? 0),
            label: string(accessibility, i, NvTables.Accessibility.label),
            hint: string(accessibility, i, NvTables.Accessibility.hint),
            keyShortcuts: string(accessibility, i, NvTables.Accessibility.keyShortcuts),
            value: string(accessibility, i, NvTables.Accessibility.valueText),
            hidden: accessibility.bool(r, NvTables.Accessibility.hidden) == true
                || accessibility.bool(r, NvTables.Accessibility.untilFound) == true
                || isInert(i),
            required: accessibility.bool(r, NvTables.Accessibility.required) == true,
            current: accessibility.enumValue(r, NvTables.Accessibility.current).flatMap(NvAriaCurrent.init(rawValue:)),
            selected: accessibility.enumValue(r, NvTables.Accessibility.selected).flatMap(NvAriaTriState.init(rawValue:)),
            checked: accessibility.enumValue(r, NvTables.Accessibility.checked).flatMap(NvAriaTriState.init(rawValue:)),
            expanded: accessibility.enumValue(r, NvTables.Accessibility.expanded).flatMap(NvAriaTriState.init(rawValue:)),
            live: accessibility.enumValue(r, NvTables.Accessibility.live).flatMap(NvAriaLive.init(rawValue:)),
            valueNow: optFinite(NvTables.Accessibility.valueNow),
            valueMin: optFinite(NvTables.Accessibility.valueMin),
            valueMax: optFinite(NvTables.Accessibility.valueMax),
            posInSet: pos,
            setSize: size,
            listItemCount: itemCount
        )
    }
}
