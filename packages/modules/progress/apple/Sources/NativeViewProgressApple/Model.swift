import Foundation
import NativeViewHost

/// Decoded `nv.progress` table row (`Sendable` value model for SwiftUI & WidgetKit hosts).
public struct NvProgressModel: Hashable, Sendable {
    /// Earliest Unix epoch second safely representable in ICU/Foundation `Date` (`0001-01-01T00:00:00Z`).
    public static let minRepresentableEpochS: Int64 = -62_135_596_800
    /// Latest Unix epoch second safely representable in ICU/Foundation `Date` (`9999-12-31T23:59:59Z`).
    public static let maxRepresentableEpochS: Int64 = 253_402_300_799
    /// Default standalone linear progress bar width in logical points (from `PROGRESS_POLICY`).
    public static let defaultWidthPx: Double = Double(NvProgressPolicy.progressDefaultWidthPx)
    /// Default standalone linear progress bar height in logical points (from `PROGRESS_POLICY`).
    public static let defaultHeightPx: Double = Double(NvProgressPolicy.progressDefaultHeightPx)

    public let value: Float
    public let total: Float
    public let indeterminate: Bool
    public let countsDown: Bool
    public let timerStartEpochS: Int64
    public let timerEndEpochS: Int64
    public let tint: Rgba?

    public init(
        value: Float = 0,
        total: Float = 1,
        indeterminate: Bool = false,
        countsDown: Bool = false,
        timerStartEpochS: Int64 = 0,
        timerEndEpochS: Int64 = 0,
        tint: Rgba? = nil
    ) {
        self.value = value
        self.total = total
        self.indeterminate = indeterminate
        self.countsDown = countsDown
        self.timerStartEpochS = timerStartEpochS
        self.timerEndEpochS = timerEndEpochS
        self.tint = tint
    }

    /// `true` when `epochS` lies within the safe Foundation/ICU calendar range (`0001`..`9999`).
    public static func isRepresentableEpoch(_ epochS: Int64) -> Bool {
        epochS >= minRepresentableEpochS && epochS <= maxRepresentableEpochS
    }

    /// `true` when driven by an active `[timerStartEpochS, timerEndEpochS]` interval and not indeterminate.
    public var hasTimerInterval: Bool {
        !indeterminate && timerEndEpochS > timerStartEpochS
    }

    /// Validated `ClosedRange<Date>` when `hasTimerInterval` is `true`, both endpoints lie within
    /// the safe ICU/Foundation representable range (`0001`..`9999`), and `start < end` in `Date` precision.
    public var timerInterval: ClosedRange<Date>? {
        guard hasTimerInterval,
              Self.isRepresentableEpoch(timerStartEpochS),
              Self.isRepresentableEpoch(timerEndEpochS)
        else { return nil }
        let start = Date(timeIntervalSince1970: Double(timerStartEpochS))
        let end = Date(timeIntervalSince1970: Double(timerEndEpochS))
        guard start < end else { return nil }
        return start...end
    }

    /// Evaluates the resolved progress fraction in `[0.0, 1.0]` at `nowEpochS`, or `nil` when
    /// indeterminate (exact parity with `nativeview_progress::Progress::compute_fraction`).
    public func fraction(at nowEpochS: Int64) -> Double? {
        if indeterminate {
            return nil
        }
        let frac: Double
        if timerEndEpochS > timerStartEpochS {
            let span = UInt64(bitPattern: timerEndEpochS) &- UInt64(bitPattern: timerStartEpochS)
            let elapsed: UInt64
            if nowEpochS <= timerStartEpochS {
                elapsed = 0
            } else if nowEpochS >= timerEndEpochS {
                elapsed = span
            } else {
                elapsed = UInt64(bitPattern: nowEpochS) &- UInt64(bitPattern: timerStartEpochS)
            }
            frac = Double(elapsed) / Double(span)
        } else {
            guard value.isFinite, total.isFinite, total > 0 else {
                return 0.0
            }
            frac = Swift.min(Swift.max(Double(value) / Double(total), 0.0), 1.0)
        }
        let resolved = countsDown ? (1.0 - frac) : frac
        return resolved == 0.0 ? 0.0 : resolved
    }

    /// Safe `(value, total)` pair for determinate SwiftUI `ProgressView(value:total:)`.
    /// Always satisfies `total > 0` and `0 <= value <= total` with no `-0.0` or non-finite values.
    public var safeDeterminateValues: (value: Double, total: Double) {
        guard !indeterminate, value.isFinite, total.isFinite, total > 0 else {
            return (0.0, 1.0)
        }
        if countsDown {
            let frac = Swift.min(Swift.max(Double(value) / Double(total), 0.0), 1.0)
            let remaining = 1.0 - frac
            return (remaining == 0.0 ? 0.0 : remaining, 1.0)
        }
        let safeTotal = Double(total)
        let clamped = Swift.min(Swift.max(Double(value), 0.0), safeTotal)
        return (clamped == 0.0 ? 0.0 : clamped, safeTotal)
    }

    /// Decodes the `nv.progress` table row attached to `node` in `reader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NvProgressModel? {
        guard let table = reader.table(key: NvProgressTables.Progress.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    /// Decodes the `nv.progress` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NvProgressModel? {
        guard table.key == NvProgressTables.Progress.key,
              table.words >= NvProgressTables.Progress.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row)
    }

    /// Decodes row `row` from a validated `nv.progress` `TableReader`.
    public static func decode(table: TableReader, row: Int) -> NvProgressModel? {
        guard table.key == NvProgressTables.Progress.key,
              table.words >= NvProgressTables.Progress.words,
              let value = table.f32(row, NvProgressTables.Progress.value),
              let total = table.f32(row, NvProgressTables.Progress.total),
              let indeterminate = table.bool(row, NvProgressTables.Progress.indeterminate),
              let countsDown = table.bool(row, NvProgressTables.Progress.countsDown),
              let timerStart = table.i64(row, NvProgressTables.Progress.timerStartS),
              let timerEnd = table.i64(row, NvProgressTables.Progress.timerEndS)
        else { return nil }
        let tint = table.color(row, NvProgressTables.Progress.tint)
        return NvProgressModel(
            value: value,
            total: total,
            indeterminate: indeterminate,
            countsDown: countsDown,
            timerStartEpochS: timerStart,
            timerEndEpochS: timerEnd,
            tint: tint
        )
    }
}
