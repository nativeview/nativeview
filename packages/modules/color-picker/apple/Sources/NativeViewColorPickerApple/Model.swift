import CoreGraphics
import Foundation
import NativeViewHost

/// Decoded `nv.color_picker` table row (`Sendable` value model for Apple & SwiftUI hosts).
public struct NvColorPickerModel: Hashable, Sendable {
    public let value: Rgba
    public let supportsAlpha: Bool
    public let disabled: Bool
    public let label: String
    public let tint: Rgba?

    public init(
        value: Rgba = Rgba(r: 0, g: 0, b: 0, a: 255),
        supportsAlpha: Bool = false,
        disabled: Bool = false,
        label: String = "",
        tint: Rgba? = nil
    ) {
        self.value = value
        self.supportsAlpha = supportsAlpha
        self.disabled = disabled
        self.label = label
        self.tint = tint
    }

    /// `value` with alpha forced to `0xFF` whenever `supportsAlpha == false`.
    public var normalizedValue: Rgba {
        Self.normalizeAlpha(value, supportsAlpha: supportsAlpha)
    }

    /// Canonical lowercase hex readout (`#rrggbb` when `!supportsAlpha`, `#rrggbbaa` when `supportsAlpha`).
    public var hexString: String {
        Self.formatHex(normalizedValue, includeAlpha: supportsAlpha)
    }

    /// Exact sRGB `CGColor` matching `normalizedValue`.
    public var srgbCGColor: CGColor {
        Self.makeSrgbCGColor(normalizedValue)
    }

    // MARK: - Color Space & Hex Helpers

    public static func normalizeAlpha(_ rgba: Rgba, supportsAlpha: Bool) -> Rgba {
        supportsAlpha ? rgba : Rgba(r: rgba.r, g: rgba.g, b: rgba.b, a: 0xFF)
    }

    public static func formatHex(_ rgba: Rgba, includeAlpha: Bool) -> String {
        if includeAlpha {
            return String(format: "#%02x%02x%02x%02x", rgba.r, rgba.g, rgba.b, rgba.a)
        }
        return String(format: "#%02x%02x%02x", rgba.r, rgba.g, rgba.b)
    }

    public static func parseHexColor(_ raw: String) -> Rgba? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.first == "#" else { return nil }
        let hex = Array(trimmed.dropFirst().utf8)
        func nibble(_ b: UInt8) -> UInt8? {
            switch b {
            case UInt8(ascii: "0")...UInt8(ascii: "9"): b - UInt8(ascii: "0")
            case UInt8(ascii: "a")...UInt8(ascii: "f"): b - UInt8(ascii: "a") + 10
            case UInt8(ascii: "A")...UInt8(ascii: "F"): b - UInt8(ascii: "A") + 10
            default: nil
            }
        }
        func byte(_ hi: UInt8, _ lo: UInt8) -> UInt8? {
            guard let h = nibble(hi), let l = nibble(lo) else { return nil }
            return (h << 4) | l
        }
        switch hex.count {
        case 3:
            guard let r = nibble(hex[0]), let g = nibble(hex[1]), let b = nibble(hex[2]) else { return nil }
            return Rgba(r: r * 17, g: g * 17, b: b * 17, a: 255)
        case 4:
            guard let r = nibble(hex[0]), let g = nibble(hex[1]), let b = nibble(hex[2]), let a = nibble(hex[3]) else { return nil }
            return Rgba(r: r * 17, g: g * 17, b: b * 17, a: a * 17)
        case 6:
            guard let r = byte(hex[0], hex[1]), let g = byte(hex[2], hex[3]), let b = byte(hex[4], hex[5]) else { return nil }
            return Rgba(r: r, g: g, b: b, a: 255)
        case 8:
            guard let r = byte(hex[0], hex[1]), let g = byte(hex[2], hex[3]), let b = byte(hex[4], hex[5]), let a = byte(hex[6], hex[7]) else { return nil }
            return Rgba(r: r, g: g, b: b, a: a)
        default:
            return nil
        }
    }

    private static let srgbSpace: CGColorSpace = CGColorSpace(name: CGColorSpace.sRGB)!

    /// Creates an sRGB `CGColor` from packed `Rgba`.
    public static func makeSrgbCGColor(_ rgba: Rgba) -> CGColor {
        let comps: [CGFloat] = [
            CGFloat(rgba.r) / 255.0,
            CGFloat(rgba.g) / 255.0,
            CGFloat(rgba.b) / 255.0,
            CGFloat(rgba.a) / 255.0,
        ]
        return CGColor(colorSpace: srgbSpace, components: comps)
            ?? CGColor(srgbRed: comps[0], green: comps[1], blue: comps[2], alpha: comps[3])
    }

    /// Converts any `CGColor` (Display-P3, Extended sRGB, Grayscale, CMYK, etc.) accurately into
    /// packed sRGB `Rgba`, clamping alpha to `0xFF` when `!supportsAlpha`.
    public static func srgbRgba(from cgColor: CGColor, supportsAlpha: Bool) -> Rgba? {
        func toU8(_ c: CGFloat) -> UInt8 {
            guard c.isFinite else { return 0 }
            let clamped = min(1.0, max(0.0, c))
            return UInt8((clamped * 255.0).rounded())
        }
        let converted = cgColor.converted(to: srgbSpace, intent: .defaultIntent, options: nil) ?? cgColor
        guard let comps = converted.components else { return nil }
        if comps.count >= 4 {
            let a = supportsAlpha ? toU8(comps[3]) : 0xFF
            return Rgba(r: toU8(comps[0]), g: toU8(comps[1]), b: toU8(comps[2]), a: a)
        } else if comps.count == 2 {
            let v = toU8(comps[0])
            let a = supportsAlpha ? toU8(comps[1]) : 0xFF
            return Rgba(r: v, g: v, b: v, a: a)
        }
        return nil
    }

    // MARK: - Policy Geometry & Colors

    public static var defaultWidthPx: Double { Double(NvColorPickerPolicy.colorPickerDefaultWidthPx) }
    public static var defaultHeightPx: Double { Double(NvColorPickerPolicy.colorPickerDefaultHeightPx) }
    public static var cornerRadiusPx: Double { Double(NvColorPickerPolicy.colorPickerCornerRadiusPx) }
    public static var borderWidthPx: Double { Double(NvColorPickerPolicy.colorPickerBorderWidthPx) }
    public static var checkerSizePx: Double { Double(NvColorPickerPolicy.colorPickerCheckerSizePx) }

    public static func defaultBorderColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvColorPickerPolicy.colorPickerBorderRgba[dark ? 1 : 0]))
    }

    public static func defaultSurfaceColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvColorPickerPolicy.colorPickerSurfaceRgba[dark ? 1 : 0]))
    }

    public static func defaultTextColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvColorPickerPolicy.colorPickerTextRgba[dark ? 1 : 0]))
    }

    public static func defaultCheckerLightColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvColorPickerPolicy.colorPickerCheckerLightRgba[dark ? 1 : 0]))
    }

    public static func defaultCheckerDarkColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvColorPickerPolicy.colorPickerCheckerDarkRgba[dark ? 1 : 0]))
    }

    public static var disabledAlpha: Double {
        Double(NvColorPickerPolicy.colorPickerDisabledAlphaPct) / 100.0
    }

    // MARK: - Table Decoding

    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NvColorPickerModel? {
        guard let table = reader.table(key: NvColorPickerTables.ColorPicker.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NvColorPickerModel? {
        guard table.key == NvColorPickerTables.ColorPicker.key,
              table.words >= NvColorPickerTables.ColorPicker.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row) { reader.text($0) }
    }

    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?
    ) -> NvColorPickerModel? {
        guard table.key == NvColorPickerTables.ColorPicker.key,
              table.words >= NvColorPickerTables.ColorPicker.words,
              let value = table.color(row, NvColorPickerTables.ColorPicker.value),
              let supportsAlpha = table.bool(row, NvColorPickerTables.ColorPicker.supportsAlpha),
              let disabled = table.bool(row, NvColorPickerTables.ColorPicker.disabled)
        else { return nil }
        let label = table.str(row, NvColorPickerTables.ColorPicker.label).flatMap(resolveText) ?? ""
        let tint = table.color(row, NvColorPickerTables.ColorPicker.tint)
        return NvColorPickerModel(
            value: value,
            supportsAlpha: supportsAlpha,
            disabled: disabled,
            label: label,
            tint: tint
        )
    }
}
