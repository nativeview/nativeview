import Foundation
import NveHost

/// Decoded `nve.progress` table row (`Sendable` value model for SwiftUI & WidgetKit hosts).
public struct NveProgressModel: Hashable, Sendable {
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

    /// `true` when driven by an active `[timerStartEpochS, timerEndEpochS]` interval and not indeterminate.
    public var hasTimerInterval: Bool {
        !indeterminate && timerEndEpochS > timerStartEpochS
    }

    /// Validated `ClosedRange<Date>` when `hasTimerInterval` is `true` and the two endpoints remain
    /// strictly ordered in `Date` precision (`start < end`).
    public var timerInterval: ClosedRange<Date>? {
        guard hasTimerInterval else { return nil }
        let start = Date(timeIntervalSince1970: Double(timerStartEpochS))
        let end = Date(timeIntervalSince1970: Double(timerEndEpochS))
        guard start < end else { return nil }
        return start...end
    }

    /// Evaluates the resolved progress fraction in `[0.0, 1.0]` at `nowEpochS`, or `nil` when
    /// indeterminate (exact parity with `nve_progress::Progress::compute_fraction`).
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

    /// Decodes the `nve.progress` table row attached to `node` in `reader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NveProgressModel? {
        guard let table = reader.table(key: NveModuleTables.Progress.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    /// Decodes the `nve.progress` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NveProgressModel? {
        guard table.key == NveModuleTables.Progress.key,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row)
    }

    /// Decodes row `row` from a validated `nve.progress` `TableReader`.
    public static func decode(table: TableReader, row: Int) -> NveProgressModel? {
        guard table.key == NveModuleTables.Progress.key,
              let value = table.f32(row, NveModuleTables.Progress.value),
              let total = table.f32(row, NveModuleTables.Progress.total),
              let indeterminate = table.bool(row, NveModuleTables.Progress.indeterminate),
              let countsDown = table.bool(row, NveModuleTables.Progress.countsDown),
              let timerStart = table.i64(row, NveModuleTables.Progress.timerStartS),
              let timerEnd = table.i64(row, NveModuleTables.Progress.timerEndS)
        else { return nil }
        let tint = table.color(row, NveModuleTables.Progress.tint)
        return NveProgressModel(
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
