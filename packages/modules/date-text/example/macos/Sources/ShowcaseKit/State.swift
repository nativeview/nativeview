import CoreGraphics
import Foundation
import NativeViewDateTextApple
import NativeViewHost
import SwiftUI

/// High-contrast cyan glyph color matching `STAGE_TEXT_COLOR` in `date-text/example/src/app.rs`.
public let dateTextStageColor = Rgba(r: 56, g: 189, b: 248, a: 255)

/// Light slate glyph color used by the 6-mode live comparison cards.
public let dateTextCompareColor = Rgba(r: 226, g: 232, b: 240, a: 255)

/// Step applied by the `-60s` / `+60s` target nudge controls.
public let dateTextNudgeStepS: Int64 = 60

/// Canonical ordered list of all 6 `NvDateTextTables.Values.DateTextMode` variants.
public let orderedDateTextModes: [NvDateTextTables.Values.DateTextMode] = [
    .timer,
    .boundedCountdown,
    .relative,
    .offset,
    .time,
    .date,
]

public extension NvDateTextTables.Values.DateTextMode {
    var showcaseLabel: String {
        switch self {
        case .timer: "Timer"
        case .boundedCountdown: "Countdown"
        case .relative: "Relative"
        case .offset: "Offset"
        case .time: "UTC Time"
        case .date: "UTC Date"
        }
    }

    var wireName: String {
        switch self {
        case .timer: "timer"
        case .boundedCountdown: "bounded_countdown"
        case .relative: "relative"
        case .offset: "offset"
        case .time: "time"
        case .date: "date"
        }
    }

    var showcaseSubtitle: String {
        switch self {
        case .timer:
            "Elapsed stopwatch or unsigned distance to/from target"
        case .boundedCountdown:
            "Countdown clamped to 0:00 once target is reached"
        case .relative:
            "Unsigned compact relative duration (s / m / h / d)"
        case .offset:
            "Signed relative offset (+future / -past / now)"
        case .time:
            "Static UTC wall-clock time (HH:MM)"
        case .date:
            "Static UTC calendar date (YYYY-MM-DD)"
        }
    }
}

/// Timestamp scenario presets matching `TimestampPreset` in `date-text/example/src/state.rs`.
public enum DateTextTimestampPreset: String, CaseIterable, Identifiable, Sendable {
    case soonFuture
    case longFuture
    case recentPast
    case elapsedStopwatch
    case unsetFallback

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .soonFuture: "+2m 30s"
        case .longFuture: "+2h 15m"
        case .recentPast: "-45m"
        case .elapsedStopwatch: "Stopwatch"
        case .unsetFallback: "Fallback"
        }
    }
}

/// Reference UTC epoch presets matching `EpochPreset` in `date-text/example/src/state.rs`.
public enum DateTextEpochPreset: String, CaseIterable, Identifiable, Sendable {
    case leapDay2024
    case solstice2030
    case pre1970

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .leapDay2024: "2024-02-29"
        case .solstice2030: "2030-06-21"
        case .pre1970: "1969-12-31"
        }
    }

    public var epochS: Int64 {
        switch self {
        case .leapDay2024: 1_709_215_509
        case .solstice2030: 1_908_273_600
        case .pre1970: -1
        }
    }
}

/// Active rendering surface selectable in the showcase UI.
public enum DateTextRenderMode: String, CaseIterable, Identifiable, Sendable {
    case sceneCanvas
    case swiftUIDateText

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .sceneCanvas: "Scene Canvas"
        case .swiftUIDateText: "SwiftUI DateText"
        }
    }
}

/// Saturating signed 64-bit addition matching Rust `i64::saturating_add`.
public func saturatingAdd(_ lhs: Int64, _ rhs: Int64) -> Int64 {
    let (result, overflow) = lhs.addingReportingOverflow(rhs)
    if overflow {
        return rhs >= 0 ? Int64.max : Int64.min
    }
    return result
}

/// Saturating signed 64-bit subtraction matching Rust `i64::saturating_sub`.
public func saturatingSub(_ lhs: Int64, _ rhs: Int64) -> Int64 {
    let (result, overflow) = lhs.subtractingReportingOverflow(rhs)
    if overflow {
        return rhs < 0 ? Int64.max : Int64.min
    }
    return result
}

/// Formats `epochS` as ISO-8601 UTC (`YYYY-MM-DDTHH:MM:SSZ`), matching `write_iso8601_utc`.
public func formatIso8601Utc(_ epochS: Int64) -> String {
    let (year, month, day, hour, minute, second) = NvDateTextModel.utcComponents(epochS)
    let yAbs: UInt64 = year < 0 ? (0 &- UInt64(bitPattern: year)) : UInt64(year)
    let yDigits = String(yAbs)
    let yPadded = yDigits.count < 4 ? String(repeating: "0", count: 4 - yDigits.count) + yDigits : yDigits
    let sign = year < 0 ? "-" : ""
    func pad2(_ v: UInt32) -> String { v < 10 ? "0\(v)" : "\(v)" }
    return "\(sign)\(yPadded)-\(pad2(month))-\(pad2(day))T\(pad2(hour)):\(pad2(minute)):\(pad2(second))Z"
}

/// Immutable configuration driving the macOS SwiftUI `nv.date_text` showcase.
public struct DateTextShowcaseConfig: Equatable, Sendable {
    public static let defaultStageSize = CGSize(width: 680, height: 112)

    public var mode: NvDateTextTables.Values.DateTextMode
    public var preset: DateTextTimestampPreset
    public var anchorEpochS: Int64
    public var nudgeS: Int64
    public var renderMode: DateTextRenderMode

    public init(
        mode: NvDateTextTables.Values.DateTextMode = .boundedCountdown,
        preset: DateTextTimestampPreset = .soonFuture,
        anchorEpochS: Int64 = DateTextEpochPreset.leapDay2024.epochS,
        nudgeS: Int64 = 0,
        renderMode: DateTextRenderMode = .sceneCanvas
    ) {
        self.mode = mode
        self.preset = preset
        self.anchorEpochS = anchorEpochS
        self.nudgeS = nudgeS
        self.renderMode = renderMode
    }

    public var selectedEpochPreset: DateTextEpochPreset? {
        DateTextEpochPreset.allCases.first { $0.epochS == anchorEpochS }
    }

    /// Resolves `NvDateTextModel` for `targetMode` (defaults to `self.mode`) matching `DateTextSpec::resolve`.
    public func model(for targetMode: NvDateTextTables.Values.DateTextMode? = nil) -> NvDateTextModel {
        let resolvedMode = targetMode ?? mode
        switch preset {
        case .soonFuture:
            return NvDateTextModel(
                startEpochS: saturatingSub(anchorEpochS, 30),
                targetEpochS: saturatingAdd(saturatingAdd(anchorEpochS, 150), nudgeS),
                mode: resolvedMode,
                fallback: "--"
            )
        case .longFuture:
            return NvDateTextModel(
                startEpochS: anchorEpochS,
                targetEpochS: saturatingAdd(saturatingAdd(anchorEpochS, 8_100), nudgeS),
                mode: resolvedMode,
                fallback: "--"
            )
        case .recentPast:
            return NvDateTextModel(
                startEpochS: saturatingSub(anchorEpochS, 2_700),
                targetEpochS: saturatingAdd(saturatingSub(anchorEpochS, 2_700), nudgeS),
                mode: resolvedMode,
                fallback: "--"
            )
        case .elapsedStopwatch:
            return NvDateTextModel(
                startEpochS: saturatingSub(saturatingSub(anchorEpochS, 3_665), nudgeS),
                targetEpochS: 0,
                mode: resolvedMode,
                fallback: "Idle"
            )
        case .unsetFallback:
            return NvDateTextModel(
                startEpochS: 0,
                targetEpochS: 0,
                mode: resolvedMode,
                fallback: "<no deadline>"
            )
        }
    }

    public var primaryModel: NvDateTextModel {
        model(for: mode)
    }

    public var datetimeEpochS: Int64? {
        let m = primaryModel
        if m.targetEpochS != 0 { return m.targetEpochS }
        if m.startEpochS != 0 { return m.startEpochS }
        return nil
    }

    public var iso8601Label: String {
        guard let epoch = datetimeEpochS else { return "none" }
        return formatIso8601Utc(epoch)
    }

    public var isTimeVarying: Bool {
        let m = primaryModel
        switch m.mode {
        case .timer, .boundedCountdown:
            return m.targetEpochS != 0 || m.startEpochS != 0
        case .relative, .offset:
            return m.targetEpochS != 0 || m.fallback.isEmpty
        case .time, .date:
            return false
        }
    }

    public func referencePreview(for targetMode: NvDateTextTables.Values.DateTextMode? = nil) -> String {
        model(for: targetMode).formattedText(at: anchorEpochS)
    }

    public mutating func selectPreset(_ next: DateTextTimestampPreset) {
        preset = next
        nudgeS = 0
    }

    public mutating func selectEpoch(_ next: DateTextEpochPreset) {
        anchorEpochS = next.epochS
        nudgeS = 0
    }

    public mutating func setAnchorEpoch(_ next: Int64) {
        anchorEpochS = next
        nudgeS = 0
    }

    public mutating func nudge(by deltaS: Int64) {
        nudgeS = saturatingAdd(nudgeS, deltaS)
    }

    public mutating func resetNudge() {
        nudgeS = 0
    }
}
