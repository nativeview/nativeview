import Foundation
import NativeViewHost

/// Decoded `nv.slider` table row (`Sendable` value model for Apple & SwiftUI hosts).
public struct NvSliderModel: Hashable, Sendable {
    public let value: Float
    public let min: Float
    public let max: Float
    public let step: Float
    public let disabled: Bool
    public let vertical: Bool
    public let label: String
    public let tint: Rgba?

    public init(
        value: Float = 0,
        min: Float = 0,
        max: Float = 100,
        step: Float = 0,
        disabled: Bool = false,
        vertical: Bool = false,
        label: String = "",
        tint: Rgba? = nil
    ) {
        self.value = value
        self.min = min
        self.max = max
        self.step = step
        self.disabled = disabled
        self.vertical = vertical
        self.label = label
        self.tint = tint
    }

    /// Ordered finite `(lo, hi)` bounds matching Rust `normalize_slider_bounds`.
    public var normalizedBounds: (lo: Float, hi: Float) {
        Self.normalizeBounds(min: min, max: max)
    }

    /// Normalized `[0.0, 1.0]` fraction matching Rust `slider_fraction`.
    public var fraction: Float {
        Self.fraction(value: value, min: min, max: max)
    }

    /// Quantized value within `normalizedBounds` snapped to `step`.
    public var quantizedValue: Float {
        Self.quantize(value: value, min: min, max: max, step: step)
    }

    /// Quantizes `raw` against this slider's `(min, max, step)` bounds.
    public func quantize(_ raw: Float) -> Float {
        Self.quantize(value: raw, min: min, max: max, step: step)
    }

    public static func normalizeBounds(min: Float, max: Float) -> (lo: Float, hi: Float) {
        guard min.isFinite, max.isFinite else { return (0, 0) }
        let lo = Swift.min(min, max)
        let hi = Swift.max(min, max)
        return (lo == 0 ? 0 : lo, hi == 0 ? 0 : hi)
    }

    public static func quantize(value: Float, min: Float, max: Float, step: Float) -> Float {
        let (lo, hi) = normalizeBounds(min: min, max: max)
        guard value.isFinite, hi > lo else { return lo }
        let clamped = Swift.min(Swift.max(value, lo), hi)
        guard step.isFinite, step > 0, clamped < hi else { return clamped == 0 ? 0 : clamped }
        let lo64 = Double(lo)
        let hi64 = Double(hi)
        let step64 = Double(step)
        let span64 = hi64 - lo64
        guard span64.isFinite, step64 >= span64 * 1e-7 else { return clamped == 0 ? 0 : clamped }
        let steps = ((Double(clamped) - lo64) / step64).rounded()
        let snapped = Float(Swift.min(Swift.max(lo64 + steps * step64, lo64), hi64))
        return snapped == 0 ? 0 : snapped
    }

    public static func fraction(value: Float, min: Float, max: Float) -> Float {
        guard value.isFinite else { return 0 }
        let (lo, hi) = normalizeBounds(min: min, max: max)
        guard hi > lo else { return 0 }
        let lo64 = Double(lo)
        let hi64 = Double(hi)
        let span = hi64 - lo64
        let frac: Double = (span.isFinite && span > 0)
            ? (Double(value) - lo64) / span
            : (Double(value) * 0.5 - lo64 * 0.5) / (hi64 * 0.5 - lo64 * 0.5)
        let clamped = Float(Swift.min(Swift.max(frac, 0), 1))
        return clamped == 0 ? 0 : clamped
    }

    /// Single-sourced `SLIDER_POLICY` geometry and colors.
    public static var defaultLengthPx: Double { Double(NvSliderPolicy.sliderDefaultLengthPx) }
    public static var thicknessPx: Double { Double(NvSliderPolicy.sliderThicknessPx) }
    public static var railThicknessPx: Double { Double(NvSliderPolicy.sliderRailThicknessPx) }
    public static var thumbDiameterPx: Double { Double(NvSliderPolicy.sliderThumbDiameterPx) }
    public static var defaultFillColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvSliderPolicy.sliderFillRgba)) }
    public static var defaultTrackColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvSliderPolicy.sliderTrackRgba)) }
    public static var defaultThumbColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvSliderPolicy.sliderThumbRgba)) }
    public static var defaultThumbBorderColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvSliderPolicy.sliderThumbBorderRgba)) }
    public static var defaultDisabledColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvSliderPolicy.sliderDisabledRgba)) }

    /// Resolved active rail fill color, applying ``defaultDisabledColor`` when disabled and
    /// otherwise `tint ?? defaultFillColor`.
    public func effectiveFillColor(disabled: Bool? = nil) -> Rgba {
        (disabled ?? self.disabled) ? Self.defaultDisabledColor : (tint ?? Self.defaultFillColor)
    }

    /// Resolved thumb border stroke color, applying ``defaultDisabledColor`` when disabled.
    public func effectiveThumbBorderColor(disabled: Bool? = nil) -> Rgba {
        (disabled ?? self.disabled) ? Self.defaultDisabledColor : Self.defaultThumbBorderColor
    }

    /// Decodes the `nv.slider` table row attached to `node` in `reader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NvSliderModel? {
        guard let table = reader.table(key: NvSliderTables.Slider.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    /// Decodes the `nv.slider` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NvSliderModel? {
        guard table.key == NvSliderTables.Slider.key,
              table.words >= NvSliderTables.Slider.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row) { reader.text($0) }
    }

    /// Decodes row `row` from a validated `nv.slider` `TableReader`.
    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?
    ) -> NvSliderModel? {
        guard table.key == NvSliderTables.Slider.key,
              table.words >= NvSliderTables.Slider.words,
              let value = table.f32(row, NvSliderTables.Slider.value),
              let minV = table.f32(row, NvSliderTables.Slider.min),
              let maxV = table.f32(row, NvSliderTables.Slider.max),
              let step = table.f32(row, NvSliderTables.Slider.step),
              let disabled = table.bool(row, NvSliderTables.Slider.disabled),
              let vertical = table.bool(row, NvSliderTables.Slider.vertical)
        else { return nil }
        let label = table.str(row, NvSliderTables.Slider.label).flatMap(resolveText) ?? ""
        let tint = table.color(row, NvSliderTables.Slider.tint)
        return NvSliderModel(
            value: value,
            min: minV,
            max: maxV,
            step: step,
            disabled: disabled,
            vertical: vertical,
            label: label,
            tint: tint
        )
    }
}
