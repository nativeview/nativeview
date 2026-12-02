import CNveAbi
import CoreGraphics
import CoreText
import Foundation
import NveAppleCore
import NveHost

/// Resolved CSS line-wrapping mode backed by `NveAppleCore`.
public enum NveTextWrap: Equatable, Sendable {
    case none, word, breakWord, anywhere, breakAll

    public static func resolve(
        whiteSpace: NveWhiteSpace,
        wordBreak: NveWordBreak,
        overflowWrap: NveOverflowWrap
    ) -> NveTextWrap {
        fromCore(nve_apple_text_wrap_resolve(
            UInt8(clamping: whiteSpace.rawValue),
            UInt8(clamping: wordBreak.rawValue),
            UInt8(clamping: overflowWrap.rawValue)
        ))
    }

    public var minContent: NveTextWrap {
        Self.fromCore(nve_apple_text_wrap_min_content(coreValue))
    }

    private var coreValue: NveAppleTextWrap {
        switch self {
        case .none: return NVE_APPLE_TEXT_WRAP_NONE
        case .word: return NVE_APPLE_TEXT_WRAP_WORD
        case .breakWord: return NVE_APPLE_TEXT_WRAP_BREAK_WORD
        case .anywhere: return NVE_APPLE_TEXT_WRAP_ANYWHERE
        case .breakAll: return NVE_APPLE_TEXT_WRAP_BREAK_ALL
        }
    }

    private static func fromCore(_ w: NveAppleTextWrap) -> NveTextWrap {
        switch w {
        case NVE_APPLE_TEXT_WRAP_NONE: return .none
        case NVE_APPLE_TEXT_WRAP_BREAK_WORD: return .breakWord
        case NVE_APPLE_TEXT_WRAP_ANYWHERE: return .anywhere
        case NVE_APPLE_TEXT_WRAP_BREAK_ALL: return .breakAll
        default: return .word
        }
    }
}

/// Complete typography specification shared by `NveCoreTextMeasurer` and `NveSceneRenderer`.
public struct NveTypographySpec: Equatable, Sendable {
    public var fontFamily: String
    public var fontSize: CGFloat
    public var fontWeight: UInt16
    public var italic: Bool
    public var letterSpacing: CGFloat
    public var lineHeightUnit: LengthValue.Unit
    public var lineHeight: Float
    public var maxLines: Int
    public var align: NveTextAlign
    public var baseDirection: UInt8
    public var decoration: UInt32
    public var whiteSpace: NveWhiteSpace
    public var wordBreak: NveWordBreak
    public var overflowWrap: NveOverflowWrap

    public init(
        fontFamily: String = "",
        fontSize: CGFloat = 16,
        fontWeight: UInt16 = 400,
        italic: Bool = false,
        letterSpacing: CGFloat = 0,
        lineHeightUnit: LengthValue.Unit = .auto,
        lineHeight: Float = 0,
        maxLines: Int = 0,
        align: NveTextAlign = .start,
        baseDirection: UInt8 = UInt8(NVE_BASE_DIR_AUTO),
        decoration: UInt32 = 0,
        whiteSpace: NveWhiteSpace = .normal,
        wordBreak: NveWordBreak = .normal,
        overflowWrap: NveOverflowWrap = .normal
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
        self.whiteSpace = whiteSpace
        self.wordBreak = wordBreak
        self.overflowWrap = overflowWrap
    }

    public init(paragraph p: NveTextParagraphView, run: NveTextRun) {
        var family = ""
        if let fptr = p.font_families_slab.ptr, run.font_family_len > 0 {
            let off = Int(run.font_family_off), len = Int(run.font_family_len)
            if off + len <= p.font_families_slab.len {
                family = String(decoding: UnsafeBufferPointer(start: fptr.advanced(by: off), count: len), as: UTF8.self)
            }
        }
        let lhUnit: LengthValue.Unit = switch UInt32(run.line_height_unit) {
        case NVE_LINE_HEIGHT_POINTS: .points
        case NVE_LINE_HEIGHT_PERCENT: .percent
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
            align: NveTextAlign(rawValue: UInt32(p.text_align)) ?? .start,
            baseDirection: p.base_direction,
            decoration: UInt32(run.text_decoration),
            whiteSpace: NveWhiteSpace(rawValue: UInt32(p.white_space)) ?? .normal,
            wordBreak: NveWordBreak(rawValue: UInt32(p.word_break)) ?? .normal,
            overflowWrap: NveOverflowWrap(rawValue: UInt32(p.overflow_wrap)) ?? .normal
        )
    }

    public init(textStyle s: NveTextStyle) {
        self.init(
            fontFamily: s.fontFamily, fontSize: s.fontSize, fontWeight: s.fontWeight, italic: s.italic,
            letterSpacing: s.letterSpacing, lineHeightUnit: s.lineHeight.unit, lineHeight: s.lineHeight.value,
            maxLines: s.maxLines, align: s.align, decoration: s.decoration,
            whiteSpace: s.whiteSpace, wordBreak: s.wordBreak, overflowWrap: s.overflowWrap
        )
    }

    public var wrap: NveTextWrap {
        NveTextWrap.resolve(whiteSpace: whiteSpace, wordBreak: wordBreak, overflowWrap: overflowWrap)
    }

    internal var coreLineHeightUnit: UInt8 {
        switch lineHeightUnit {
        case .points: return UInt8(NVE_LINE_HEIGHT_POINTS)
        case .percent: return UInt8(NVE_LINE_HEIGHT_PERCENT)
        case .auto: return UInt8(NVE_LINE_HEIGHT_AUTO)
        }
    }

    public var lineHeightPoints: CGFloat {
        nve_apple_text_line_height_points(coreLineHeightUnit, lineHeight, fontSize)
    }

    internal func withCoreSpec<R>(_ body: (UnsafePointer<NveAppleTextSpec>) -> R) -> R {
        fontFamily.utf8CString.withUnsafeBufferPointer { buf in
            var s = NveAppleTextSpec(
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
                text_decoration: decoration
            )
            return withUnsafePointer(to: &s, body)
        }
    }
}

/// Thin Swift wrapper over `NveAppleCore`'s unified CoreText typography engine.
public final class NveTypographyEngine: @unchecked Sendable {
    public static let shared = NveTypographyEngine()
    internal static let srgbSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()

    public init() {}

    public static func forEachFontFamily(_ list: String, _ visit: (Substring, Bool) -> Bool) {
        let utf8 = Array(list.utf8)
        withoutActuallyEscaping(visit) { escapingVisit in
            var ctx = (list: list, base: utf8, visit: escapingVisit)
            withUnsafeMutablePointer(to: &ctx) { ctxPtr in
                utf8.withUnsafeBufferPointer { buf in
                    buf.baseAddress?.withMemoryRebound(to: CChar.self, capacity: utf8.count) { cptr in
                        nve_apple_text_for_each_font_family(cptr, utf8.count, { namePtr, nameLen, quoted, raw in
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
        nve_apple_text_weight_trait(weight)
    }

    public func font(size: CGFloat, weight: UInt16, italic: Bool, family: String = "") -> CTFont? {
        family.utf8CString.withUnsafeBufferPointer { buf in
            nve_apple_text_copy_font(size, weight, italic, buf.baseAddress, max(0, buf.count - 1))
        }
    }

    public func makeParagraphStyle(spec: NveTypographySpec, forMinContent: Bool = false) -> CTParagraphStyle {
        spec.withCoreSpec { nve_apple_text_create_paragraph_style($0, forMinContent) }
    }

    public func attributedString(
        text: String,
        spec: NveTypographySpec,
        color: CGColor? = nil,
        forMinContent: Bool = false
    ) -> (attributed: CFAttributedString, font: CTFont)? {
        spec.withCoreSpec { sptr in
            text.utf8CString.withUnsafeBufferPointer { tbuf in
                var outFont: Unmanaged<CTFont>? = nil
                guard let attr = nve_apple_text_create_attributed_string(
                    tbuf.baseAddress, max(0, tbuf.count - 1), sptr, color, forMinContent, &outFont
                ), let font = outFont?.takeRetainedValue() else { return nil }
                return (attr, font)
            }
        }
    }

    public static func cgColor(from c: NveColor) -> CGColor {
        CGColor(colorSpace: srgbSpace, components: [c.red, c.green, c.blue, c.alpha])
            ?? CGColor(red: c.red, green: c.green, blue: c.blue, alpha: c.alpha)
    }
}
