import Foundation
import NveHost

/// Live OS `Text(_:style:)` style selected by `NveDateTextModel.resolvedPresentation`.
public enum NveDateTextLiveStyle: Equatable, Sendable {
    case timer
    case relative
    case offset
    case date
    case time
}

/// Deterministic lowering decision for an `NveDateTextModel` before SwiftUI `Text` construction.
public enum NveDateTextPresentation: Equatable, Sendable {
    /// OS-live ticking `Text(timerInterval:countsDown:)`.
    case timerInterval(range: ClosedRange<Date>, countsDown: Bool)
    /// OS-live ticking `Text(date, style:)`.
    case styledDate(date: Date, style: NveDateTextLiveStyle)
    /// Static fallback string when timestamps are unset, inverted, or out of representable range.
    case staticFallback(String)
}

/// Decoded `nve.date_text` table row (`Sendable` value model for SwiftUI & WidgetKit hosts).
public struct NveDateTextModel: Hashable, Sendable {
    /// Earliest Unix epoch second safely representable in ICU/Foundation `Date` (`0001-01-01T00:00:00Z`).
    public static let minRepresentableEpochS: Int64 = -62_135_596_800
    /// Latest Unix epoch second safely representable in ICU/Foundation `Date` (`9999-12-31T23:59:59Z`).
    public static let maxRepresentableEpochS: Int64 = 253_402_300_799

    public let startEpochS: Int64
    public let targetEpochS: Int64
    public let mode: NveDateTextTables.Values.DateTextMode
    public let fallback: String

    public init(
        startEpochS: Int64 = 0,
        targetEpochS: Int64 = 0,
        mode: NveDateTextTables.Values.DateTextMode = .timer,
        fallback: String = ""
    ) {
        self.startEpochS = startEpochS
        self.targetEpochS = targetEpochS
        self.mode = mode
        self.fallback = fallback
    }

    /// `true` when `epochS` lies within the safe Foundation/ICU calendar range (`0001`..`9999`).
    public static func isRepresentableEpoch(_ epochS: Int64) -> Bool {
        epochS >= minRepresentableEpochS && epochS <= maxRepresentableEpochS
    }

    /// Resolves this row into its concrete OS-live SwiftUI `Text` strategy (or static fallback).
    public var resolvedPresentation: NveDateTextPresentation {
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

    private func resolveAnchorStyle(_ style: NveDateTextLiveStyle) -> NveDateTextPresentation {
        if targetEpochS == 0 && !fallback.isEmpty {
            return .staticFallback(fallback)
        }
        guard Self.isRepresentableEpoch(targetEpochS) else {
            return .staticFallback(fallback)
        }
        return .styledDate(date: Date(timeIntervalSince1970: Double(targetEpochS)), style: style)
    }

    /// Decodes the `nve.date_text` table row attached to `node` in `reader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NveDateTextModel? {
        guard let table = reader.table(key: NveDateTextTables.DateText.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    /// Decodes the `nve.date_text` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NveDateTextModel? {
        guard table.key == NveDateTextTables.DateText.key,
              table.words >= NveDateTextTables.DateText.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row) { reader.text($0) }
    }

    /// Decodes row `row` from a validated `nve.date_text` `TableReader`.
    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?
    ) -> NveDateTextModel? {
        guard table.key == NveDateTextTables.DateText.key,
              table.words >= NveDateTextTables.DateText.words,
              let startEpochS = table.i64(row, NveDateTextTables.DateText.startEpochS),
              let targetEpochS = table.i64(row, NveDateTextTables.DateText.targetEpochS),
              let rawMode = table.enumValue(row, NveDateTextTables.DateText.mode)
        else { return nil }
        let mode = NveDateTextTables.Values.DateTextMode(rawValue: rawMode) ?? .timer
        let fallback = table.str(row, NveDateTextTables.DateText.fallback).flatMap(resolveText) ?? ""
        return NveDateTextModel(
            startEpochS: startEpochS,
            targetEpochS: targetEpochS,
            mode: mode,
            fallback: fallback
        )
    }
}
