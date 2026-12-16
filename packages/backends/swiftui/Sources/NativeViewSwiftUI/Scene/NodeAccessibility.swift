import NativeViewHost

extension NvRuntimeTables {
    public struct AccessibilityNodeInfo: Equatable, Sendable {
        public let role: NvAriaRole?
        public let level: Int
        public let label: String?
        public let hint: String?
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
    }

    public func accessibility(_ i: Int) -> AccessibilityNodeInfo? {
        guard let accessibility, let r = row(accessibility, i) else { return nil }
        func optFinite(_ f: FieldSpec) -> Float? {
            guard accessibility.isPresent(r, f), let v = accessibility.f32(r, f), v.isFinite else { return nil }
            return v
        }
        return AccessibilityNodeInfo(
            role: accessibility.enumValue(r, NvTables.Accessibility.role).flatMap(NvAriaRole.init(rawValue:)),
            level: Int(accessibility.u32(r, NvTables.Accessibility.level) ?? 0),
            label: string(accessibility, i, NvTables.Accessibility.label),
            hint: string(accessibility, i, NvTables.Accessibility.hint),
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
            valueMax: optFinite(NvTables.Accessibility.valueMax)
        )
    }
}
