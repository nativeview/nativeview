import Foundation
import NativeViewHost

/// Decoded `nv.date_picker` table row (`Sendable` value model for Apple & SwiftUI hosts).
public struct NvDatePickerModel: Hashable, Sendable {
    public static let dateNone: Int32 = 0
    public static let minYear: Int32 = 1
    public static let maxYear: Int32 = 9999

    /// Explicit UTC timezone (`GMT+0`) so civil dates never shift by ±1 day across local zones or DST.
    public static let utcTimeZone: TimeZone = TimeZone(secondsFromGMT: 0)!

    /// Explicit UTC Gregorian calendar for all `YYYYMMDD <-> Date` conversions.
    public static var utcGregorianCalendar: Calendar {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = utcTimeZone
        return cal
    }

    public let value: Int32
    public let min: Int32
    public let max: Int32
    public let disabled: Bool
    public let placeholder: String
    public let label: String
    public let tint: Rgba?

    public init(
        value: Int32 = 0,
        min: Int32 = 0,
        max: Int32 = 0,
        disabled: Bool = false,
        placeholder: String = "",
        label: String = "",
        tint: Rgba? = nil
    ) {
        self.value = value
        self.min = min
        self.max = max
        self.disabled = disabled
        self.placeholder = placeholder
        self.label = label
        self.tint = tint
    }

    /// Validated ordered `(lo, hi)` bounds matching Rust `normalize_date_bounds`.
    public var normalizedBounds: (lo: Int32, hi: Int32) {
        Self.normalizeBounds(min: min, max: max)
    }

    /// Validated `value` clamped against `normalizedBounds` (`0` when unset or invalid).
    public var clampedValue: Int32 {
        Self.clampDate(value, min: min, max: max)
    }

    /// Clamps an arbitrary candidate packed date against this picker's `[min, max]` bounds.
    public func clamp(_ candidate: Int32) -> Int32 {
        Self.clampDate(candidate, min: min, max: max)
    }

    /// Formatted ISO-8601 `"YYYY-MM-DD"` string for `clampedValue`, or `nil` when unset.
    public var formattedDate: String? {
        Self.formatIsoDate(clampedValue)
    }

    /// Display text for trigger fallback and accessibility (`YYYY-MM-DD`, else `placeholder`).
    public var displayText: String {
        formattedDate ?? placeholder
    }

    /// `true` when displaying `placeholder` rather than a selected civil date.
    public var isShowingPlaceholder: Bool {
        formattedDate == nil
    }

    /// Non-nil UTC `Date` suitable for `SwiftUI.DatePicker` (clamped `value`, else clamped `fallbackNow`).
    public func displayDate(fallbackNow: Date = Date()) -> Date {
        let (lo, hi) = normalizedBounds
        let target: Int32
        if clampedValue != Self.dateNone {
            target = clampedValue
        } else {
            let fallbackPacked = Self.packed(from: fallbackNow) ?? 20000101
            target = Self.clampDate(fallbackPacked, min: lo, max: hi)
        }
        return Self.date(fromPacked: target, hour: 12, minute: 0, second: 0) ?? fallbackNow
    }

    /// Lower-bound UTC `Date` (`00:00:00Z`), or `nil` when unbounded.
    public var minDate: Date? {
        let lo = normalizedBounds.lo
        return lo != Self.dateNone ? Self.date(fromPacked: lo, hour: 0, minute: 0, second: 0) : nil
    }

    /// Upper-bound UTC `Date` (`23:59:59Z`), or `nil` when unbounded.
    public var maxDate: Date? {
        let hi = normalizedBounds.hi
        return hi != Self.dateNone ? Self.date(fromPacked: hi, hour: 23, minute: 59, second: 59) : nil
    }

    // MARK: - Civil Date Helpers (matching Rust `nativeview-date-picker`)

    public static func isLeapYear(_ year: Int32) -> Bool {
        (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
    }

    public static func daysInMonth(year: Int32, month: Int) -> Int {
        switch month {
        case 1, 3, 5, 7, 8, 10, 12: 31
        case 4, 6, 9, 11: 30
        case 2: isLeapYear(year) ? 29 : 28
        default: 0
        }
    }

    public static func packDate(year: Int32, month: Int, day: Int) -> Int32? {
        guard year >= minYear, year <= maxYear, month >= 1, month <= 12 else { return nil }
        let dim = daysInMonth(year: year, month: month)
        guard day >= 1, day <= dim else { return nil }
        return year * 10_000 + Int32(month) * 100 + Int32(day)
    }

    public static func unpackDate(_ packed: Int32) -> (year: Int32, month: Int, day: Int)? {
        guard packed > 0 else { return nil }
        let y = packed / 10_000
        let m = Int((packed / 100) % 100)
        let d = Int(packed % 100)
        guard packDate(year: y, month: m, day: d) == packed else { return nil }
        return (y, m, d)
    }

    public static func normalizeBounds(min: Int32, max: Int32) -> (lo: Int32, hi: Int32) {
        let lo = unpackDate(min) != nil ? min : dateNone
        let hi = unpackDate(max) != nil ? max : dateNone
        if lo != dateNone && hi != dateNone && lo > hi {
            return (hi, lo)
        }
        return (lo, hi)
    }

    public static func clampDate(_ val: Int32, min: Int32, max: Int32) -> Int32 {
        guard unpackDate(val) != nil else { return dateNone }
        let (lo, hi) = normalizeBounds(min: min, max: max)
        var out = val
        if lo != dateNone && out < lo { out = lo }
        if hi != dateNone && out > hi { out = hi }
        return out
    }

    public static func formatIsoDate(_ packed: Int32) -> String? {
        guard let (y, m, d) = unpackDate(packed) else { return nil }
        return String(format: "%04d-%02d-%02d", Int(y), m, d)
    }

    public static func date(fromPacked packed: Int32, hour: Int = 12, minute: Int = 0, second: Int = 0) -> Date? {
        guard let (y, m, d) = unpackDate(packed) else { return nil }
        let cal = utcGregorianCalendar
        var dc = DateComponents()
        dc.calendar = cal
        dc.timeZone = utcTimeZone
        dc.era = 1
        dc.year = Int(y)
        dc.month = m
        dc.day = d
        dc.hour = hour
        dc.minute = minute
        dc.second = second
        return cal.date(from: dc)
    }

    public static func packed(from date: Date) -> Int32? {
        let cal = utcGregorianCalendar
        let dc = cal.dateComponents([.era, .year, .month, .day], from: date)
        guard dc.era == 1, let y = dc.year, let m = dc.month, let d = dc.day else { return nil }
        return packDate(year: Int32(y), month: m, day: d)
    }

    // MARK: - Policy Geometry & Colors

    public static var defaultWidthPx: Double { Double(NvDatePickerPolicy.datePickerDefaultWidthPx) }
    public static var defaultHeightPx: Double { Double(NvDatePickerPolicy.datePickerDefaultHeightPx) }
    public static var minWidthPx: Double { Double(NvDatePickerPolicy.datePickerMinWidthPx) }
    public static var cornerRadiusPx: Double { Double(NvDatePickerPolicy.datePickerCornerRadiusPx) }
    public static var paddingXPx: Double { Double(NvDatePickerPolicy.datePickerPaddingXPx) }
    public static var iconSizePx: Double { Double(NvDatePickerPolicy.datePickerIconSizePx) }
    public static var defaultBgColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvDatePickerPolicy.datePickerBgRgba)) }
    public static var defaultBorderColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvDatePickerPolicy.datePickerBorderRgba)) }
    public static var defaultTextColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvDatePickerPolicy.datePickerTextRgba)) }
    public static var defaultPlaceholderColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvDatePickerPolicy.datePickerPlaceholderRgba)) }
    public static var defaultDarkBgColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvDatePickerPolicy.datePickerDarkBgRgba)) }
    public static var defaultDarkBorderColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvDatePickerPolicy.datePickerDarkBorderRgba)) }
    public static var defaultDarkTextColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvDatePickerPolicy.datePickerDarkTextRgba)) }
    public static var defaultDarkPlaceholderColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvDatePickerPolicy.datePickerDarkPlaceholderRgba)) }
    public static var defaultTintColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvDatePickerPolicy.datePickerTintRgba)) }
    public static var disabledAlpha: Double { Double(NvDatePickerPolicy.datePickerDisabledAlphaPct) / 100.0 }

    /// Light/dark surface background color from `DATE_PICKER_POLICY`.
    public static func defaultBgColor(dark: Bool) -> Rgba {
        dark ? defaultDarkBgColor : defaultBgColor
    }

    /// Light/dark border stroke color from `DATE_PICKER_POLICY`.
    public static func defaultBorderColor(dark: Bool) -> Rgba {
        dark ? defaultDarkBorderColor : defaultBorderColor
    }

    /// Light/dark date text color from `DATE_PICKER_POLICY`.
    public static func defaultTextColor(dark: Bool) -> Rgba {
        dark ? defaultDarkTextColor : defaultTextColor
    }

    /// Light/dark placeholder text color from `DATE_PICKER_POLICY`.
    public static func defaultPlaceholderColor(dark: Bool) -> Rgba {
        dark ? defaultDarkPlaceholderColor : defaultPlaceholderColor
    }

    // MARK: - Table Decoding

    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NvDatePickerModel? {
        guard let table = reader.table(key: NvDatePickerTables.DatePicker.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NvDatePickerModel? {
        guard table.key == NvDatePickerTables.DatePicker.key,
              table.words >= NvDatePickerTables.DatePicker.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row) { reader.text($0) }
    }

    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?
    ) -> NvDatePickerModel? {
        guard table.key == NvDatePickerTables.DatePicker.key,
              table.words >= NvDatePickerTables.DatePicker.words,
              let value = table.i32(row, NvDatePickerTables.DatePicker.value),
              let minV = table.i32(row, NvDatePickerTables.DatePicker.min),
              let maxV = table.i32(row, NvDatePickerTables.DatePicker.max),
              let disabled = table.bool(row, NvDatePickerTables.DatePicker.disabled)
        else { return nil }
        let placeholder = table.str(row, NvDatePickerTables.DatePicker.placeholder).flatMap(resolveText) ?? ""
        let label = table.str(row, NvDatePickerTables.DatePicker.label).flatMap(resolveText) ?? ""
        let tint = table.color(row, NvDatePickerTables.DatePicker.tint)
        return NvDatePickerModel(
            value: value,
            min: minV,
            max: maxV,
            disabled: disabled,
            placeholder: placeholder,
            label: label,
            tint: tint
        )
    }
}
