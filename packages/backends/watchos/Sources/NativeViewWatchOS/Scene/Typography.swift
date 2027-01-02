import CNvAbi
import CoreGraphics
import CoreText
import Foundation
import NativeViewAppleCore
import NativeViewHost
import NativeViewHostAbi

/// Resolved CSS line-wrapping mode backed by `NativeViewAppleCore`.
public enum NvTextWrap: Equatable, Sendable {
    case none, word, breakWord, anywhere, breakAll

    public static func resolve(
        whiteSpace: NvWhiteSpace,
        wordBreak: NvWordBreak,
        overflowWrap: NvOverflowWrap
    ) -> NvTextWrap {
        fromCore(nv_apple_text_wrap_resolve(
            UInt8(clamping: whiteSpace.rawValue),
            UInt8(clamping: wordBreak.rawValue),
            UInt8(clamping: overflowWrap.rawValue)
        ))
    }

    public var minContent: NvTextWrap {
        Self.fromCore(nv_apple_text_wrap_min_content(coreValue))
    }

    private var coreValue: NvAppleTextWrap {
        switch self {
        case .none: return NV_APPLE_TEXT_WRAP_NONE
        case .word: return NV_APPLE_TEXT_WRAP_WORD
        case .breakWord: return NV_APPLE_TEXT_WRAP_BREAK_WORD
        case .anywhere: return NV_APPLE_TEXT_WRAP_ANYWHERE
        case .breakAll: return NV_APPLE_TEXT_WRAP_BREAK_ALL
        }
    }

    private static func fromCore(_ w: NvAppleTextWrap) -> NvTextWrap {
        switch w {
        case NV_APPLE_TEXT_WRAP_NONE: return .none
        case NV_APPLE_TEXT_WRAP_BREAK_WORD: return .breakWord
        case NV_APPLE_TEXT_WRAP_ANYWHERE: return .anywhere
        case NV_APPLE_TEXT_WRAP_BREAK_ALL: return .breakAll
        default: return .word
        }
    }
}

/// What `text-decoration-color`, `text-decoration-thickness` and `text-underline-offset` say about
/// the lines of a run. `nil` follows the color of the text and the metrics of the font.
public struct NvTextDecorationLine: Equatable, Sendable {
    public var color: UInt32?
    public var thickness: Float?
    /// Points from the baseline down to the upper edge of the underline.
    public var underlineOffset: Float?

    public init(color: UInt32? = nil, thickness: Float? = nil, underlineOffset: Float? = nil) {
        self.color = color
        self.thickness = thickness
        self.underlineOffset = underlineOffset
    }

    public init(run: NvTextRun) {
        let set = UInt32(run.text_decoration_set)
        self.init(
            color: set & NV_TEXT_DECORATION_SET_COLOR != 0 ? run.text_decoration_color : nil,
            thickness: set & NV_TEXT_DECORATION_SET_THICKNESS != 0 ? run.text_decoration_thickness : nil,
            underlineOffset: set & NV_TEXT_DECORATION_SET_OFFSET != 0 ? run.text_underline_offset : nil)
    }
}

/// Complete typography specification shared by `NvCoreTextMeasurer` and `NvSceneRenderer`.
public struct NvTypographySpec: Equatable, Sendable {
    public var fontFamily: String
    public var fontSize: CGFloat
    public var fontWeight: UInt16
    public var italic: Bool
    public var letterSpacing: CGFloat
    public var lineHeightUnit: LengthValue.Unit
    public var lineHeight: Float
    public var maxLines: Int
    public var align: NvTextAlign
    public var baseDirection: UInt8
    public var decoration: UInt32
    public var decorationStyle: NvTextDecorationStyle
    public var decorationLine: NvTextDecorationLine
    public var whiteSpace: NvWhiteSpace
    public var wordBreak: NvWordBreak
    public var overflowWrap: NvOverflowWrap
    public var fontVariations: [NvOpenTypeSetting]
    public var fontFeatures: [NvOpenTypeSetting]
    /// Core-resolved superscript / subscript baseline shift in points (positive raises).
    public var baselineShift: CGFloat

    public init(
        fontFamily: String = "",
        fontSize: CGFloat = 16,
        fontWeight: UInt16 = 400,
        italic: Bool = false,
        letterSpacing: CGFloat = 0,
        lineHeightUnit: LengthValue.Unit = .auto,
        lineHeight: Float = 0,
        maxLines: Int = 0,
        align: NvTextAlign = .start,
        baseDirection: UInt8 = UInt8(NV_BASE_DIR_AUTO),
        decoration: UInt32 = 0,
        decorationStyle: NvTextDecorationStyle = .solid,
        decorationLine: NvTextDecorationLine = NvTextDecorationLine(),
        whiteSpace: NvWhiteSpace = .normal,
        wordBreak: NvWordBreak = .normal,
        overflowWrap: NvOverflowWrap = .normal,
        fontVariations: [NvOpenTypeSetting] = [],
        fontFeatures: [NvOpenTypeSetting] = [],
        baselineShift: CGFloat = 0
    ) {
        self.fontFamily = fontFamily
        self.fontSize = fontSize
        self.fontWeight = fontWeight
        self.italic = italic
        self.letterSpacing = letterSpacing
        self.lineHeightUnit = lineHeightUnit
        self.lineHeight = lineHeight
        self.maxLines = maxLines
        self.align = align
        self.baseDirection = baseDirection
        self.decoration = decoration
        self.decorationStyle = decorationStyle
        self.decorationLine = decorationLine
        self.whiteSpace = whiteSpace
        self.wordBreak = wordBreak
        self.overflowWrap = overflowWrap
        self.fontVariations = fontVariations
        self.fontFeatures = fontFeatures
        self.baselineShift = baselineShift
    }

    public init(paragraph p: NvTextParagraphView, run: NvTextRun) {
        var family = ""
        if let fptr = p.font_families_slab.ptr, run.font_family_len > 0 {
            if UInt64(run.font_family_off) + UInt64(run.font_family_len) <= UInt64(p.font_families_slab.len) {
                let off = Int(run.font_family_off), len = Int(run.font_family_len)
                family = String(decoding: UnsafeBufferPointer(start: fptr.advanced(by: off), count: len), as: UTF8.self)
            }
        }
        func settings(_ off: UInt16, _ len: UInt16) -> [NvOpenTypeSetting] {
            guard let ptr = p.font_settings, len > 0, UInt64(off) + UInt64(len) <= UInt64(p.font_setting_count) else { return [] }
            return (Int(off)..<(Int(off) + Int(len))).compactMap {
                NvOpenTypeSetting(tagBeU32: ptr[$0].tag, value: ptr[$0].value == 0 ? 0 : ptr[$0].value)
            }
        }
        let lhUnit: LengthValue.Unit = switch UInt32(run.line_height_unit) {
        case NV_LINE_HEIGHT_POINTS: .points
        case NV_LINE_HEIGHT_PERCENT: .percent
        default: .auto
        }
        self.init(
            fontFamily: family,
            fontSize: CGFloat(run.font_size > 0 && run.font_size.isFinite ? run.font_size : 16),
            fontWeight: run.font_weight,
            italic: run.isItalic,
            letterSpacing: run.letter_spacing.isFinite ? CGFloat(run.letter_spacing) : 0,
            lineHeightUnit: lhUnit,
            lineHeight: run.line_height.isFinite ? run.line_height : 0,
            maxLines: Int(p.max_lines),
            align: NvTextAlign(rawValue: UInt32(p.text_align)) ?? .start,
            baseDirection: p.base_direction,
            decoration: UInt32(run.text_decoration),
            decorationStyle: NvTextDecorationStyle(rawValue: UInt32(run.text_decoration_style)) ?? .solid,
            decorationLine: NvTextDecorationLine(run: run),
            whiteSpace: NvWhiteSpace(rawValue: UInt32(p.white_space)) ?? .normal,
            wordBreak: NvWordBreak(rawValue: UInt32(p.word_break)) ?? .normal,
            overflowWrap: NvOverflowWrap(rawValue: UInt32(p.overflow_wrap)) ?? .normal,
            fontVariations: settings(run.font_var_off, run.font_var_len),
            fontFeatures: settings(run.font_feat_off, run.font_feat_len),
            baselineShift: run.baseline_shift.isFinite ? CGFloat(run.baseline_shift) : 0
        )
    }

    public init(textStyle s: NvTextStyle, fontVariations: [NvOpenTypeSetting] = [], fontFeatures: [NvOpenTypeSetting] = []) {
        self.init(
            fontFamily: s.fontFamily, fontSize: s.fontSize, fontWeight: s.fontWeight, italic: s.italic,
            letterSpacing: s.letterSpacing, lineHeightUnit: s.lineHeight.unit, lineHeight: s.lineHeight.value,
            maxLines: s.maxLines, align: s.align, decoration: s.decoration, decorationStyle: s.decorationStyle,
            decorationLine: s.decorationLine,
            whiteSpace: s.whiteSpace, wordBreak: s.wordBreak, overflowWrap: s.overflowWrap,
            fontVariations: fontVariations, fontFeatures: fontFeatures
        )
    }

    public var wrap: NvTextWrap {
        NvTextWrap.resolve(whiteSpace: whiteSpace, wordBreak: wordBreak, overflowWrap: overflowWrap)
    }

    internal var coreLineHeightUnit: UInt8 {
        switch lineHeightUnit {
        case .points: return UInt8(NV_LINE_HEIGHT_POINTS)
        case .percent: return UInt8(NV_LINE_HEIGHT_PERCENT)
        default: return UInt8(NV_LINE_HEIGHT_AUTO)
        }
    }

    public var lineHeightPoints: CGFloat {
        nv_apple_text_line_height_points(coreLineHeightUnit, lineHeight, fontSize)
    }

    internal var coreDecoration: NvAppleTextDecoration {
        var set: UInt32 = 0
        if decorationLine.color != nil { set |= NV_TEXT_DECORATION_SET_COLOR }
        if decorationLine.thickness != nil { set |= NV_TEXT_DECORATION_SET_THICKNESS }
        if decorationLine.underlineOffset != nil { set |= NV_TEXT_DECORATION_SET_OFFSET }
        return NvAppleTextDecoration(
            lines: UInt8(truncatingIfNeeded: decoration), style: UInt8(clamping: decorationStyle.rawValue),
            set: UInt8(set), reserved: 0, rgba: decorationLine.color ?? 0,
            thickness: decorationLine.thickness ?? 0, offset: decorationLine.underlineOffset ?? 0)
    }

    internal func withCoreSpec<R>(_ body: (UnsafePointer<NvAppleTextSpec>) -> R) -> R {
        return fontFamily.utf8CString.withUnsafeBufferPointer { buf in
            NvTypographyEngine.withFontSettings(fontVariations, fontFeatures) { settings in
                var s = NvAppleTextSpec(
                    font_family: buf.baseAddress,
                    font_family_len: max(0, buf.count - 1),
                    font_size: fontSize,
                    letter_spacing: letterSpacing,
                    font_weight: fontWeight,
                    italic: italic,
                    line_height_unit: coreLineHeightUnit,
                    base_direction: baseDirection,
                    white_space: UInt8(clamping: whiteSpace.rawValue),
                    word_break: UInt8(clamping: wordBreak.rawValue),
                    overflow_wrap: UInt8(clamping: overflowWrap.rawValue),
                    line_height: lineHeight,
                    max_lines: UInt32(clamping: max(0, maxLines)),
                    text_align: align.rawValue,
                    decoration: coreDecoration,
                    font_settings: settings,
                    baseline_shift: baselineShift
                )
                return withUnsafePointer(to: &s, body)
            }
        }
    }
}

/// Thin Swift wrapper over `NativeViewAppleCore`'s unified CoreText typography engine.
public final class NvTypographyEngine: @unchecked Sendable {
    public static let shared = NvTypographyEngine()
    internal static let srgbSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()

    public init() {}

    public static func forEachFontFamily(_ list: String, _ visit: (Substring, Bool) -> Bool) {
        let utf8 = Array(list.utf8)
        withoutActuallyEscaping(visit) { escapingVisit in
            var ctx = (list: list, base: utf8, visit: escapingVisit)
            withUnsafeMutablePointer(to: &ctx) { ctxPtr in
                utf8.withUnsafeBufferPointer { buf in
                    buf.baseAddress?.withMemoryRebound(to: CChar.self, capacity: utf8.count) { cptr in
                        nv_apple_text_for_each_font_family(cptr, utf8.count, { namePtr, nameLen, quoted, raw in
                            guard let raw else { return false }
                            let c = raw.assumingMemoryBound(to: (list: String, base: [UInt8], visit: (Substring, Bool) -> Bool).self)
                            let slice = UnsafeBufferPointer(start: UnsafeRawPointer(namePtr).assumingMemoryBound(to: UInt8.self), count: nameLen)
                            return c.pointee.visit(Substring(String(decoding: slice, as: UTF8.self)), quoted)
                        }, ctxPtr)
                    }
                }
            }
        }
    }

    public static func weightTrait(_ weight: UInt16) -> CGFloat {
        nv_apple_text_weight_trait(weight)
    }

    /// Runs `body` with `variations` / `features` as a C `NvAppleFontSettings` borrowing both lists.
    internal static func withFontSettings<R>(
        _ variations: [NvOpenTypeSetting], _ features: [NvOpenTypeSetting], _ body: (NvAppleFontSettings) -> R
    ) -> R {
        let axes = variations.map { CNvAbi.NvFontSetting(tag: $0.tagBeU32, value: $0.value) }
        let feats = features.map { CNvAbi.NvFontSetting(tag: $0.tagBeU32, value: $0.value) }
        return axes.withUnsafeBufferPointer { a in
            feats.withUnsafeBufferPointer { f in
                body(NvAppleFontSettings(axes: a.baseAddress, axis_count: a.count, features: f.baseAddress, feature_count: f.count))
            }
        }
    }

    public func font(
        size: CGFloat, weight: UInt16, italic: Bool, family: String = "",
        variations: [NvOpenTypeSetting] = [], features: [NvOpenTypeSetting] = []
    ) -> CTFont? {
        family.utf8CString.withUnsafeBufferPointer { buf in
            Self.withFontSettings(variations, features) { settings in
                nv_apple_text_copy_font_with_settings(size, weight, italic, buf.baseAddress, max(0, buf.count - 1), settings)
            }
        }
    }

    public func makeParagraphStyle(spec: NvTypographySpec, forMinContent: Bool = false) -> CTParagraphStyle {
        spec.withCoreSpec { nv_apple_text_create_paragraph_style($0, forMinContent) }
    }

    public func attributedString(
        text: String,
        spec: NvTypographySpec,
        color: CGColor? = nil,
        forMinContent: Bool = false
    ) -> (attributed: CFAttributedString, font: CTFont)? {
        spec.withCoreSpec { sptr in
            text.utf8CString.withUnsafeBufferPointer { tbuf in
                var outFont: Unmanaged<CTFont>? = nil
                guard let attr = nv_apple_text_create_attributed_string(
                    tbuf.baseAddress, max(0, tbuf.count - 1), sptr, color, forMinContent, &outFont
                ), let font = outFont?.takeRetainedValue() else { return nil }
                return (attr, font)
            }
        }
    }

    public static func cgColor(from c: NvColor) -> CGColor {
        CGColor(colorSpace: srgbSpace, components: [c.red, c.green, c.blue, c.alpha])
            ?? CGColor(red: c.red, green: c.green, blue: c.blue, alpha: c.alpha)
    }

    public static func cgColor(from wide: NvWideColor) -> CGColor? {
        nv_apple_cgcolor_from_wide(wide.space.rawValue, wide.r, wide.g, wide.b, wide.a)
    }
}
