import CoreGraphics
import Foundation
import NativeViewHost

/// Packed `RGBA8888` (`r | g<<8 | b<<16 | a<<24`) as a `CGColor`-ready tuple; `nil` when transparent.
public struct NvColor: Equatable, Sendable {
    public let red: Double, green: Double, blue: Double, alpha: Double

    public init?(_ rgba: Rgba?) {
        guard let rgba, rgba.a > 0 else { return nil }
        red = Double(rgba.r) / 255
        green = Double(rgba.g) / 255
        blue = Double(rgba.b) / 255
        alpha = Double(rgba.a) / 255
    }

    /// Packed `RGBA8888` (`r | g<<8 | b<<16 | a<<24`) matching `Rgba.packed`.
    public var packed: UInt32 {
        let r = UInt32(max(0, min(255, Int((red * 255).rounded()))))
        let g = UInt32(max(0, min(255, Int((green * 255).rounded()))))
        let b = UInt32(max(0, min(255, Int((blue * 255).rounded()))))
        let a = UInt32(max(0, min(255, Int((alpha * 255).rounded()))))
        return r | (g << 8) | (b << 16) | (a << 24)
    }
}

/// Inherited text style resolved from `nv.typography` rows along the parent chain.
public struct NvTextStyle: Equatable, Sendable {
    public var color: NvColor?
    public var fontSize: CGFloat
    public var fontWeight: UInt16
    public var italic: Bool
    public var align: NvTextAlign
    public var maxLines: Int
    public var decoration: UInt32
    public var decorationStyle: NvTextDecorationStyle
    public var decorationLine: NvTextDecorationLine
    public var fontFamily: String
    public var letterSpacing: CGFloat
    public var lineHeight: LengthValue
    public var whiteSpace: NvWhiteSpace
    public var wordBreak: NvWordBreak
    public var overflowWrap: NvOverflowWrap
    public var textTransform: NvTextTransform
    public var userSelect: NvUserSelect
    public var fontVariations: UInt32
    public var fontFeatures: UInt32

    public init(
        color: NvColor?,
        fontSize: CGFloat,
        fontWeight: UInt16,
        italic: Bool,
        align: NvTextAlign,
        maxLines: Int,
        decoration: UInt32,
        decorationStyle: NvTextDecorationStyle = .solid,
        decorationLine: NvTextDecorationLine = NvTextDecorationLine(),
        fontFamily: String = "",
        letterSpacing: CGFloat = 0,
        lineHeight: LengthValue = LengthValue(unit: .auto, value: 0),
        whiteSpace: NvWhiteSpace = .normal,
        wordBreak: NvWordBreak = .normal,
        overflowWrap: NvOverflowWrap = .normal,
        textTransform: NvTextTransform = .none_,
        userSelect: NvUserSelect = .auto,
        fontVariations: UInt32 = 0,
        fontFeatures: UInt32 = 0
    ) {
        self.color = color
        self.fontSize = fontSize
        self.fontWeight = fontWeight
        self.italic = italic
        self.align = align
        self.maxLines = maxLines
        self.decoration = decoration
        self.decorationStyle = decorationStyle
        self.decorationLine = decorationLine
        self.fontFamily = fontFamily
        self.letterSpacing = letterSpacing
        self.lineHeight = lineHeight
        self.whiteSpace = whiteSpace
        self.wordBreak = wordBreak
        self.overflowWrap = overflowWrap
        self.textTransform = textTransform
        self.userSelect = userSelect
        self.fontVariations = fontVariations
        self.fontFeatures = fontFeatures
    }

    /// Applies `textTransform` to fallback text rendered outside compiled `ParagraphSlabs`.
    public func applyTextTransform(_ text: String) -> String {
        guard !text.isEmpty else { return text }
        switch textTransform {
        case .none_: return text
        case .uppercase: return text.uppercased()
        case .lowercase: return text.lowercased()
        case .capitalize:
            var out = String()
            out.reserveCapacity(text.utf8.count)
            var atWordStart = true
            for scalar in text.unicodeScalars {
                if CharacterSet.alphanumerics.contains(scalar) {
                    if atWordStart {
                        out.append(String(scalar).uppercased())
                        atWordStart = false
                    } else {
                        out.unicodeScalars.append(scalar)
                    }
                } else {
                    out.unicodeScalars.append(scalar)
                    if scalar != "'" && scalar != "\u{2019}" { atWordStart = true }
                }
            }
            return out
        }
    }
}

// MARK: - Inherited Typography Resolution

extension NvRuntimeTables {
    /// Resolves only the inherited `Typography.color` for node `i`, avoiding full `textStyle` resolution.
    public func textColor(_ i: Int) -> NvColor? {
        if let typography, let r = scene.inheritedRow(typography, forNode: i, field: NvTables.Typography.color) {
            return NvColor(typography.color(r, NvTables.Typography.color))
        }
        return NvColor(Rgba(packed: NvTables.Typography.color.decodeBits(from: NvTables.Typography.defaults) ?? 0))
    }

    /// Resolves every typography field from the nearest ancestor that sets a valid value explicitly.
    public func textStyle(_ i: Int) -> NvTextStyle {
        let defaults = NvTables.Typography.defaults
        let fallback = { (f: FieldSpec) in f.decodeBits(from: defaults) ?? 0 }
        var style = NvTextStyle(
            color: NvColor(Rgba(packed: fallback(NvTables.Typography.color))),
            fontSize: CGFloat(Float(bitPattern: fallback(NvTables.Typography.fontSize))),
            fontWeight: UInt16(truncatingIfNeeded: fallback(NvTables.Typography.fontWeight)),
            italic: false, align: .start, maxLines: 0, decoration: 0)
        guard let typography else { return style }
        var resolved: UInt32 = 0
        var decoThickness = LengthValue(unit: .auto, value: 0)
        var underlineOffset = LengthValue(unit: .auto, value: 0)
        var current = i
        var depth = 0
        while scene.isLive(current), depth < scene.nodeCapacity {
            if let r = scene.tableRow(typography, forNode: current) {
                let fresh = typography.explicitMask(r) & ~resolved
                if fresh != 0 {
                    func take(_ f: FieldSpec, _ apply: () -> Bool) {
                        guard fresh & f.explicitMask != 0, apply() else { return }
                        resolved |= f.explicitMask
                    }
                    func set(_ f: FieldSpec, _ apply: () -> Void) {
                        guard fresh & f.explicitMask != 0 else { return }
                        apply(); resolved |= f.explicitMask
                    }
                    func takeEnum<E: RawRepresentable>(_ f: FieldSpec, _ d: E, _ apply: (E) -> Void) where E.RawValue == UInt32 {
                        set(f) { apply(E(rawValue: typography.enumValue(r, f) ?? 0) ?? d) }
                    }
                    set(NvTables.Typography.color) { style.color = NvColor(typography.color(r, NvTables.Typography.color)) }
                    take(NvTables.Typography.fontSize) {
                        guard let s = typography.f32(r, NvTables.Typography.fontSize), s.isFinite, s > 0 else { return false }
                        style.fontSize = CGFloat(s); return true
                    }
                    take(NvTables.Typography.lineHeight) {
                        guard let lh = typography.length(r, NvTables.Typography.lineHeight) else { return false }
                        if lh.unit == .auto { style.lineHeight = LengthValue(unit: .auto, value: 0); return true }
                        guard lh.value.isFinite, lh.value >= 0 else { return false }
                        style.lineHeight = lh; return true
                    }
                    take(NvTables.Typography.letterSpacing) {
                        guard let ls = typography.f32(r, NvTables.Typography.letterSpacing), ls.isFinite else { return false }
                        style.letterSpacing = CGFloat(ls); return true
                    }
                    set(NvTables.Typography.fontFamily) { style.fontFamily = textRes(typography.u32(r, NvTables.Typography.fontFamily) ?? 0) }
                    set(NvTables.Typography.fontWeight) { style.fontWeight = UInt16(truncatingIfNeeded: typography.u32(r, NvTables.Typography.fontWeight) ?? 400) }
                    set(NvTables.Typography.fontStyle) { style.italic = (typography.enumValue(r, NvTables.Typography.fontStyle) ?? 0) != NvFontStyle.normal.rawValue }
                    takeEnum(NvTables.Typography.whiteSpace, .normal) { style.whiteSpace = $0 }
                    takeEnum(NvTables.Typography.wordBreak, .normal) { style.wordBreak = $0 }
                    takeEnum(NvTables.Typography.overflowWrap, .normal) { style.overflowWrap = $0 }
                    takeEnum(NvTables.Typography.textTransform, .none_) { style.textTransform = $0 }
                    takeEnum(NvTables.Typography.textAlign, .start) { style.align = $0 }
                    set(NvTables.Typography.maxLines) { style.maxLines = Int(typography.u32(r, NvTables.Typography.maxLines) ?? 0) }
                    set(NvTables.Typography.textDecoration) { style.decoration = typography.u32(r, NvTables.Typography.textDecoration) ?? 0 }
                    takeEnum(NvTables.Typography.textDecorationStyle, .solid) { style.decorationStyle = $0 }
                    set(NvTables.Typography.textDecorationColor) {
                        style.decorationLine.color = typography.color(r, NvTables.Typography.textDecorationColor)?.packed
                    }
                    set(NvTables.Typography.textDecorationThickness) {
                        decoThickness = typography.length(r, NvTables.Typography.textDecorationThickness) ?? LengthValue(unit: .auto, value: 0)
                    }
                    set(NvTables.Typography.textUnderlineOffset) {
                        underlineOffset = typography.length(r, NvTables.Typography.textUnderlineOffset) ?? LengthValue(unit: .auto, value: 0)
                    }
                    takeEnum(NvTables.Typography.userSelect, .auto) { style.userSelect = $0 }
                    set(NvTables.Typography.fontVariations) { style.fontVariations = typography.u32(r, NvTables.Typography.fontVariations) ?? 0 }
                    set(NvTables.Typography.fontFeatures) { style.fontFeatures = typography.u32(r, NvTables.Typography.fontFeatures) ?? 0 }
                }
            }
            guard let parent = scene.row(current)?.parentId, let next = scene.index(of: parent), next != current else {
                break
            }
            current = next
            depth += 1
        }
        func resolveDecoLength(_ l: LengthValue, nonNegative: Bool) -> Float? {
            let pts: Float
            switch l.unit {
            case .points: pts = l.value
            case .percent: pts = l.value * Float(style.fontSize) / 100
            default: return nil
            }
            guard pts.isFinite, (!nonNegative || pts >= 0) else { return nil }
            return pts
        }
        style.decorationLine.thickness = resolveDecoLength(decoThickness, nonNegative: true)
        style.decorationLine.underlineOffset = resolveDecoLength(underlineOffset, nonNegative: false)
        return style
    }
}
