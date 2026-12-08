import Foundation
import NativeViewHost

/// Decoded `nv.time_picker` table row (`Sendable` value model for Apple & SwiftUI hosts).
public struct NvTimePickerModel: Hashable, Sendable {
    public static let timeNone: Int32 = -1
    public static let maxTimeSeconds: Int32 = 86_399
    public static let defaultStepSeconds: UInt32 = 60
    public static let timePayloadNone: UInt32 = UInt32.max

    /// Explicit UTC timezone (`GMT+0`) so wall-clock times never drift across local zones or DST.
    public static let utcTimeZone: TimeZone = TimeZone(secondsFromGMT: 0)!

    /// Explicit UTC Gregorian calendar anchored on `2000-01-01` for all `seconds <-> Date` conversions.
    public static var utcGregorianCalendar: Calendar {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = utcTimeZone
        return cal
    }

    /// Locale enforcing 24-hour (`en_GB`) vs 12-hour (`en_US`) clock formatting on Apple pickers.
    public static func locale(use24h: Bool) -> Locale {
        Locale(identifier: use24h ? "en_GB" : "en_US")
    }

    public let value: Int32
    public let min: Int32
    public let max: Int32
    public let stepSeconds: UInt32
    public let use24h: Bool
    public let disabled: Bool
    public let placeholder: String
    public let label: String
    public let tint: Rgba?

    public init(
        value: Int32 = -1,
        min: Int32 = -1,
        max: Int32 = -1,
        stepSeconds: UInt32 = 60,
        use24h: Bool = false,
        disabled: Bool = false,
        placeholder: String = "",
        label: String = "",
        tint: Rgba? = nil
    ) {
        self.value = value
        self.min = min
        self.max = max
        self.stepSeconds = stepSeconds
        self.use24h = use24h
        self.disabled = disabled
        self.placeholder = placeholder
        self.label = label
        self.tint = tint
    }

    /// Normalized step interval (`0` -> `60`).
    public var normalizedStepSeconds: UInt32 {
        Self.normalizeStepSeconds(stepSeconds)
    }

    /// `true` when `normalizedStepSeconds % 60 != 0` (seconds granularity).
    public var showsSeconds: Bool {
        Self.showsSeconds(stepSeconds)
    }

    /// Validated UIKit `UIDatePicker.minuteInterval` in `1...30` dividing `60`.
    public var iosMinuteInterval: Int {
        Self.iosMinuteInterval(stepSeconds)
    }

    /// Validated ordered `(lo, hi)` bounds matching Rust `normalize_time_bounds`.
    public var normalizedBounds: (lo: Int32, hi: Int32) {
        Self.normalizeBounds(min: min, max: max)
    }

    /// Validated `value` clamped against `normalizedBounds` (`-1` when unset or invalid).
    public var clampedValue: Int32 {
        Self.clampTime(value, min: min, max: max)
    }

    /// Clamps an arbitrary candidate seconds value against this picker's `[min, max]` bounds.
    public func clamp(_ candidate: Int32) -> Int32 {
        Self.clampTime(candidate, min: min, max: max)
    }

    /// Formatted 12h/24h display string for `clampedValue`, or `nil` when unset.
    public var formattedTime: String? {
        Self.formatDisplayTime(clampedValue, use24h: use24h, includeSeconds: showsSeconds)
    }

    /// Display text for fallback painting and accessibility (`formattedTime`, else `placeholder`).
    public var displayText: String {
        formattedTime ?? placeholder
    }

    /// `true` when displaying `placeholder` rather than a selected time.
    public var isShowingPlaceholder: Bool {
        formattedTime == nil
    }

    /// Deterministic display seconds for native controls that require a concrete `Date` (`clamped`,
    /// else `lo`, else `hi`, else `00:00:00`).
    public var displaySeconds: Int32 {
        let (lo, hi) = normalizedBounds
        let c = clampedValue
        if c != Self.timeNone { return c }
        if lo != Self.timeNone { return lo }
        if hi != Self.timeNone { return hi }
        return 0
    }

    /// Non-nil UTC `Date` on reference civil date `2000-01-01` for native pickers.
    public var displayDate: Date {
        Self.date(fromSeconds: displaySeconds) ?? Date(timeIntervalSinceReferenceDate: 0)
    }

    /// Lower-bound UTC `Date` on `2000-01-01`, or `nil` when unbounded.
    public var minDate: Date? {
        let lo = normalizedBounds.lo
        return lo != Self.timeNone ? Self.date(fromSeconds: lo) : nil
    }

    /// Upper-bound UTC `Date` on `2000-01-01`, or `nil` when unbounded.
    public var maxDate: Date? {
        let hi = normalizedBounds.hi
        return hi != Self.timeNone ? Self.date(fromSeconds: hi) : nil
    }

    // MARK: - Wall-Clock Helpers (matching Rust `nativeview-time-picker`)

    public static func normalizeStepSeconds(_ stepSeconds: UInt32) -> UInt32 {
        stepSeconds == 0 ? defaultStepSeconds : stepSeconds
    }

    public static func showsSeconds(_ stepSeconds: UInt32) -> Bool {
        (normalizeStepSeconds(stepSeconds) % 60) != 0
    }

    public static func iosMinuteInterval(_ stepSeconds: UInt32) -> Int {
        if showsSeconds(stepSeconds) { return 1 }
        let norm = normalizeStepSeconds(stepSeconds)
        let mins = Swift.min(30, Swift.max(1, Int(norm / 60)))
        let divisors = [1, 2, 3, 4, 5, 6, 10, 12, 15, 20, 30]
        var best = 1
        var bestDist = Int.max
        for d in divisors {
            let dist = abs(d - mins)
            if dist < bestDist {
                bestDist = dist
                best = d
            }
        }
        return best
    }

    public static func packTime(hour: Int, minute: Int, second: Int = 0) -> Int32? {
        guard (0..<24).contains(hour), (0..<60).contains(minute), (0..<60).contains(second) else { return nil }
        return Int32(hour * 3600 + minute * 60 + second)
    }

    public static func unpackTime(_ secs: Int32) -> (hour: Int, minute: Int, second: Int)? {
        guard secs >= 0, secs <= maxTimeSeconds else { return nil }
        let s = Int(secs)
        return (s / 3600, (s % 3600) / 60, s % 60)
    }

    public static func normalizeBounds(min: Int32, max: Int32) -> (lo: Int32, hi: Int32) {
        let lo = unpackTime(min) != nil ? min : timeNone
        let hi = unpackTime(max) != nil ? max : timeNone
        if lo != timeNone && hi != timeNone && lo > hi {
            return (hi, lo)
        }
        return (lo, hi)
    }

    public static func clampTime(_ secs: Int32, min: Int32, max: Int32) -> Int32 {
        guard unpackTime(secs) != nil else { return timeNone }
        let (lo, hi) = normalizeBounds(min: min, max: max)
        var out = secs
        if lo != timeNone && out < lo { out = lo }
        if hi != timeNone && out > hi { out = hi }
        return out
    }

    public static func encodeTimePayload(_ secs: Int32) -> UInt32 {
        unpackTime(secs) != nil ? UInt32(secs) : timePayloadNone
    }

    public static func decodeTimePayload(_ word: UInt32) -> Int32? {
        if word == timePayloadNone { return timeNone }
        if word <= UInt32(maxTimeSeconds) { return Int32(word) }
        return nil
    }

    public static func formatIsoTime(_ secs: Int32, includeSeconds: Bool = false) -> String? {
        guard let (h, m, s) = unpackTime(secs) else { return nil }
        return includeSeconds
            ? String(format: "%02d:%02d:%02d", h, m, s)
            : String(format: "%02d:%02d", h, m)
    }

    public static func formatDisplayTime(_ secs: Int32, use24h: Bool, includeSeconds: Bool) -> String? {
        guard let (h, m, s) = unpackTime(secs) else { return nil }
        if use24h {
            return includeSeconds
                ? String(format: "%02d:%02d:%02d", h, m, s)
                : String(format: "%02d:%02d", h, m)
        }
        let h12 = (h % 12 == 0) ? 12 : (h % 12)
        let suffix = h >= 12 ? "PM" : "AM"
        return includeSeconds
            ? String(format: "%d:%02d:%02d %@", h12, m, s, suffix)
            : String(format: "%d:%02d %@", h12, m, suffix)
    }

    public static func date(fromSeconds secs: Int32) -> Date? {
        guard let (h, m, s) = unpackTime(secs) else { return nil }
        let cal = utcGregorianCalendar
        var dc = DateComponents()
        dc.calendar = cal
        dc.timeZone = utcTimeZone
        dc.era = 1
        dc.year = 2000
        dc.month = 1
        dc.day = 1
        dc.hour = h
        dc.minute = m
        dc.second = s
        return cal.date(from: dc)
    }

    public static func seconds(from date: Date) -> Int32? {
        let cal = utcGregorianCalendar
        let dc = cal.dateComponents([.hour, .minute, .second], from: date)
        guard let h = dc.hour, let m = dc.minute, let s = dc.second else { return nil }
        return packTime(hour: h, minute: m, second: s)
    }

    // MARK: - Policy Geometry & Light/Dark Colors (single-sourced from `TIME_PICKER_POLICY`)

    public static var defaultWidthPx: Double { Double(NvTimePickerPolicy.timePickerDefaultWidthPx) }
    public static var defaultHeightPx: Double { Double(NvTimePickerPolicy.timePickerDefaultHeightPx) }
    public static var minWidthPx: Double { Double(NvTimePickerPolicy.timePickerMinWidthPx) }
    public static var cornerRadiusPx: Double { Double(NvTimePickerPolicy.timePickerCornerRadiusPx) }
    public static var borderWidthPx: Double { Double(NvTimePickerPolicy.timePickerBorderWidthPx) }
    public static var paddingXPx: Double { Double(NvTimePickerPolicy.timePickerPaddingXPx) }
    public static var iconSizePx: Double { Double(NvTimePickerPolicy.timePickerIconSizePx) }
    public static var disabledAlpha: Double { Double(NvTimePickerPolicy.timePickerDisabledAlphaPct) / 100.0 }

    public static func defaultSurfaceColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvTimePickerPolicy.timePickerSurfaceRgba[dark ? 1 : 0]))
    }

    public static func defaultBorderColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvTimePickerPolicy.timePickerBorderRgba[dark ? 1 : 0]))
    }

    public static func defaultTextColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvTimePickerPolicy.timePickerTextRgba[dark ? 1 : 0]))
    }

    public static func defaultPlaceholderColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvTimePickerPolicy.timePickerPlaceholderRgba[dark ? 1 : 0]))
    }

    public static func defaultIconColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvTimePickerPolicy.timePickerIconRgba[dark ? 1 : 0]))
    }

    public static func defaultTintColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvTimePickerPolicy.timePickerTintRgba[dark ? 1 : 0]))
    }

    // MARK: - Table Decoding

    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NvTimePickerModel? {
        guard let table = reader.table(key: NvTimePickerTables.TimePicker.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NvTimePickerModel? {
        guard table.key == NvTimePickerTables.TimePicker.key,
              table.words >= NvTimePickerTables.TimePicker.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row) { reader.text($0) }
    }

    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?
    ) -> NvTimePickerModel? {
        guard table.key == NvTimePickerTables.TimePicker.key,
              table.words >= NvTimePickerTables.TimePicker.words,
              let value = table.i32(row, NvTimePickerTables.TimePicker.value),
              let minV = table.i32(row, NvTimePickerTables.TimePicker.min),
              let maxV = table.i32(row, NvTimePickerTables.TimePicker.max),
              let stepSeconds = table.u32(row, NvTimePickerTables.TimePicker.stepSeconds),
              let use24h = table.bool(row, NvTimePickerTables.TimePicker.use24h),
              let disabled = table.bool(row, NvTimePickerTables.TimePicker.disabled)
        else { return nil }
        let placeholder = table.str(row, NvTimePickerTables.TimePicker.placeholder).flatMap(resolveText) ?? ""
        let label = table.str(row, NvTimePickerTables.TimePicker.label).flatMap(resolveText) ?? ""
        let tint = table.color(row, NvTimePickerTables.TimePicker.tint)
        return NvTimePickerModel(
            value: value,
            min: minV,
            max: maxV,
            stepSeconds: stepSeconds,
            use24h: use24h,
            disabled: disabled,
            placeholder: placeholder,
            label: label,
            tint: tint
        )
    }
}
