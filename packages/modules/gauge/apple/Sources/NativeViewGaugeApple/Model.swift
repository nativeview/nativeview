import Foundation
import NativeViewHost

/// Decoded `nv.gauge` table row (`Sendable` value model for SwiftUI & WidgetKit hosts).
public struct NvGaugeModel: Hashable, Sendable {
    public let value: Float
    public let min: Float
    public let max: Float
    public let style: NvGaugeTables.Values.GaugeStyle
    public let label: String
    public let valueText: String
    public let tint: Rgba?

    public init(
        value: Float,
        min: Float = 0,
        max: Float = 1,
        style: NvGaugeTables.Values.GaugeStyle = .circular,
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

    /// Creates a model from a generated `NvGaugeTables.Gauge.Row` and resolved label/value strings.
    public init(
        row: NvGaugeTables.Gauge.Row,
        label: String = "",
        valueText: String = ""
    ) {
        self.init(
            value: row.value,
            min: row.min,
            max: row.max,
            style: NvGaugeTables.Values.GaugeStyle(rawValue: row.style) ?? .circular,
            label: label,
            valueText: valueText,
            tint: row.tint
        )
    }

    /// Normalizes `value` within `[min, max]` into `[0.0, 1.0]`, returning `+0.0` on non-finite
    /// inputs, `max <= min`, or `-0.0` (exact parity with `nativeview_gauge::Gauge::normalize`).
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

    /// Decodes the `nv.gauge` table row attached to `node` in `reader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NvGaugeModel? {
        guard let table = reader.table(key: NvGaugeTables.Gauge.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    /// Decodes the `nv.gauge` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NvGaugeModel? {
        guard table.key == NvGaugeTables.Gauge.key,
              table.words >= NvGaugeTables.Gauge.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row) { reader.text($0) }
    }

    /// Decodes row `row` from a validated `nv.gauge` `TableReader` via generated `NvGaugeTables.Gauge.Row.decode`.
    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?
    ) -> NvGaugeModel? {
        guard table.key == NvGaugeTables.Gauge.key,
              table.words >= NvGaugeTables.Gauge.words,
              row >= 0, row < table.rowCount
        else { return nil }
        let decoded = NvGaugeTables.Gauge.Row.decode(table: table, row: row)
        let label = resolveText(decoded.label) ?? ""
        let valueText = resolveText(decoded.valueText) ?? ""
        return NvGaugeModel(row: decoded, label: label, valueText: valueText)
    }
}
