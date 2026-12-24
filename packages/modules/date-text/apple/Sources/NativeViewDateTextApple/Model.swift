import Foundation
import NativeViewHost

/// Live OS `Text(_:style:)` style selected by `NvDateTextModel.resolvedPresentation`.
public enum NvDateTextLiveStyle: Equatable, Sendable {
    case timer
    case relative
    case offset
    case date
    case time
}

/// Deterministic lowering decision for an `NvDateTextModel` before SwiftUI `Text` construction.
public enum NvDateTextPresentation: Equatable, Sendable {
    /// OS-live ticking `Text(timerInterval:countsDown:)`.
    case timerInterval(range: ClosedRange<Date>, countsDown: Bool)
    /// OS-live ticking `Text(date, style:)`.
    case styledDate(date: Date, style: NvDateTextLiveStyle)
    /// Static fallback string when timestamps are unset, inverted, or out of representable range.
    case staticFallback(String)
}

/// Decoded `nv.date_text` table row (`Sendable` value model for SwiftUI & WidgetKit hosts).
public struct NvDateTextModel: Hashable, Sendable {
    /// Earliest Unix epoch second safely representable in ICU/Foundation `Date` (`0001-01-01T00:00:00Z`).
    public static let minRepresentableEpochS: Int64 = -62_135_596_800
    /// Latest Unix epoch second safely representable in ICU/Foundation `Date` (`9999-12-31T23:59:59Z`).
    public static let maxRepresentableEpochS: Int64 = 253_402_300_799

    public let startEpochS: Int64
    public let targetEpochS: Int64
    public let mode: NvDateTextTables.Values.DateTextMode
    public let fallback: String

    public init(
        startEpochS: Int64 = 0,
        targetEpochS: Int64 = 0,
        mode: NvDateTextTables.Values.DateTextMode = .timer,
        fallback: String = ""
    ) {
        self.startEpochS = startEpochS
        self.targetEpochS = targetEpochS
        self.mode = mode
        self.fallback = fallback
    }

    /// Creates a model from Unix epoch milliseconds (floor-divided to whole seconds).
    public init(
        startEpochMs: Int64 = 0,
        targetEpochMs: Int64,
        mode: NvDateTextTables.Values.DateTextMode = .timer,
        fallback: String = ""
    ) {
        self.startEpochS = Self.floorDiv1000(startEpochMs)
        self.targetEpochS = Self.floorDiv1000(targetEpochMs)
        self.mode = mode
        self.fallback = fallback
    }

    /// Creates a model from a generated `NvDateTextTables.DateText.Row` and resolved fallback text.
    public init(row: NvDateTextTables.DateText.Row, fallback: String = "") {
        self.startEpochS = row.startEpochS
        self.targetEpochS = row.targetEpochS
        self.mode = NvDateTextTables.Values.DateTextMode(rawValue: row.mode) ?? .timer
        self.fallback = fallback
    }

    /// `true` when formatting this model depends on the live wall clock rather than static output.
    public var isTimeVarying: Bool {
        switch mode {
        case .timer, .boundedCountdown:
            return targetEpochS != 0 || startEpochS != 0
        case .relative, .offset:
            return targetEpochS != 0 || fallback.isEmpty
        case .time, .date:
            return false
        }
    }

    private static func floorDiv1000(_ ms: Int64) -> Int64 {
        let q = ms / 1_000
        let r = ms % 1_000
        return r < 0 ? q - 1 : q
    }

    /// `true` when `epochS` lies within the safe Foundation/ICU calendar range (`0001`..`9999`).
    public static func isRepresentableEpoch(_ epochS: Int64) -> Bool {
        epochS >= minRepresentableEpochS && epochS <= maxRepresentableEpochS
    }

    /// Resolves this row into its concrete OS-live SwiftUI `Text` strategy (or static fallback).
    public var resolvedPresentation: NvDateTextPresentation {
        let timerFallback = fallback.isEmpty ? "0:00" : fallback
        switch mode {
        case .boundedCountdown:
            if startEpochS == 0 && targetEpochS == 0 {
                return .staticFallback(timerFallback)
            }
            guard Self.isRepresentableEpoch(targetEpochS) else {
                return .staticFallback(timerFallback)
            }
            let effectiveStart: Int64
            if startEpochS != 0 {
                guard Self.isRepresentableEpoch(startEpochS) else {
                    return .staticFallback(timerFallback)
                }
                if startEpochS >= targetEpochS {
                    return .staticFallback("0:00")
                }
                effectiveStart = startEpochS
            } else {
                // No explicit start: bound from Unix epoch (or minRepresentableEpochS for pre-1970 targets)
                // so SwiftUI `Text(timerInterval:countsDown: true)` stops at `0:00` instead of counting up.
                if targetEpochS > 0 {
                    effectiveStart = 0
                } else if targetEpochS > Self.minRepresentableEpochS {
                    effectiveStart = Self.minRepresentableEpochS
                } else {
                    return .staticFallback("0:00")
                }
            }
            let start = Date(timeIntervalSince1970: Double(effectiveStart))
            let end = Date(timeIntervalSince1970: Double(targetEpochS))
            guard start < end else { return .staticFallback("0:00") }
            return .timerInterval(range: start...end, countsDown: true)

        case .timer:
            if startEpochS == 0 && targetEpochS == 0 {
                return .staticFallback(timerFallback)
            }
            // Match Rust/Web/Skia precedence: `targetEpochS` when non-zero, else `startEpochS`.
            let anchor = targetEpochS != 0 ? targetEpochS : startEpochS
            guard Self.isRepresentableEpoch(anchor) else {
                return .staticFallback(timerFallback)
            }
            return .styledDate(date: Date(timeIntervalSince1970: Double(anchor)), style: .timer)

        case .relative:
            return resolveAnchorStyle(.relative)
        case .offset:
            return resolveAnchorStyle(.offset)
        case .time:
            return resolveAnchorStyle(.time)
        case .date:
            return resolveAnchorStyle(.date)
        }
    }

    private func resolveAnchorStyle(_ style: NvDateTextLiveStyle) -> NvDateTextPresentation {
        if targetEpochS == 0 && !fallback.isEmpty {
            return .staticFallback(fallback)
        }
        guard Self.isRepresentableEpoch(targetEpochS) else {
            return .staticFallback(fallback)
        }
        return .styledDate(date: Date(timeIntervalSince1970: Double(targetEpochS)), style: style)
    }

    /// Deterministically formats this row at `nowEpochS` with exact parity to `nativeview_date_text::DateText::format_into`.
    public func formattedText(at nowEpochS: Int64) -> String {
        switch mode {
        case .timer:
            if targetEpochS != 0 {
                return Self.formatHMS(Self.absDiff(targetEpochS, nowEpochS))
            } else if startEpochS != 0 {
                let elapsed: UInt64 = nowEpochS > startEpochS ? Self.absDiff(nowEpochS, startEpochS) : 0
                return Self.formatHMS(elapsed)
            }
            return fallback.isEmpty ? "0:00" : fallback

        case .boundedCountdown:
            if targetEpochS == 0 && startEpochS == 0 {
                return fallback.isEmpty ? "0:00" : fallback
            }
            let effectiveNow = (startEpochS != 0 && nowEpochS < startEpochS) ? startEpochS : nowEpochS
            let remaining: UInt64 = targetEpochS > effectiveNow ? Self.absDiff(targetEpochS, effectiveNow) : 0
            return Self.formatHMS(remaining)

        case .relative:
            if targetEpochS == 0 && !fallback.isEmpty { return fallback }
            return Self.formatCompactDuration(Self.absDiff(targetEpochS, nowEpochS))

        case .offset:
            if targetEpochS == 0 && !fallback.isEmpty { return fallback }
            if targetEpochS == nowEpochS { return "now" }
            let prefix = targetEpochS > nowEpochS ? "+" : "-"
            return prefix + Self.formatCompactDuration(Self.absDiff(targetEpochS, nowEpochS))

        case .time:
            if targetEpochS == 0 && !fallback.isEmpty { return fallback }
            let (_, _, _, hour, minute, _) = Self.utcComponents(targetEpochS)
            return "\(Self.twoDigits(hour)):\(Self.twoDigits(minute))"

        case .date:
            if targetEpochS == 0 && !fallback.isEmpty { return fallback }
            let (year, month, day, _, _, _) = Self.utcComponents(targetEpochS)
            let yAbs: UInt64 = year < 0 ? (0 &- UInt64(bitPattern: year)) : UInt64(year)
            let yStr = yAbs < 1000 ? String(repeating: "0", count: 4 - String(yAbs).count) + String(yAbs) : String(yAbs)
            let sign = year < 0 ? "-" : ""
            return "\(sign)\(yStr)-\(Self.twoDigits(month))-\(Self.twoDigits(day))"
        }
    }

    private static func absDiff(_ a: Int64, _ b: Int64) -> UInt64 {
        let ua = UInt64(bitPattern: a) ^ (UInt64(1) << 63)
        let ub = UInt64(bitPattern: b) ^ (UInt64(1) << 63)
        return ua >= ub ? (ua &- ub) : (ub &- ua)
    }

    private static func twoDigits(_ v: UInt32) -> String {
        v < 10 ? "0\(v)" : "\(v)"
    }

    private static func formatHMS(_ totalSecs: UInt64) -> String {
        let hours = totalSecs / 3_600
        let mins = UInt32((totalSecs % 3_600) / 60)
        let secs = UInt32(totalSecs % 60)
        if hours > 0 {
            return "\(hours):\(twoDigits(mins)):\(twoDigits(secs))"
        }
        return "\(mins):\(twoDigits(secs))"
    }

    private static func formatCompactDuration(_ totalSecs: UInt64) -> String {
        if totalSecs == 0 { return "0s" }
        if totalSecs < 60 { return "\(totalSecs)s" }
        if totalSecs < 3_600 {
            let mins = totalSecs / 60
            let secs = totalSecs % 60
            return secs == 0 ? "\(mins)m" : "\(mins)m \(secs)s"
        }
        if totalSecs < 86_400 {
            let hours = totalSecs / 3_600
            let mins = (totalSecs % 3_600) / 60
            return mins == 0 ? "\(hours)h" : "\(hours)h \(mins)m"
        }
        let days = totalSecs / 86_400
        let hours = (totalSecs % 86_400) / 3_600
        return hours == 0 ? "\(days)d" : "\(days)d \(hours)h"
    }

    /// Howard Hinnant's civil-from-days UTC algorithm matching `nativeview_date_text::utc_components`.
    public static func utcComponents(_ epochS: Int64) -> (year: Int64, month: UInt32, day: UInt32, hour: UInt32, minute: UInt32, second: UInt32) {
        var days = epochS / 86_400
        var rem = epochS % 86_400
        if rem < 0 {
            rem += 86_400
            days -= 1
        }
        let secsOfDay = UInt32(rem)
        let hour = secsOfDay / 3_600
        let minute = (secsOfDay % 3_600) / 60
        let second = secsOfDay % 60

        // Exact integer arithmetic via Double-safe split or Int64 (days fits comfortably in Int64: ±1.06e14).
        let z = days + 719_468
        let era = (z >= 0 ? z : z - 146_096) / 146_097
        let doe = UInt64(z - era * 146_097)
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365
        let y = Int64(yoe) + era * 400
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100)
        let mp = (5 * doy + 2) / 153
        let day = UInt32(doy - (153 * mp + 2) / 5 + 1)
        let month = UInt32(mp < 10 ? mp + 3 : mp - 9)
        let year = y + (month <= 2 ? 1 : 0)
        return (year, month, day, hour, minute, second)
    }

    /// Decodes the `nv.date_text` table row attached to `node` in `reader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NvDateTextModel? {
        guard let table = reader.table(key: NvDateTextTables.DateText.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    /// Decodes the `nv.date_text` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NvDateTextModel? {
        guard table.key == NvDateTextTables.DateText.key,
              table.words >= NvDateTextTables.DateText.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row) { reader.text($0) }
    }

    /// Decodes row `row` from a validated `nv.date_text` `TableReader`.
    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?
    ) -> NvDateTextModel? {
        guard table.key == NvDateTextTables.DateText.key,
              table.words >= NvDateTextTables.DateText.words,
              row >= 0,
              row < table.rowCount
        else { return nil }
        let decoded = NvDateTextTables.DateText.Row.decode(table: table, row: row)
        let fallback = decoded.fallback.len > 0 ? (resolveText(decoded.fallback) ?? "") : ""
        return NvDateTextModel(row: decoded, fallback: fallback)
    }
}
