import Foundation
import NativeViewHost

/// Decoded `nv.stepper` table row (`Sendable` value model for Apple & SwiftUI hosts).
public struct NvStepperModel: Hashable, Sendable {
    public let value: Float
    public let min: Float
    public let max: Float
    public let step: Float
    public let wraps: Bool
    public let disabled: Bool
    public let label: String
    public let tint: Rgba?

    public init(
        value: Float = 0,
        min: Float = 0,
        max: Float = 100,
        step: Float = 1,
        wraps: Bool = false,
        disabled: Bool = false,
        label: String = "",
        tint: Rgba? = nil
    ) {
        self.value = value
        self.min = min
        self.max = max
        self.step = step
        self.wraps = wraps
        self.disabled = disabled
        self.label = label
        self.tint = tint
    }

    /// Validated finite ordered `(lo, hi)` bounds matching Rust `normalize_stepper_bounds`.
    public var normalizedBounds: (lo: Float, hi: Float) {
        Self.normalizeBounds(min: min, max: max)
    }

    /// Validated positive step size (`1.0` fallback for non-finite or non-positive values).
    public var normalizedStep: Float {
        Self.normalizeStep(step)
    }

    /// `value` clamped into `normalizedBounds` (`lo` when non-finite or empty range).
    public var clampedValue: Float {
        Self.clampValue(value, min: min, max: max)
    }

    /// `true` when decrementing is currently permitted.
    public var canDecrement: Bool {
        Self.canDecrement(current: value, min: min, max: max, wraps: wraps, disabled: disabled)
    }

    /// `true` when incrementing is currently permitted.
    public var canIncrement: Bool {
        Self.canIncrement(current: value, min: min, max: max, wraps: wraps, disabled: disabled)
    }

    /// Formatted value string for accessibility readouts.
    public var formattedValue: String {
        String(format: "%g", Double(clampedValue))
    }

    // MARK: - Stepper Math & Payload Codecs (matching Rust `nativeview-stepper`)

    public static func canonicalZero(_ v: Float) -> Float {
        v == 0 ? 0 : v
    }

    public static func encodeValue(_ v: Float) -> UInt32 {
        canonicalZero(v).bitPattern
    }

    public static func decodeValue(_ word: UInt32) -> Float? {
        let v = Float(bitPattern: word)
        return v.isFinite ? canonicalZero(v) : nil
    }

    public static func normalizeBounds(min: Float, max: Float) -> (lo: Float, hi: Float) {
        guard min.isFinite, max.isFinite else { return (0, 0) }
        return (canonicalZero(Swift.min(min, max)), canonicalZero(Swift.max(min, max)))
    }

    public static func normalizeStep(_ step: Float) -> Float {
        (step.isFinite && step > 0) ? step : 1
    }

    public static func clampValue(_ value: Float, min: Float, max: Float) -> Float {
        let (lo, hi) = normalizeBounds(min: min, max: max)
        guard value.isFinite, hi > lo else { return lo }
        return canonicalZero(Swift.min(hi, Swift.max(lo, value)))
    }

    public static func stepValue(
        current: Float,
        min: Float,
        max: Float,
        step: Float,
        wraps: Bool,
        deltaSteps: Int32
    ) -> Float? {
        guard deltaSteps != 0 else { return nil }
        let (lo, hi) = normalizeBounds(min: min, max: max)
        guard hi > lo else { return nil }
        let cur = clampValue(current, min: lo, max: hi)
        let st = normalizeStep(step)
        let lo64 = Double(lo)
        let hi64 = Double(hi)
        let cur64 = Double(cur)
        let st64 = Double(st)
        let span64 = hi64 - lo64
        let eps = Swift.min(1e-5 * Swift.max(st64, 1e-6), span64 * 0.25)

        let target: Double
        if span64.isFinite && st64 >= span64 * 1e-7 {
            let kCur = (cur64 - lo64) / st64
            let kRound = kCur.rounded()
            if abs(kCur - kRound) <= 1e-4 {
                target = lo64 + (kRound + Double(deltaSteps)) * st64
            } else {
                target = cur64 + Double(deltaSteps) * st64
            }
        } else {
            target = cur64 + Double(deltaSteps) * st64
        }

        let atHi = (hi64 - cur64) <= eps
        let atLo = (cur64 - lo64) <= eps

        let next64: Double
        if deltaSteps > 0 {
            if atHi {
                next64 = wraps ? lo64 : hi64
            } else if target >= hi64 - eps {
                next64 = hi64
            } else {
                next64 = Swift.min(hi64, Swift.max(lo64, target))
            }
        } else if atLo {
            next64 = wraps ? hi64 : lo64
        } else if target <= lo64 + eps {
            next64 = lo64
        } else {
            next64 = Swift.min(hi64, Swift.max(lo64, target))
        }

        let next = canonicalZero(Float(next64))
        return next == cur ? nil : next
    }

    public static func canDecrement(current: Float, min: Float, max: Float, wraps: Bool, disabled: Bool) -> Bool {
        guard !disabled else { return false }
        let (lo, hi) = normalizeBounds(min: min, max: max)
        guard hi > lo else { return false }
        return wraps || clampValue(current, min: lo, max: hi) > lo
    }

    public static func canIncrement(current: Float, min: Float, max: Float, wraps: Bool, disabled: Bool) -> Bool {
        guard !disabled else { return false }
        let (lo, hi) = normalizeBounds(min: min, max: max)
        guard hi > lo else { return false }
        return wraps || clampValue(current, min: lo, max: hi) < hi
    }

    // MARK: - Policy Geometry & Light/Dark Colors (single-sourced from `STEPPER_POLICY`)

    public static var defaultWidthPx: Double { Double(NvStepperPolicy.stepperDefaultWidthPx) }
    public static var defaultHeightPx: Double { Double(NvStepperPolicy.stepperDefaultHeightPx) }
    public static var minWidthPx: Double { Double(NvStepperPolicy.stepperMinWidthPx) }
    public static var cornerRadiusPx: Double { Double(NvStepperPolicy.stepperCornerRadiusPx) }
    public static var borderWidthPx: Double { Double(NvStepperPolicy.stepperBorderWidthPx) }
    public static var disabledAlpha: Double { Double(NvStepperPolicy.stepperDisabledAlphaPct) / 100.0 }

    public static func defaultSurfaceColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvStepperPolicy.stepperSurfaceRgba[dark ? 1 : 0]))
    }

    public static func defaultBorderColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvStepperPolicy.stepperBorderRgba[dark ? 1 : 0]))
    }

    public static func defaultDividerColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvStepperPolicy.stepperDividerRgba[dark ? 1 : 0]))
    }

    public static func defaultGlyphColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvStepperPolicy.stepperGlyphRgba[dark ? 1 : 0]))
    }

    public static func defaultAccentColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvStepperPolicy.stepperAccentRgba[dark ? 1 : 0]))
    }

    // MARK: - Table Decoding

    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NvStepperModel? {
        guard let table = reader.table(key: NvStepperTables.Stepper.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NvStepperModel? {
        guard table.key == NvStepperTables.Stepper.key,
              table.words >= NvStepperTables.Stepper.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row) { reader.text($0) }
    }

    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?
    ) -> NvStepperModel? {
        guard table.key == NvStepperTables.Stepper.key,
              table.words >= NvStepperTables.Stepper.words,
              let value = table.f32(row, NvStepperTables.Stepper.value),
              let minV = table.f32(row, NvStepperTables.Stepper.min),
              let maxV = table.f32(row, NvStepperTables.Stepper.max),
              let step = table.f32(row, NvStepperTables.Stepper.step),
              let wraps = table.bool(row, NvStepperTables.Stepper.wraps),
              let disabled = table.bool(row, NvStepperTables.Stepper.disabled)
        else { return nil }
        let label = table.str(row, NvStepperTables.Stepper.label).flatMap(resolveText) ?? ""
        let tint = table.color(row, NvStepperTables.Stepper.tint)
        return NvStepperModel(
            value: value,
            min: minV,
            max: maxV,
            step: step,
            wraps: wraps,
            disabled: disabled,
            label: label,
            tint: tint
        )
    }
}
