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
    public let relativeStyle: NvDateTextTables.Values.RelativeTimestampStyle
    public let fallback: String
    public let timeZone: String
    public let locale: String

    public init(
        startEpochS: Int64 = 0,
        targetEpochS: Int64 = 0,
        mode: NvDateTextTables.Values.DateTextMode = .timer,
        fallback: String = "",
        relativeStyle: NvDateTextTables.Values.RelativeTimestampStyle = .compact,
        timeZone: String = "",
        locale: String = ""
    ) {
        self.startEpochS = startEpochS
        self.targetEpochS = targetEpochS
        self.mode = mode
        self.relativeStyle = relativeStyle
        self.fallback = fallback
        self.timeZone = timeZone
        self.locale = locale
    }

    /// Creates a model from Unix epoch milliseconds (floor-divided to whole seconds).
    public init(
        startEpochMs: Int64 = 0,
        targetEpochMs: Int64,
        mode: NvDateTextTables.Values.DateTextMode = .timer,
        fallback: String = "",
        relativeStyle: NvDateTextTables.Values.RelativeTimestampStyle = .compact,
        timeZone: String = "",
        locale: String = ""
    ) {
        self.startEpochS = Self.floorDiv1000(startEpochMs)
        self.targetEpochS = Self.floorDiv1000(targetEpochMs)
        self.mode = mode
        self.relativeStyle = relativeStyle
        self.fallback = fallback
        self.timeZone = timeZone
        self.locale = locale
    }

    /// Creates a model from a generated `NvDateTextTables.DateText.Row` and resolved strings.
    public init(
        row: NvDateTextTables.DateText.Row,
        fallback: String = "",
        timeZone: String = "",
        locale: String = ""
    ) {
        self.startEpochS = row.startEpochS
        self.targetEpochS = row.targetEpochS
        self.mode = NvDateTextTables.Values.DateTextMode(rawValue: row.mode) ?? .timer
        self.relativeStyle = NvDateTextTables.Values.RelativeTimestampStyle(rawValue: row.relativeStyle) ?? .compact
        self.fallback = fallback
        self.timeZone = timeZone
        self.locale = locale
    }

    /// Resolves `timeZone` to a Foundation `TimeZone` (UTC when empty).
    public var resolvedTimeZone: TimeZone {
        let tz = timeZone.trimmingCharacters(in: .whitespacesAndNewlines)
        if tz.isEmpty || tz.caseInsensitiveCompare("UTC") == .orderedSame || tz.caseInsensitiveCompare("Z") == .orderedSame {
            return TimeZone(secondsFromGMT: 0)!
        }
        if tz.caseInsensitiveCompare("local") == .orderedSame || tz.caseInsensitiveCompare("system") == .orderedSame {
            return TimeZone.current
        }
        if let named = TimeZone(identifier: tz) {
            return named
        }
        if let off = Self.parseFixedOffsetSeconds(tz), let fixed = TimeZone(secondsFromGMT: off) {
            return fixed
        }
        return TimeZone(secondsFromGMT: 0)!
    }

    /// Resolves `locale` to a Foundation `Locale` (`en_US_POSIX` / `en_US` when empty).
    public var resolvedLocale: Locale {
        let trimmed = locale.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? Locale(identifier: "en_US") : Locale(identifier: trimmed)
    }

    /// Hover tooltip displaying localized exact local time in `timeZone` AND exact UTC time.
    public var tooltipText: String {
        let anchor = targetEpochS != 0 ? targetEpochS : startEpochS
        guard anchor != 0 else { return "" }
        let u = Self.utcComponents(anchor)
        let utcIso = "\(Self.formatYear(u.year))-\(Self.twoDigits(u.month))-\(Self.twoDigits(u.day)) \(Self.twoDigits(u.hour)):\(Self.twoDigits(u.minute)):\(Self.twoDigits(u.second)) UTC"
        let trimmed = timeZone.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty || trimmed.caseInsensitiveCompare("UTC") == .orderedSame || trimmed.caseInsensitiveCompare("Z") == .orderedSame {
            return "\(Self.formatCalendarDate(epochS: anchor, tz: TimeZone(secondsFromGMT: 0)!, locale: resolvedLocale, includeYear: true)), \(Self.twoDigits(u.hour)):\(Self.twoDigits(u.minute)):\(Self.twoDigits(u.second)) UTC"
        }
        let tz = resolvedTimeZone
        let off = Self.offsetSeconds(for: tz, at: anchor)
        let l = Self.utcComponents(Self.satAdd(anchor, Int64(off)))
        let abbr = tz.abbreviation(for: Date(timeIntervalSince1970: Double(anchor))) ?? Self.isoOffset(off)
        let cal = Self.formatCalendarDate(epochS: anchor, tz: tz, locale: resolvedLocale, includeYear: true)
        return "\(cal), \(Self.twoDigits(l.hour)):\(Self.twoDigits(l.minute)):\(Self.twoDigits(l.second)) \(abbr) (\(utcIso))"
    }

    /// Exact next wall-clock boundary delay in seconds (minute -> hour -> local midnight -> New Year -> `nil` for static past-year dates).
    public func nextNaturalChangeDelaySeconds(at nowEpochS: Int64) -> TimeInterval? {
        guard mode == .relative && relativeStyle == .natural else {
            if mode == .boundedCountdown && nowEpochS >= targetEpochS { return nil }
            return isTimeVarying ? 1.0 : nil
        }
        if targetEpochS == 0 && !fallback.isEmpty { return nil }
        let absS = Self.absDiff(targetEpochS, nowEpochS)
        if absS < 60 {
            let secs: UInt64 = targetEpochS >= nowEpochS ? (absS + 60) : (60 - absS)
            return TimeInterval(max(1, secs))
        }
        if absS < 3_600 {
            return targetEpochS > nowEpochS ? TimeInterval((absS % 60) + 1) : TimeInterval(60 - (absS % 60))
        }
        let tz = resolvedTimeZone
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = tz
        let nowDate = Date(timeIntervalSince1970: Double(nowEpochS))
        let nextMid = cal.nextDate(after: nowDate, matching: DateComponents(hour: 0, minute: 0, second: 0), matchingPolicy: .nextTime)
        let toMid = max(1.0, (nextMid?.timeIntervalSince(nowDate) ?? 3_600.0).rounded(.up))
        let tDay = Self.localUnixDays(targetEpochS, tz: tz)
        let nDay = Self.localUnixDays(nowEpochS, tz: tz)
        let dayDiff = tDay - nDay
        if dayDiff == 0 {
            let hStep = targetEpochS > nowEpochS ? Double((absS % 3_600) + 1) : Double(3_600 - (absS % 3_600))
            return min(hStep, toMid)
        }
        if dayDiff == -1 { return toMid }
        if dayDiff == 1 { return min(toMid, max(1.0, Double(absS) - 3_599.0)) }
        let tc = Self.utcComponents(Self.satAdd(targetEpochS, Int64(Self.offsetSeconds(for: tz, at: targetEpochS))))
        let nc = Self.utcComponents(Self.satAdd(nowEpochS, Int64(Self.offsetSeconds(for: tz, at: nowEpochS))))
        if dayDiff < -1 && tc.year != nc.year { return nil }
        let nextNY = cal.nextDate(after: nowDate, matching: DateComponents(month: 1, day: 1, hour: 0, minute: 0, second: 0), matchingPolicy: .nextTime)
        let toNY = max(1.0, (nextNY?.timeIntervalSince(nowDate) ?? 86_400.0).rounded(.up))
        if dayDiff < -1 { return toNY }
        let targetDate = Date(timeIntervalSince1970: Double(targetEpochS))
        let targetStart = cal.startOfDay(for: targetDate)
        let tomorrowStart = cal.date(byAdding: .day, value: -1, to: targetStart)
        let toTomorrow = max(1.0, (tomorrowStart?.timeIntervalSince(nowDate) ?? toMid).rounded(.up))
        return tc.year != nc.year ? min(toNY, toTomorrow) : toTomorrow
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
            if relativeStyle == .natural {
                return formatNaturalRelative(at: nowEpochS)
            }
            return Self.formatCompactDuration(Self.absDiff(targetEpochS, nowEpochS))

        case .offset:
            if targetEpochS == 0 && !fallback.isEmpty { return fallback }
            if targetEpochS == nowEpochS { return "now" }
            let prefix = targetEpochS > nowEpochS ? "+" : "-"
            return prefix + Self.formatCompactDuration(Self.absDiff(targetEpochS, nowEpochS))

        case .time:
            if targetEpochS == 0 && !fallback.isEmpty { return fallback }
            let off = Self.offsetSeconds(for: resolvedTimeZone, at: targetEpochS)
            let (_, _, _, hour, minute, _) = Self.utcComponents(Self.satAdd(targetEpochS, Int64(off)))
            return "\(Self.twoDigits(hour)):\(Self.twoDigits(minute))"

        case .date:
            if targetEpochS == 0 && !fallback.isEmpty { return fallback }
            let off = Self.offsetSeconds(for: resolvedTimeZone, at: targetEpochS)
            let (year, month, day, _, _, _) = Self.utcComponents(Self.satAdd(targetEpochS, Int64(off)))
            return "\(Self.formatYear(year))-\(Self.twoDigits(month))-\(Self.twoDigits(day))"
        }
    }

    private func formatNaturalRelative(at nowEpochS: Int64) -> String {
        let absS = Self.absDiff(targetEpochS, nowEpochS)
        let isFuture = targetEpochS > nowEpochS
        let lang = locale.split(whereSeparator: { $0 == "-" || $0 == "_" }).first.map { $0.lowercased() } ?? "en"
        if absS < 60 {
            switch lang {
            case "de": return "gerade eben"
            case "fr": return "à l’instant"
            case "es": return "ahora mismo"
            case "ja": return "たった今"
            case "zh": return "刚刚"
            case "ko": return "방금"
            case "ar": return "الآن"
            case "he", "iw": return "ממש עכשיו"
            default: return "just now"
            }
        }
        if absS < 3_600 {
            return Self.formatNaturalUnit(lang: lang, count: absS / 60, future: isFuture, isHour: false)
        }
        let tz = resolvedTimeZone
        let dayDiff = Self.localUnixDays(targetEpochS, tz: tz) - Self.localUnixDays(nowEpochS, tz: tz)
        if dayDiff == 0 {
            return Self.formatNaturalUnit(lang: lang, count: absS / 3_600, future: isFuture, isHour: true)
        }
        if dayDiff == -1 {
            switch lang {
            case "de": return "gestern"
            case "fr": return "hier"
            case "es": return "ayer"
            case "ja": return "昨日"
            case "zh": return "昨天"
            case "ko": return "어제"
            case "ar": return "أمس"
            case "he", "iw": return "אתמול"
            default: return "yesterday"
            }
        }
        if dayDiff == 1 {
            switch lang {
            case "de": return "morgen"
            case "fr": return "demain"
            case "es": return "mañana"
            case "ja": return "明日"
            case "zh": return "明天"
            case "ko": return "내일"
            case "ar": return "غدًا"
            case "he", "iw": return "מחר"
            default: return "tomorrow"
            }
        }
        let tc = Self.utcComponents(Self.satAdd(targetEpochS, Int64(Self.offsetSeconds(for: tz, at: targetEpochS))))
        let nc = Self.utcComponents(Self.satAdd(nowEpochS, Int64(Self.offsetSeconds(for: tz, at: nowEpochS))))
        return Self.formatCalendarDate(epochS: targetEpochS, tz: tz, locale: resolvedLocale, includeYear: tc.year != nc.year)
    }

    private static func formatNaturalUnit(lang: String, count: UInt64, future: Bool, isHour: Bool) -> String {
        switch lang {
        case "de":
            let u = isHour ? "Std." : "Min."
            return future ? "in \(count) \(u)" : "vor \(count) \(u)"
        case "fr":
            let u = isHour ? "h" : "min"
            return future ? "dans \(count) \(u)" : "il y a \(count) \(u)"
        case "es":
            let u = isHour ? "h" : "min"
            return future ? "en \(count) \(u)" : "hace \(count) \(u)"
        case "ja":
            let u = isHour ? "時間" : "分"
            return future ? "\(count)\(u)後" : "\(count)\(u)前"
        case "zh":
            let u = isHour ? "小时" : "分钟"
            return future ? "\(count)\(u)后" : "\(count)\(u)前"
        case "ko":
            let u = isHour ? "시간" : "분"
            return future ? "\(count)\(u) 후" : "\(count)\(u) 전"
        case "ar", "he", "iw":
            let fmt = RelativeDateTimeFormatter()
            fmt.locale = Locale(identifier: lang)
            fmt.unitsStyle = .short
            var comps = DateComponents()
            let signed = future ? Int(count) : -Int(count)
            if isHour { comps.hour = signed } else { comps.minute = signed }
            return fmt.localizedString(from: comps)
        default:
            let u = isHour ? "h" : "m"
            return future ? "in \(count)\(u)" : "\(count)\(u) ago"
        }
    }

    private static func localUnixDays(_ epochS: Int64, tz: TimeZone) -> Int64 {
        let s = satAdd(epochS, Int64(offsetSeconds(for: tz, at: epochS)))
        var d = s / 86_400
        if s % 86_400 < 0 { d -= 1 }
        return d
    }

    private static func formatCalendarDate(epochS: Int64, tz: TimeZone, locale: Locale, includeYear: Bool) -> String {
        if isRepresentableEpoch(epochS) {
            let fmt = DateFormatter()
            fmt.locale = locale
            fmt.timeZone = tz
            fmt.setLocalizedDateFormatFromTemplate(includeYear ? "yMMMd" : "MMMd")
            return fmt.string(from: Date(timeIntervalSince1970: Double(epochS)))
        }
        let tc = utcComponents(satAdd(epochS, Int64(offsetSeconds(for: tz, at: epochS))))
        let enMonths = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        let m = enMonths[max(0, min(11, Int(tc.month) - 1))]
        return includeYear ? "\(m) \(tc.day), \(formatYear(tc.year))" : "\(m) \(tc.day)"
    }

    private static func formatYear(_ year: Int64) -> String {
        let yAbs: UInt64 = year < 0 ? (0 &- UInt64(bitPattern: year)) : UInt64(year)
        let yStr = yAbs < 1000 ? String(repeating: "0", count: 4 - String(yAbs).count) + String(yAbs) : String(yAbs)
        return year < 0 ? "-\(yStr)" : yStr
    }

    private static func isoOffset(_ off: Int) -> String {
        let sign = off < 0 ? "-" : "+"
        let mag = abs(off)
        return "\(sign)\(twoDigits(UInt32(mag / 3600))):\(twoDigits(UInt32((mag % 3600) / 60)))"
    }

    private static func offsetSeconds(for tz: TimeZone, at epochS: Int64) -> Int {
        guard isRepresentableEpoch(epochS) else { return tz.secondsFromGMT() }
        return tz.secondsFromGMT(for: Date(timeIntervalSince1970: Double(epochS)))
    }

    private static func satAdd(_ a: Int64, _ b: Int64) -> Int64 {
        let (res, overflow) = a.addingReportingOverflow(b)
        if overflow { return b >= 0 ? Int64.max : Int64.min }
        return res
    }

    private static func parseFixedOffsetSeconds(_ raw: String) -> Int? {
        var s = raw
        if s.uppercased().hasPrefix("UTC") || s.uppercased().hasPrefix("GMT") { s = String(s.dropFirst(3)) }
        guard let first = s.first, first == "+" || first == "-" else { return nil }
        let sign = first == "-" ? -1 : 1
        let rest = String(s.dropFirst())
        let parts = rest.split(separator: ":", omittingEmptySubsequences: false)
        let h: Int
        let m: Int
        if parts.count == 2 {
            guard let hh = Int(parts[0]), let mm = Int(parts[1]), parts[1].count == 2 else { return nil }
            h = hh; m = mm
        } else if rest.count == 4, let hh = Int(rest.prefix(2)), let mm = Int(rest.suffix(2)) {
            h = hh; m = mm
        } else if rest.count <= 2, let hh = Int(rest) {
            h = hh; m = 0
        } else {
            return nil
        }
        guard h >= 0, h <= 18, m >= 0, m < 60 else { return nil }
        let total = sign * (h * 3600 + m * 60)
        return abs(total) <= 18 * 3600 ? total : nil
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
        let timeZone = decoded.timeZone.len > 0 ? (resolveText(decoded.timeZone) ?? "") : ""
        let locale = decoded.locale.len > 0 ? (resolveText(decoded.locale) ?? "") : ""
        return NvDateTextModel(row: decoded, fallback: fallback, timeZone: timeZone, locale: locale)
    }
}
