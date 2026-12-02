import CNveAbi
import CoreGraphics
import CoreText
import Foundation
import NveAppleCore
import NveHost

public extension NveTypographyEngine {
    func measure(text: String, spec: NveTypographySpec, maxWidth: CGFloat) -> CGSize {
        spec.withCoreSpec { sptr in
            text.utf8CString.withUnsafeBufferPointer { tbuf in
                nve_apple_text_ct_measure_text(tbuf.baseAddress, max(0, tbuf.count - 1), sptr, maxWidth)
            }
        }
    }

    internal func suggestSize(attributed: CFAttributedString, limit: CGFloat, maxLines: Int) -> CGSize {
        nve_apple_text_ct_suggest_size(attributed, limit, UInt32(clamping: max(0, maxLines)))
    }

    static func alignFraction(
        _ align: NveTextAlign,
        baseDirection: UInt8 = UInt8(NVE_BASE_DIR_AUTO)
    ) -> CGFloat {
        nve_apple_text_align_fraction(align.rawValue, baseDirection)
    }

    func draw(text: String, spec: NveTypographySpec, color: NveColor, in rect: CGRect, into cg: CGContext) {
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
        let strokeLineThrough = (spec.decoration & NveTextDecoration.lineThrough) != 0
        let strokeOverline = (spec.decoration & NveTextDecoration.overline) != 0
        let xHeight = CTFontGetXHeight(built.font)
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
            if (strokeLineThrough || strokeOverline) && lineWidth > 0 {
                cg.saveGState()
                cg.setStrokeColor(cgCol)
                cg.setLineWidth(thickness)
                if strokeLineThrough {
                    let y = originY + xHeight * 0.45
                    cg.move(to: CGPoint(x: originX, y: y))
                    cg.addLine(to: CGPoint(x: originX + lineWidth, y: y))
                    cg.strokePath()
                }
                if strokeOverline {
                    let y = min(rect.height - thickness * 0.5, originY + ascent - thickness * 0.5)
                    cg.move(to: CGPoint(x: originX, y: y))
                    cg.addLine(to: CGPoint(x: originX + lineWidth, y: y))
                    cg.strokePath()
                }
                cg.restoreGState()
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

/// Thin Swift wrapper over `NveAppleCore`'s CoreText paragraph measurer plus SwiftUI-only inline hit-testing.
public final class NveCoreTextMeasurer: NveTextMeasuring {
    private let engine: NveTypographyEngine

    public init(engine: NveTypographyEngine = .shared) {
        self.engine = engine
    }

    func font(size: CGFloat, weight: UInt16, italic: Bool, family: String = "") -> CTFont? {
        engine.font(size: size, weight: weight, italic: italic, family: family)
    }

    private struct RunUtf16Range { let start: Int; let end: Int; let nodeId: UInt32; let hidden: Bool }

    private func buildAttributed(_ paragraph: NveTextParagraphView) -> (NSMutableAttributedString, [RunUtf16Range]) {
        let attributed = NSMutableAttributedString()
        var ranges: [RunUtf16Range] = []
        guard let textPtr = paragraph.text.ptr, paragraph.text.len > 0 else { return (attributed, ranges) }
        if paragraph.run_count > 0, let runsPtr = paragraph.runs {
            let runs = UnsafeBufferPointer(start: runsPtr, count: Int(paragraph.run_count))
            ranges.reserveCapacity(runs.count)
            for run in runs {
                let start = Int(run.text_off), len = Int(run.text_len)
                guard len > 0, start + len <= paragraph.text.len else { continue }
                let piece = String(decoding: UnsafeBufferPointer(start: textPtr.advanced(by: start), count: len), as: UTF8.self)
                let spec = NveTypographySpec(paragraph: paragraph, run: run)
                let u16Start = attributed.length
                if let built = engine.attributedString(text: piece, spec: spec, color: nil, forMinContent: false) {
                    attributed.append(built.attributed as NSAttributedString)
                }
                ranges.append(RunUtf16Range(
                    start: u16Start, end: attributed.length, nodeId: run.node_id,
                    hidden: (UInt32(run.run_flags) & NVE_TEXT_RUN_FLAG_HIDDEN) != 0
                ))
            }
        }
        return (attributed, ranges)
    }

    public func measure(paragraph: NveTextParagraphView, maxWidth: CGFloat) -> CGSize {
        var w: Float = 0, h: Float = 0
        withUnsafePointer(to: paragraph) { ptr in
            ptr.withMemoryRebound(to: NveAppleTextParagraph.self, capacity: 1) { corePtr in
                nve_apple_text_ct_measure_paragraph(corePtr, Float(maxWidth), &w, &h)
            }
        }
        return CGSize(width: CGFloat(w), height: CGFloat(h))
    }

    public func hitTest(paragraph: NveTextParagraphView, boxWidth: CGFloat, point: CGPoint) -> UInt32 {
        guard point.x.isFinite, point.y.isFinite, point.x >= 0, point.y >= 0 else { return 0 }
        let wrap = NveTextWrap.resolve(
            whiteSpace: NveWhiteSpace(rawValue: UInt32(paragraph.white_space)) ?? .normal,
            wordBreak: NveWordBreak(rawValue: UInt32(paragraph.word_break)) ?? .normal,
            overflowWrap: NveOverflowWrap(rawValue: UInt32(paragraph.overflow_wrap)) ?? .normal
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
        NveTypographyEngine.weightTrait(weight)
    }
}
