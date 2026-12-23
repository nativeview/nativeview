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
        let fallback = NvColor(Rgba(packed: NvTables.Typography.color.decodeBits(from: NvTables.Typography.defaults) ?? 0))
        guard let typography else { return fallback }
        let mask = NvTables.Typography.color.explicitMask
        var current = i
        var depth = 0
        while scene.isLive(current), depth < scene.nodeCapacity {
            if let r = scene.tableRow(typography, forNode: current),
               (typography.explicitMask(r) & mask) != 0 {
                return NvColor(typography.color(r, NvTables.Typography.color))
            }
            guard let parent = scene.row(current)?.parentId, let next = scene.index(of: parent), next != current else {
                break
            }
            current = next
            depth += 1
        }
        return fallback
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
        var current = i
        var depth = 0
        while scene.isLive(current), depth < scene.nodeCapacity {
            if let r = scene.tableRow(typography, forNode: current) {
                let fresh = typography.explicitMask(r) & ~resolved
                if fresh != 0 {
                    func take(_ field: FieldSpec, _ apply: () -> Bool) {
                        guard fresh & field.explicitMask != 0 else { return }
                        if apply() { resolved |= field.explicitMask }
                    }
                    take(NvTables.Typography.color) {
                        style.color = NvColor(typography.color(r, NvTables.Typography.color))
                        return true
                    }
                    take(NvTables.Typography.fontSize) {
                        guard let s = typography.f32(r, NvTables.Typography.fontSize), s.isFinite, s > 0 else { return false }
                        style.fontSize = CGFloat(s)
                        return true
                    }
                    take(NvTables.Typography.lineHeight) {
                        guard let lh = typography.length(r, NvTables.Typography.lineHeight) else { return false }
                        if lh.unit == .auto {
                            style.lineHeight = LengthValue(unit: .auto, value: 0)
                            return true
                        }
                        guard lh.value.isFinite, lh.value >= 0 else { return false }
                        style.lineHeight = lh
                        return true
                    }
                    take(NvTables.Typography.letterSpacing) {
                        guard let ls = typography.f32(r, NvTables.Typography.letterSpacing), ls.isFinite else { return false }
                        style.letterSpacing = CGFloat(ls)
                        return true
                    }
                    take(NvTables.Typography.fontFamily) {
                        let id = typography.u32(r, NvTables.Typography.fontFamily) ?? 0
                        style.fontFamily = textRes(id)
                        return true
                    }
                    take(NvTables.Typography.fontWeight) {
                        style.fontWeight = UInt16(truncatingIfNeeded: typography.u32(r, NvTables.Typography.fontWeight) ?? 400)
                        return true
                    }
                    take(NvTables.Typography.fontStyle) {
                        style.italic = (typography.enumValue(r, NvTables.Typography.fontStyle) ?? 0) != NvFontStyle.normal.rawValue
                        return true
                    }
                    take(NvTables.Typography.whiteSpace) {
                        style.whiteSpace = NvWhiteSpace(rawValue: typography.enumValue(r, NvTables.Typography.whiteSpace) ?? 0) ?? .normal
                        return true
                    }
                    take(NvTables.Typography.wordBreak) {
                        style.wordBreak = NvWordBreak(rawValue: typography.enumValue(r, NvTables.Typography.wordBreak) ?? 0) ?? .normal
                        return true
                    }
                    take(NvTables.Typography.overflowWrap) {
                        style.overflowWrap = NvOverflowWrap(rawValue: typography.enumValue(r, NvTables.Typography.overflowWrap) ?? 0) ?? .normal
                        return true
                    }
                    take(NvTables.Typography.textTransform) {
                        style.textTransform = NvTextTransform(rawValue: typography.enumValue(r, NvTables.Typography.textTransform) ?? 0) ?? .none_
                        return true
                    }
                    take(NvTables.Typography.textAlign) {
                        style.align = NvTextAlign(rawValue: typography.enumValue(r, NvTables.Typography.textAlign) ?? 0) ?? .start
                        return true
                    }
                    take(NvTables.Typography.maxLines) {
                        style.maxLines = Int(typography.u32(r, NvTables.Typography.maxLines) ?? 0)
                        return true
                    }
                    take(NvTables.Typography.textDecoration) {
                        style.decoration = typography.u32(r, NvTables.Typography.textDecoration) ?? 0
                        return true
                    }
                    take(NvTables.Typography.textDecorationStyle) {
                        style.decorationStyle = NvTextDecorationStyle(rawValue: typography.enumValue(r, NvTables.Typography.textDecorationStyle) ?? 0) ?? .solid
                        return true
                    }
                    take(NvTables.Typography.userSelect) {
                        style.userSelect = NvUserSelect(rawValue: typography.enumValue(r, NvTables.Typography.userSelect) ?? 0) ?? .auto
                        return true
                    }
                    take(NvTables.Typography.fontVariations) {
                        style.fontVariations = typography.u32(r, NvTables.Typography.fontVariations) ?? 0
                        return true
                    }
                    take(NvTables.Typography.fontFeatures) {
                        style.fontFeatures = typography.u32(r, NvTables.Typography.fontFeatures) ?? 0
                        return true
                    }
                }
            }
            guard let parent = scene.row(current)?.parentId, let next = scene.index(of: parent), next != current else {
                break
            }
            current = next
            depth += 1
        }
        return style
    }
}
