import CNvAbi
import CoreGraphics
import CoreText
import Foundation
import NativeViewAppleCore
import NativeViewHost
import NativeViewHostAbi
#if canImport(UIKit)
import UIKit  // `NSMutableParagraphStyle`
#else
import AppKit
#endif

public extension NvTypographyEngine {
    func measure(text: String, spec: NvTypographySpec, maxWidth: CGFloat) -> CGSize {
        spec.withCoreSpec { sptr in
            text.utf8CString.withUnsafeBufferPointer { tbuf in
                nv_apple_text_ct_measure_text(tbuf.baseAddress, max(0, tbuf.count - 1), sptr, maxWidth)
            }
        }
    }

    internal func suggestSize(attributed: CFAttributedString, limit: CGFloat, maxLines: Int) -> CGSize {
        nv_apple_text_ct_suggest_size(attributed, limit, UInt32(clamping: max(0, maxLines)))
    }

    static func alignFraction(
        _ align: NvTextAlign,
        baseDirection: UInt8 = UInt8(NV_BASE_DIR_AUTO)
    ) -> CGFloat {
        nv_apple_text_align_fraction(align.rawValue, baseDirection)
    }

    func draw(text: String, spec: NvTypographySpec, color: NvColor, in rect: CGRect, into cg: CGContext) {
        guard !text.isEmpty, rect.width > 0, rect.height > 0 else { return }
        let cgCol = Self.cgColor(from: color)
        guard let built = attributedString(text: text, spec: spec, color: cgCol, forMinContent: false) else { return }
        let framesetter = CTFramesetterCreateWithAttributedString(built.attributed)
        let noWrap = spec.wrap == .none
        let layoutWidth: CGFloat = noWrap ? 1_000_000 : rect.width
        let frameH: CGFloat = max(rect.height, 1_000_000)
        let yShift = rect.height - frameH
        let path = CGPath(rect: CGRect(x: 0, y: 0, width: layoutWidth, height: frameH), transform: nil)
        let frame = CTFramesetterCreateFrame(framesetter, CFRange(location: 0, length: 0), path, nil)
        let lines = CTFrameGetLines(frame) as! [CTLine]
        guard !lines.isEmpty else { return }

        let visibleCount = spec.maxLines > 0 ? min(lines.count, spec.maxLines) : lines.count
        var origins = [CGPoint](repeating: .zero, count: visibleCount)
        CTFrameGetLineOrigins(frame, CFRange(location: 0, length: visibleCount), &origins)

        cg.saveGState()
        defer { cg.restoreGState() }
        cg.clip(to: rect)
        cg.translateBy(x: rect.minX, y: rect.maxY)
        cg.scaleBy(x: 1, y: -1)
        cg.textMatrix = .identity

        let alignFrac = Self.alignFraction(spec.align, baseDirection: spec.baseDirection)
        let strokeWavyUnderline = (spec.decoration & NvTextDecoration.underline) != 0 && spec.decorationStyle == .wavy
        let strokeLineThrough = (spec.decoration & NvTextDecoration.lineThrough) != 0
        let strokeOverline = (spec.decoration & NvTextDecoration.overline) != 0
        let xHeight = CTFontGetXHeight(built.font)
        let underlinePos = CTFontGetUnderlinePosition(built.font)
        let thickness = max(1, CTFontGetUnderlineThickness(built.font))

        for idx in 0..<visibleCount {
            var line = lines[idx]
            if idx == visibleCount - 1, spec.maxLines > 0, lines.count > spec.maxLines {
                line = truncatedLastLine(attributed: built.attributed, line: line, font: built.font, color: cgCol, maxWidth: rect.width)
            }
            var ascent: CGFloat = 0, descent: CGFloat = 0, leading: CGFloat = 0
            let lineWidth = CGFloat(CTLineGetTypographicBounds(line, &ascent, &descent, &leading))
            let originX = noWrap ? max(0, rect.width - lineWidth) * alignFrac : origins[idx].x
            let originY = origins[idx].y + yShift
            cg.textPosition = CGPoint(x: originX, y: originY)
            CTLineDraw(line, cg)
            if (strokeWavyUnderline || strokeLineThrough || strokeOverline) && lineWidth > 0 {
                Self.strokeDecorations(
                    into: cg, x0: originX, x1: originX + lineWidth, originY: originY,
                    ascent: ascent, xHeight: xHeight, underlinePos: underlinePos,
                    rectHeight: rect.height, thickness: thickness, color: cgCol,
                    style: spec.decorationStyle,
                    wavyUnderline: strokeWavyUnderline, overline: strokeOverline, lineThrough: strokeLineThrough
                )
            }
        }
    }

    private static func strokeRule(
        into cg: CGContext, x0: CGFloat, x1: CGFloat, y: CGFloat, thickness: CGFloat, style: NvTextDecorationStyle
    ) {
        guard x1 > x0 else { return }
        switch style {
        case .double:
            let gap = max(1.5, thickness * 1.5)
            cg.move(to: CGPoint(x: x0, y: y - gap * 0.5))
            cg.addLine(to: CGPoint(x: x1, y: y - gap * 0.5))
            cg.move(to: CGPoint(x: x0, y: y + gap * 0.5))
            cg.addLine(to: CGPoint(x: x1, y: y + gap * 0.5))
            cg.strokePath()
        case .dotted:
            cg.setLineDash(phase: 0, lengths: [thickness, thickness * 1.5])
            cg.move(to: CGPoint(x: x0, y: y))
            cg.addLine(to: CGPoint(x: x1, y: y))
            cg.strokePath()
        case .dashed:
            cg.setLineDash(phase: 0, lengths: [thickness * 4, thickness * 2])
            cg.move(to: CGPoint(x: x0, y: y))
            cg.addLine(to: CGPoint(x: x1, y: y))
            cg.strokePath()
        case .wavy:
            let amp = max(1.5, thickness * 1.25), halfWave = max(3.0, thickness * 2.5)
            var x = x0, sign: CGFloat = 1
            cg.move(to: CGPoint(x: x, y: y))
            while x < x1 {
                let next = min(x + halfWave, x1)
                cg.addQuadCurve(to: CGPoint(x: next, y: y), control: CGPoint(x: (x + next) * 0.5, y: y + sign * amp))
                x = next
                sign = -sign
            }
            cg.strokePath()
        case .solid:
            cg.move(to: CGPoint(x: x0, y: y))
            cg.addLine(to: CGPoint(x: x1, y: y))
            cg.strokePath()
        }
    }

    private static func strokeDecorations(
        into cg: CGContext, x0: CGFloat, x1: CGFloat, originY: CGFloat,
        ascent: CGFloat, xHeight: CGFloat, underlinePos: CGFloat,
        rectHeight: CGFloat, thickness: CGFloat, color: CGColor,
        style: NvTextDecorationStyle, wavyUnderline: Bool, overline: Bool, lineThrough: Bool
    ) {
        cg.saveGState()
        cg.setStrokeColor(color)
        cg.setLineWidth(thickness)
        if wavyUnderline { strokeRule(into: cg, x0: x0, x1: x1, y: originY + underlinePos, thickness: thickness, style: style) }
        if lineThrough { strokeRule(into: cg, x0: x0, x1: x1, y: originY + xHeight * 0.45, thickness: thickness, style: style) }
        if overline { strokeRule(into: cg, x0: x0, x1: x1, y: min(rectHeight - thickness * 0.5, originY + ascent - thickness * 0.5), thickness: thickness, style: style) }
        cg.restoreGState()
    }

    struct StyledParagraphRun {
        let text: String
        let font: CTFont
        let color: CGColor
        let background: CGColor?
        let decoration: UInt32
        let decorationStyle: NvTextDecorationStyle
        let letterSpacing: CGFloat
        let baselineShift: CGFloat
        var placeholderSize: CGSize? = nil
        var placeholderAlign: UInt8 = 0
    }

    private final class InlinePlaceholderMetrics {
        let w: CGFloat; let asc: CGFloat; let desc: CGFloat
        init(size: CGSize, align: UInt8) {
            w = max(0, size.width)
            let h = max(0, size.height)
            switch align {
            case 2: asc = h * 0.65; desc = h - asc
            case 3, 4, 7: asc = h * 0.80; desc = h - asc
            case 1, 5, 6: asc = h * 0.85; desc = h - asc
            default: asc = h; desc = 0
            }
        }
    }

    internal static func makePlaceholderDelegate(size: CGSize, align: UInt8) -> CTRunDelegate? {
        let box = Unmanaged.passRetained(InlinePlaceholderMetrics(size: size, align: align)).toOpaque()
        var cb = CTRunDelegateCallbacks(
            version: kCTRunDelegateCurrentVersion,
            dealloc: { Unmanaged<InlinePlaceholderMetrics>.fromOpaque($0).release() },
            getAscent: { Unmanaged<InlinePlaceholderMetrics>.fromOpaque($0).takeUnretainedValue().asc },
            getDescent: { Unmanaged<InlinePlaceholderMetrics>.fromOpaque($0).takeUnretainedValue().desc },
            getWidth: { Unmanaged<InlinePlaceholderMetrics>.fromOpaque($0).takeUnretainedValue().w }
        )
        guard let del = CTRunDelegateCreate(&cb, box) else {
            Unmanaged<InlinePlaceholderMetrics>.fromOpaque(box).release()
            return nil
        }
        return del
    }

    /// Draws a multi-run paragraph through CoreText with full per-run `TextDecorationStyle`
    /// parity (`solid`, `double`, `dotted`, `dashed`, `wavy` across underline, overline, line-through).
    func drawStyledParagraph(
        runs: [StyledParagraphRun], align: NvTextAlign, baseDirection: UInt8, maxLines: Int,
        in rect: CGRect, into cg: CGContext
    ) {
        guard !runs.isEmpty, rect.width > 0, rect.height > 0 else { return }
        let decoKey = NSAttributedString.Key("nv.swiftui.deco")
        let bgKey = NSAttributedString.Key("nv.swiftui.bg")
        let shiftKey = NSAttributedString.Key("nv.swiftui.shift")
        let phKey = NSAttributedString.Key("nv.swiftui.placeholder")
        let full = NSMutableAttributedString()
        let pStyle = NSMutableParagraphStyle()
        pStyle.alignment = switch align {
        case .center: .center
        case .right: .right
        case .left: .left
        case .end: baseDirection == NV_BASE_DIR_RTL ? .left : .right
        case .justify: .justified
        default: .natural
        }
        for run in runs where !run.text.isEmpty {
            if let phSize = run.placeholderSize {
                var attrs: [NSAttributedString.Key: Any] = [.paragraphStyle: pStyle, phKey: true]
                if let del = Self.makePlaceholderDelegate(size: phSize, align: run.placeholderAlign) {
                    attrs[NSAttributedString.Key(kCTRunDelegateAttributeName as String)] = del
                }
                full.append(NSAttributedString(string: "\u{FFFC}", attributes: attrs))
                continue
            }
            var attrs: [NSAttributedString.Key: Any] = [
                NSAttributedString.Key(kCTFontAttributeName as String): run.font,
                NSAttributedString.Key(kCTForegroundColorAttributeName as String): run.color,
                .paragraphStyle: pStyle,
            ]
            if run.letterSpacing != 0 { attrs[NSAttributedString.Key(kCTKernAttributeName as String)] = run.letterSpacing }
            // Paint-only shift (never kCTBaselineOffsetAttributeName) so line height stays unshifted.
            if run.baselineShift != 0 { attrs[shiftKey] = run.baselineShift }
            if let bg = run.background { attrs[bgKey] = bg }
            if run.decoration != 0 {
                attrs[decoKey] = (run.decoration << 8) | run.decorationStyle.rawValue
                if (run.decoration & NvTextDecoration.underline) != 0 && run.decorationStyle != .wavy {
                    let uRaw: Int32 = switch run.decorationStyle {
                    case .double: CTUnderlineStyle.double.rawValue
                    case .dotted: CTUnderlineStyle.single.rawValue | CTUnderlineStyleModifiers.patternDot.rawValue
                    case .dashed: CTUnderlineStyle.single.rawValue | CTUnderlineStyleModifiers.patternDash.rawValue
                    default: CTUnderlineStyle.single.rawValue
                    }
                    attrs[NSAttributedString.Key(kCTUnderlineStyleAttributeName as String)] = uRaw
                }
            }
            full.append(NSAttributedString(string: run.text, attributes: attrs))
        }
        guard full.length > 0 else { return }
        let framesetter = CTFramesetterCreateWithAttributedString(full as CFAttributedString)
        let frameH = max(rect.height, 10000)
        let frame = CTFramesetterCreateFrame(framesetter, CFRange(location: 0, length: 0), CGPath(rect: CGRect(x: 0, y: 0, width: rect.width, height: frameH), transform: nil), nil)
        let lines = (CTFrameGetLines(frame) as? [CTLine]) ?? []
        guard !lines.isEmpty else { return }
        let visibleCount = maxLines > 0 ? min(lines.count, maxLines) : lines.count
        var origins = [CGPoint](repeating: .zero, count: visibleCount)
        CTFrameGetLineOrigins(frame, CFRange(location: 0, length: visibleCount), &origins)
        let yShift = rect.height - frameH
        cg.saveGState()
        defer { cg.restoreGState() }
        cg.clip(to: rect)
        cg.translateBy(x: rect.minX, y: rect.maxY)
        cg.scaleBy(x: 1, y: -1)
        cg.textMatrix = .identity
        for idx in 0..<visibleCount {
            let line = lines[idx]
            let ox = origins[idx].x, oy = origins[idx].y + yShift
            let glyphRuns = (CTLineGetGlyphRuns(line) as? [CTRun]) ?? []
            for gr in glyphRuns {
                let attrs = CTRunGetAttributes(gr) as NSDictionary
                if let bg = attrs[bgKey] {
                    let r = CTRunGetStringRange(gr)
                    let x0 = ox + CTLineGetOffsetForStringIndex(line, r.location, nil)
                    let x1 = ox + CTLineGetOffsetForStringIndex(line, r.location + r.length, nil)
                    var asc: CGFloat = 0, desc: CGFloat = 0
                    CTRunGetTypographicBounds(gr, CFRange(location: 0, length: 0), &asc, &desc, nil)
                    cg.setFillColor(bg as! CGColor)
                    cg.fill(CGRect(x: min(x0, x1), y: oy - desc, width: abs(x1 - x0), height: asc + desc))
                }
            }
            let hasSpecial = glyphRuns.contains {
                let a = CTRunGetAttributes($0) as NSDictionary
                return a[shiftKey] != nil || a[phKey] != nil
            }
            if !hasSpecial {
                cg.textPosition = CGPoint(x: ox, y: oy)
                CTLineDraw(line, cg)
            } else {
                for gr in glyphRuns {
                    let a = CTRunGetAttributes(gr) as NSDictionary
                    if a[phKey] != nil { continue }
                    let sh = (a[shiftKey] as? CGFloat) ?? 0
                    cg.textPosition = CGPoint(x: ox, y: oy + sh)
                    CTRunDraw(gr, cg, CFRange(location: 0, length: 0))
                }
            }
            for gr in glyphRuns {
                let attrs = CTRunGetAttributes(gr) as NSDictionary
                guard let packed = attrs[decoKey] as? UInt32 else { continue }
                let deco = packed >> 8
                let dstyle = NvTextDecorationStyle(rawValue: packed & 0xFF) ?? .solid
                let wavyU = (deco & NvTextDecoration.underline) != 0 && dstyle == .wavy
                let over = (deco & NvTextDecoration.overline) != 0
                let strike = (deco & NvTextDecoration.lineThrough) != 0
                guard wavyU || over || strike else { continue }
                let r = CTRunGetStringRange(gr)
                let x0 = ox + CTLineGetOffsetForStringIndex(line, r.location, nil)
                let x1 = ox + CTLineGetOffsetForStringIndex(line, r.location + r.length, nil)
                let rf = (attrs[kCTFontAttributeName as String] as! CTFont)
                let fg = (attrs[kCTForegroundColorAttributeName as String] as! CGColor)
                Self.strokeDecorations(
                    into: cg, x0: min(x0, x1), x1: max(x0, x1), originY: oy,
                    ascent: CTFontGetAscent(rf), xHeight: CTFontGetXHeight(rf),
                    underlinePos: CTFontGetUnderlinePosition(rf), rectHeight: rect.height,
                    thickness: max(1, CTFontGetUnderlineThickness(rf)), color: fg,
                    style: dstyle, wavyUnderline: wavyU, overline: over, lineThrough: strike
                )
            }
        }
    }

    private func truncatedLastLine(
        attributed: CFAttributedString, line: CTLine, font: CTFont, color: CGColor, maxWidth: CGFloat
    ) -> CTLine {
        let totalLen = CFAttributedStringGetLength(attributed)
        let start = CTLineGetStringRange(line).location
        guard start >= 0, start < totalLen else { return line }
        let fullStr = CFAttributedStringGetString(attributed) as NSString
        let tail = fullStr.substring(with: NSRange(location: start, length: totalLen - start))
        let attrs = CFAttributedStringGetAttributes(attributed, start, nil)
        let tokenAttrs: [CFString: Any] = [kCTFontAttributeName: font, kCTForegroundColorAttributeName: color]
        let tokenLine = CTLineCreateWithAttributedString(CFAttributedStringCreate(nil, "\u{2026}" as CFString, tokenAttrs as CFDictionary)!)
        if let brk = tail.firstIndex(where: \.isNewline) {
            let candidate = CTLineCreateWithAttributedString(CFAttributedStringCreate(nil, (String(tail[..<brk]) + "\u{2026}") as CFString, attrs)!)
            return CTLineCreateTruncatedLine(candidate, Double(maxWidth), .end, tokenLine) ?? candidate
        }
        let unconstrained = CTLineCreateWithAttributedString(CFAttributedStringCreate(nil, tail as CFString, attrs)!)
        if let truncated = CTLineCreateTruncatedLine(unconstrained, Double(maxWidth), .end, tokenLine) { return truncated }
        let forcedLine = CTLineCreateWithAttributedString(CFAttributedStringCreate(nil, (tail + "\u{2026}") as CFString, attrs)!)
        return CTLineCreateTruncatedLine(forcedLine, Double(maxWidth), .end, tokenLine) ?? forcedLine
    }
}

/// Thin Swift wrapper over `NativeViewAppleCore`'s CoreText paragraph measurer plus SwiftUI-only inline hit-testing.
public final class NvCoreTextMeasurer: NvTextMeasuring {
    private let engine: NvTypographyEngine

    public init(engine: NvTypographyEngine = .shared) {
        self.engine = engine
    }

    func font(size: CGFloat, weight: UInt16, italic: Bool, family: String = "") -> CTFont? {
        engine.font(size: size, weight: weight, italic: italic, family: family)
    }

    private struct RunUtf16Range { let start: Int; let end: Int; let nodeId: UInt32; let hidden: Bool; let isPh: Bool; let pw: Float; let ph: Float }

    private func buildAttributed(_ paragraph: NvTextParagraphView) -> (NSMutableAttributedString, [RunUtf16Range]) {
        let attributed = NSMutableAttributedString()
        var ranges: [RunUtf16Range] = []
        guard let textPtr = paragraph.text.ptr, paragraph.text.len > 0 else { return (attributed, ranges) }
        if paragraph.run_count > 0, let runsPtr = paragraph.runs {
            let pStyle = NSMutableParagraphStyle()
            let rtl = paragraph.base_direction == UInt8(NV_BASE_DIR_RTL)
            pStyle.baseWritingDirection = rtl ? .rightToLeft
                : paragraph.base_direction == UInt8(NV_BASE_DIR_LTR) ? .leftToRight : .natural
            pStyle.alignment = switch NvTextAlign(rawValue: UInt32(paragraph.text_align)) ?? .start {
            case .center: .center
            case .right: .right
            case .left: .left
            case .end: rtl ? .left : .right
            case .justify: .justified
            default: .natural
            }
            let runs = UnsafeBufferPointer(start: runsPtr, count: Int(paragraph.run_count))
            ranges.reserveCapacity(runs.count)
            for run in runs {
                let u16Start = attributed.length
                let isPh = (UInt32(run.run_flags) & 1) != 0
                let pw: Float = isPh && run.font_size.isFinite && run.font_size > 0 ? run.font_size : 0
                let ph: Float = isPh && run.line_height.isFinite && run.line_height > 0 ? run.line_height : 0
                if isPh {
                    var attrs: [NSAttributedString.Key: Any] = [
                        NSAttributedString.Key(kCTParagraphStyleAttributeName as String): pStyle
                    ]
                    if let del = NvTypographyEngine.makePlaceholderDelegate(size: CGSize(width: CGFloat(pw), height: CGFloat(ph)), align: run.line_height_unit) {
                        attrs[NSAttributedString.Key(kCTRunDelegateAttributeName as String)] = del
                    }
                    attributed.append(NSAttributedString(string: "\u{FFFC}", attributes: attrs))
                } else {
                    let start = Int(run.text_off), len = Int(run.text_len)
                    guard len > 0, start + len <= paragraph.text.len else { continue }
                    let piece = String(decoding: UnsafeBufferPointer(start: textPtr.advanced(by: start), count: len), as: UTF8.self)
                    var spec = NvTypographySpec(paragraph: paragraph, run: run)
                    spec.baselineShift = 0
                    if let built = engine.attributedString(text: piece, spec: spec, color: nil, forMinContent: false) {
                        attributed.append(built.attributed as NSAttributedString)
                    }
                }
                ranges.append(RunUtf16Range(
                    start: u16Start, end: attributed.length, nodeId: run.node_id,
                    hidden: (UInt32(run.run_flags) & NV_TEXT_RUN_FLAG_HIDDEN) != 0,
                    isPh: isPh, pw: pw, ph: ph
                ))
            }
        }
        return (attributed, ranges)
    }

    public func measure(paragraph: NvTextParagraphView, maxWidth: CGFloat) -> CGSize {
        var w: Float = 0, h: Float = 0
        withUnsafePointer(to: paragraph) { ptr in
            nv_apple_text_ct_measure_paragraph(ptr, Float(maxWidth), &w, &h)
        }
        return CGSize(width: CGFloat(w), height: CGFloat(h))
    }

    public func layoutPlaceholders(paragraph: NvTextParagraphView, maxWidth: CGFloat) -> (size: CGSize, boxes: [NvPlaceholderBox])? {
        let wrap = NvTextWrap.resolve(
            whiteSpace: NvWhiteSpace(rawValue: UInt32(paragraph.white_space)) ?? .normal,
            wordBreak: NvWordBreak(rawValue: UInt32(paragraph.word_break)) ?? .normal,
            overflowWrap: NvOverflowWrap(rawValue: UInt32(paragraph.overflow_wrap)) ?? .normal
        )
        let (attributed, ranges) = buildAttributed(paragraph)
        guard attributed.length > 0 else { return (CGSize.zero, []) }
        let framesetter = CTFramesetterCreateWithAttributedString(attributed as CFAttributedString)
        var constraintW: CGFloat = wrap != .none && maxWidth.isFinite && maxWidth > 0 ? maxWidth : .greatestFiniteMagnitude
        if wrap != .none && maxWidth == 0 {
            constraintW = max(measure(paragraph: paragraph, maxWidth: 0).width, 1)
        }
        let suggested = nv_apple_text_ct_suggest_size(attributed as CFAttributedString, constraintW, paragraph.max_lines)
        let frameW = max(constraintW < 1e6 ? constraintW : ceil(suggested.width), 1)
        let frameH = max(ceil(suggested.height) + 4, 1)
        let frame = CTFramesetterCreateFrame(framesetter, CFRange(location: 0, length: 0), CGPath(rect: CGRect(x: 0, y: 0, width: frameW, height: frameH), transform: nil), nil)
        guard let lines = CTFrameGetLines(frame) as? [CTLine], !lines.isEmpty else {
            return (CGSize(width: ceil(suggested.width), height: ceil(suggested.height)), [])
        }
        let visibleCount = paragraph.max_lines > 0 ? min(lines.count, Int(paragraph.max_lines)) : lines.count
        var origins = [CGPoint](repeating: .zero, count: visibleCount)
        CTFrameGetLineOrigins(frame, CFRange(location: 0, length: visibleCount), &origins)
        var boxes: [NvPlaceholderBox] = []
        for r in ranges where r.isPh {
            for i in 0..<visibleCount {
                let lr = CTLineGetStringRange(lines[i])
                guard r.start >= lr.location && r.start < lr.location + lr.length else { continue }
                for gr in (CTLineGetGlyphRuns(lines[i]) as? [CTRun] ?? []) {
                    let gc = CTRunGetGlyphCount(gr)
                    let grr = CTRunGetStringRange(gr)
                    guard gc > 0, r.start >= grr.location, r.start < grr.location + grr.length else { continue }
                    var indices = [CFIndex](repeating: 0, count: gc)
                    CTRunGetStringIndices(gr, CFRange(location: 0, length: gc), &indices)
                    guard let gi = indices.firstIndex(of: r.start) else { continue }
                    var pos = CGPoint.zero
                    CTRunGetPositions(gr, CFRange(location: gi, length: 1), &pos)
                    var asc: CGFloat = CGFloat(r.ph), desc: CGFloat = 0
                    CTRunGetTypographicBounds(gr, CFRange(location: gi, length: 1), &asc, &desc, nil)
                    let x = origins[i].x + pos.x
                    let y = (frameH - origins[i].y) - asc
                    boxes.append(NvPlaceholderBox(nodeId: r.nodeId, x: Float(x), y: Float(y), width: r.pw, height: r.ph))
                    break
                }
                break
            }
        }
        return (CGSize(width: ceil(suggested.width), height: ceil(suggested.height)), boxes)
    }

    public func hitTest(paragraph: NvTextParagraphView, boxWidth: CGFloat, point: CGPoint) -> UInt32 {
        guard point.x.isFinite, point.y.isFinite, point.x >= 0, point.y >= 0 else { return 0 }
        let wrap = NvTextWrap.resolve(
            whiteSpace: NvWhiteSpace(rawValue: UInt32(paragraph.white_space)) ?? .normal,
            wordBreak: NvWordBreak(rawValue: UInt32(paragraph.word_break)) ?? .normal,
            overflowWrap: NvOverflowWrap(rawValue: UInt32(paragraph.overflow_wrap)) ?? .normal
        )
        let (attributed, ranges) = buildAttributed(paragraph)
        guard attributed.length > 0, !ranges.isEmpty else { return 0 }
        let framesetter = CTFramesetterCreateWithAttributedString(attributed as CFAttributedString)
        let constraintW = wrap != .none && boxWidth.isFinite && boxWidth > 0 ? boxWidth : .greatestFiniteMagnitude
        let suggested = CTFramesetterSuggestFrameSizeWithConstraints(
            framesetter, CFRange(location: 0, length: 0), nil, CGSize(width: constraintW, height: .greatestFiniteMagnitude), nil)
        let frameW = max(constraintW < 1e6 ? constraintW : suggested.width + 4, 1)
        let frameH = max(suggested.height + 4, 1)
        let frame = CTFramesetterCreateFrame(framesetter, CFRange(location: 0, length: 0), CGPath(rect: CGRect(x: 0, y: 0, width: frameW, height: frameH), transform: nil), nil)
        guard let lines = CTFrameGetLines(frame) as? [CTLine], !lines.isEmpty else { return 0 }
        let visibleCount = paragraph.max_lines > 0 ? min(lines.count, Int(paragraph.max_lines)) : lines.count
        var origins = [CGPoint](repeating: .zero, count: visibleCount)
        CTFrameGetLineOrigins(frame, CFRange(location: 0, length: visibleCount), &origins)
        let ctY = frameH - point.y
        for i in 0..<visibleCount {
            var ascent: CGFloat = 0, descent: CGFloat = 0, leading: CGFloat = 0
            let lineWidth = CTLineGetTypographicBounds(lines[i], &ascent, &descent, &leading)
            let inkWidth = max(0, lineWidth - CTLineGetTrailingWhitespaceWidth(lines[i]))
            if ctY > origins[i].y + ascent || ctY < origins[i].y - descent { continue }
            let relX = Double(point.x - origins[i].x)
            if relX < 0 || relX >= inkWidth { return 0 }
            var hitIdx: CFIndex = kCFNotFound
            for run in (CTLineGetGlyphRuns(lines[i]) as? [CTRun] ?? []) where hitIdx == kCFNotFound {
                let n = CTRunGetGlyphCount(run)
                guard n > 0 else { continue }
                var pos = [CGPoint](repeating: .zero, count: n)
                var adv = [CGSize](repeating: .zero, count: n)
                var idx = [CFIndex](repeating: 0, count: n)
                CTRunGetPositions(run, CFRange(location: 0, length: n), &pos)
                CTRunGetAdvances(run, CFRange(location: 0, length: n), &adv)
                CTRunGetStringIndices(run, CFRange(location: 0, length: n), &idx)
                for g in 0..<n where relX >= Double(pos[g].x) && relX < Double(pos[g].x) + Double(adv[g].width) {
                    hitIdx = idx[g]
                    break
                }
            }
            guard hitIdx != kCFNotFound, hitIdx >= 0 else { return 0 }
            for r in ranges where hitIdx >= r.start && hitIdx < r.end { return r.hidden ? 0 : r.nodeId }
            return 0
        }
        return 0
    }

    static func weightTrait(_ weight: UInt16) -> CGFloat {
        NvTypographyEngine.weightTrait(weight)
    }
}
