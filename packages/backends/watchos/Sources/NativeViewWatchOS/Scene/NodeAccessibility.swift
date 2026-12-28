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

    private func isCountedListItem(_ i: Int) -> Bool {
        guard i > 0, !isDisplayNone(i), let accessibility, let r = row(accessibility, i) else { return false }
        return accessibility.enumValue(r, NvTables.Accessibility.role).flatMap(NvAriaRole.init(rawValue:)) == .listItem
    }

    private func listItemSetPosition(_ i: Int) -> (pos: Int, size: Int) {
        guard isCountedListItem(i), let pId = scene.row(i)?.parentId, let parent = scene.index(of: pId),
              parent != i, let kids = scene.children(of: parent) else { return (0, 0) }
        var count = 0, pos = 0
        for kid in kids {
            guard let ci = scene.index(of: NodeId(raw: kid)), isCountedListItem(ci) else { continue }
            count += 1
            if ci == i { pos = count }
        }
        return pos == 0 ? (0, 0) : (pos, count)
    }

    private func listItemCount(_ listIdx: Int) -> Int {
        guard let kids = scene.children(of: listIdx) else { return 0 }
        var count = 0
        for kid in kids {
            if let ci = scene.index(of: NodeId(raw: kid)), isCountedListItem(ci) { count += 1 }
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
        let setPos = role == .listItem ? listItemSetPosition(i) : (0, 0)
        let itemCount = role == .list ? listItemCount(i) : 0
        return AccessibilityNodeInfo(
            role: role,
            level: Int(accessibility.u32(r, NvTables.Accessibility.level) ?? 0),
            label: string(accessibility, i, NvTables.Accessibility.label),
            hint: string(accessibility, i, NvTables.Accessibility.hint),
            keyShortcuts: string(accessibility, i, NvTables.Accessibility.keyShortcuts),
            value: string(accessibility, i, NvTables.Accessibility.valueText),
            hidden: accessibility.bool(r, NvTables.Accessibility.hidden) == true,
            required: accessibility.bool(r, NvTables.Accessibility.required) == true,
            current: accessibility.enumValue(r, NvTables.Accessibility.current).flatMap(NvAriaCurrent.init(rawValue:)),
            selected: accessibility.enumValue(r, NvTables.Accessibility.selected).flatMap(NvAriaTriState.init(rawValue:)),
            checked: accessibility.enumValue(r, NvTables.Accessibility.checked).flatMap(NvAriaTriState.init(rawValue:)),
            expanded: accessibility.enumValue(r, NvTables.Accessibility.expanded).flatMap(NvAriaTriState.init(rawValue:)),
            live: accessibility.enumValue(r, NvTables.Accessibility.live).flatMap(NvAriaLive.init(rawValue:)),
            valueNow: optFinite(NvTables.Accessibility.valueNow),
            valueMin: optFinite(NvTables.Accessibility.valueMin),
            valueMax: optFinite(NvTables.Accessibility.valueMax),
            posInSet: setPos.0,
            setSize: setPos.1,
            listItemCount: itemCount
        )
    }
}
