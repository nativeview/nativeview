import Foundation
import NveHost

/// Decoded `nve.gauge` table row (`Sendable` value model for SwiftUI & WidgetKit hosts).
public struct NveGaugeModel: Hashable, Sendable {
    public let value: Float
    public let min: Float
    public let max: Float
    public let style: NveGaugeTables.Values.GaugeStyle
    public let label: String
    public let valueText: String
    public let tint: Rgba?

    public init(
        value: Float,
        min: Float = 0,
        max: Float = 1,
        style: NveGaugeTables.Values.GaugeStyle = .circular,
        label: String = "",
        valueText: String = "",
        tint: Rgba? = nil
    ) {
        self.value = value
        self.min = min
        self.max = max
        self.style = style
        self.label = label
        self.valueText = valueText
        self.tint = tint
    }

    /// Normalizes `value` within `[min, max]` into `[0.0, 1.0]`, returning `+0.0` on non-finite
    /// inputs, `max <= min`, or `-0.0` (exact parity with `nve_gauge::Gauge::normalize`).
    public static func normalize(value: Float, min: Float, max: Float) -> Double {
        guard value.isFinite, min.isFinite, max.isFinite, max > min else { return 0.0 }
        let span = Double(max) - Double(min)
        guard span.isFinite, span > 0.0 else { return 0.0 }
        let ratio = (Double(value) - Double(min)) / span
        let clamped = Swift.min(Swift.max(ratio, 0.0), 1.0)
        return clamped == 0.0 ? 0.0 : clamped
    }

    /// Normalized progress fraction in `[0.0, 1.0]`.
    public var normalizedFraction: Double {
        Self.normalize(value: value, min: min, max: max)
    }

    /// Decodes the `nve.gauge` table row attached to `node` in `reader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NveGaugeModel? {
        guard let table = reader.table(key: NveGaugeTables.Gauge.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    /// Decodes the `nve.gauge` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NveGaugeModel? {
        guard table.key == NveGaugeTables.Gauge.key,
              table.words >= NveGaugeTables.Gauge.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row) { reader.text($0) }
    }

    /// Decodes row `row` from a validated `nve.gauge` `TableReader`.
    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?
    ) -> NveGaugeModel? {
        guard table.key == NveGaugeTables.Gauge.key,
              table.words >= NveGaugeTables.Gauge.words,
              let value = table.f32(row, NveGaugeTables.Gauge.value),
              let min = table.f32(row, NveGaugeTables.Gauge.min),
              let max = table.f32(row, NveGaugeTables.Gauge.max),
              let rawStyle = table.enumValue(row, NveGaugeTables.Gauge.style)
        else { return nil }
        let style = NveGaugeTables.Values.GaugeStyle(rawValue: rawStyle) ?? .circular
        let label = table.str(row, NveGaugeTables.Gauge.label).flatMap(resolveText) ?? ""
        let valueText = table.str(row, NveGaugeTables.Gauge.valueText).flatMap(resolveText) ?? ""
        let tint = table.color(row, NveGaugeTables.Gauge.tint)
        return NveGaugeModel(
            value: value,
            min: min,
            max: max,
            style: style,
            label: label,
            valueText: valueText,
            tint: tint
        )
    }
}
