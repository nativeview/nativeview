import CNveAbi
import CoreGraphics
import CoreText
import Foundation
import NveHost

public extension NveTypographyEngine {
    // MARK: CoreText Measurement

    func measure(text: String, spec: NveTypographySpec, maxWidth: CGFloat) -> CGSize {
        guard !text.isEmpty, spec.fontSize > 0, spec.fontSize.isFinite else { return .zero }
        let wrap = spec.wrap
        let isMinContent = maxWidth == 0
        let probe = isMinContent ? wrap.minContent : wrap
        guard let built = attributedString(text: text, spec: spec, color: nil, forMinContent: isMinContent) else {
            return .zero
        }
        var limit: CGFloat = .greatestFiniteMagnitude
        if probe != .none {
            if isMinContent {
                limit = minContentWidth(text: text, spec: spec, probe: probe)
            } else if maxWidth.isFinite, maxWidth > 0 {
                limit = maxWidth
            }
        }
        return suggestSize(attributed: built.attributed, limit: limit, maxLines: spec.maxLines)
    }

    private func minContentWidth(text: String, spec: NveTypographySpec, probe: NveTextWrap) -> CGFloat {
        var widest: CGFloat = 0
        var singleLineSpec = spec
        singleLineSpec.maxLines = 0
        if probe == .anywhere || probe == .breakAll {
            var seen = Set<Character>()
            for ch in text where !ch.isWhitespace && !ch.isNewline {
                guard seen.insert(ch).inserted else { continue }
                if let built = attributedString(text: String(ch), spec: singleLineSpec, forMinContent: true) {
                    let w = suggestSize(attributed: built.attributed, limit: .greatestFiniteMagnitude, maxLines: 0).width
                    widest = max(widest, w)
                }
            }
        } else {
            var seen = Set<Substring>()
            for word in text.split(whereSeparator: { $0.isWhitespace || $0.isNewline }) where !word.isEmpty {
                guard seen.insert(word).inserted else { continue }
                if let built = attributedString(text: String(word), spec: singleLineSpec, forMinContent: true) {
                    let w = suggestSize(attributed: built.attributed, limit: .greatestFiniteMagnitude, maxLines: 0).width
                    widest = max(widest, w)
                }
            }
        }
        return widest > 0 ? widest : .greatestFiniteMagnitude
    }

    internal func suggestSize(attributed: CFAttributedString, limit: CGFloat, maxLines: Int) -> CGSize {
        let framesetter = CTFramesetterCreateWithAttributedString(attributed)
        let boundedWidth = min(limit, 1_000_000)
        var range = CFRange(location: 0, length: 0)
        if maxLines > 0 {
            let path = CGPath(rect: CGRect(x: 0, y: 0, width: boundedWidth, height: 1_000_000), transform: nil)
            let frame = CTFramesetterCreateFrame(framesetter, CFRange(location: 0, length: 0), path, nil)
            let lines = CTFrameGetLines(frame) as! [CTLine]
            if lines.count > maxLines {
                let lastRange = CTLineGetStringRange(lines[maxLines - 1])
                var visibleLen = lastRange.location + lastRange.length
                let ns = CFAttributedStringGetString(attributed) as NSString
                while visibleLen > 0 {
                    let ch = ns.character(at: visibleLen - 1)
                    if ch == 0x000A || ch == 0x000D { visibleLen -= 1 } else { break }
                }
                range = CFRange(location: 0, length: max(0, visibleLen))
            }
        }
        let constraint = CGSize(width: limit, height: .greatestFiniteMagnitude)
        let size = CTFramesetterSuggestFrameSizeWithConstraints(framesetter, range, nil, constraint, nil)
        return CGSize(width: ceil(size.width), height: ceil(size.height))
    }

    // MARK: CoreText CGContext Painting

    /// Horizontal position of a text line in its box: `0` left, `0.5` center, `1` right, resolving
    /// logical `.start`/`.end` against `baseDirection`.
    static func alignFraction(
        _ align: NveTextAlign,
        baseDirection: UInt8 = UInt8(NVE_BASE_DIR_AUTO)
    ) -> CGFloat {
        let isRtl = UInt32(baseDirection) == NVE_BASE_DIR_RTL
        switch align {
        case .center: return 0.5
        case .left: return 0.0
        case .right: return 1.0
        case .end: return isRtl ? 0.0 : 1.0
        case .start, .justify: return isRtl ? 1.0 : 0.0
        }
    }

    /// Paints `text` into a top-down (SwiftUI) `CGContext` within `rect` using the exact same
    /// CoreText font, paragraph style, kerning, line height, wrapping, max lines, and decorations
    /// measured by `measure(text:spec:maxWidth:)`.
    func draw(
        text: String,
        spec: NveTypographySpec,
        color: NveColor,
        in rect: CGRect,
        into cg: CGContext
    ) {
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
                line = truncatedLastLine(
                    attributed: built.attributed,
                    line: line,
                    font: built.font,
                    color: cgCol,
                    maxWidth: rect.width
                )
            }
            var ascent: CGFloat = 0
            var descent: CGFloat = 0
            var leading: CGFloat = 0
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
                    // Keep the entire stroke inside `rect` (avoid half-stroke clip at `rect.minY`).
                    let y = min(rect.height - thickness * 0.5, originY + ascent - thickness * 0.5)
                    cg.move(to: CGPoint(x: originX, y: y))
                    cg.addLine(to: CGPoint(x: originX + lineWidth, y: y))
                    cg.strokePath()
                }
                cg.restoreGState()
            }
        }
    }

    /// Builds an unconstrained line from the remaining substring starting at `line` and truncates it
    /// to `maxWidth` with an ellipsis (`…`), so wrapped multi-line overflow genuinely truncates
    /// (instead of being a no-op on an already-wrapped `CTLine` whose width is `<= maxWidth`).
    private func truncatedLastLine(
        attributed: CFAttributedString,
        line: CTLine,
        font: CTFont,
        color: CGColor,
        maxWidth: CGFloat
    ) -> CTLine {
        let totalLen = CFAttributedStringGetLength(attributed)
        let lineRange = CTLineGetStringRange(line)
        let start = lineRange.location
        guard start >= 0, start < totalLen else { return line }
        let fullStr = CFAttributedStringGetString(attributed) as NSString
        let tail = fullStr.substring(with: NSRange(location: start, length: totalLen - start))
        let attrs = CFAttributedStringGetAttributes(attributed, start, nil)
        let tokenAttrs: [CFString: Any] = [kCTFontAttributeName: font, kCTForegroundColorAttributeName: color]
        let tokenStr = CFAttributedStringCreate(nil, "\u{2026}" as CFString, tokenAttrs as CFDictionary)!
        let tokenLine = CTLineCreateWithAttributedString(tokenStr)

        // If a hard newline (`\n`, `\r`, or Swift CRLF grapheme `\r\n`) caused the overflow on this
        // line, append `…` at the break so even a short first line visibly truncates.
        if let brk = tail.firstIndex(where: \.isNewline) {
            let prefix = String(tail[..<brk]) + "\u{2026}"
            let attrPrefix = CFAttributedStringCreate(nil, prefix as CFString, attrs)!
            let candidate = CTLineCreateWithAttributedString(attrPrefix)
            return CTLineCreateTruncatedLine(candidate, Double(maxWidth), .end, tokenLine) ?? candidate
        }
        let attrTail = CFAttributedStringCreate(nil, tail as CFString, attrs)!
        let unconstrained = CTLineCreateWithAttributedString(attrTail)
        if let truncated = CTLineCreateTruncatedLine(unconstrained, Double(maxWidth), .end, tokenLine) {
            return truncated
        }
        let forced = CFAttributedStringCreate(nil, (tail + "\u{2026}") as CFString, attrs)!
        let forcedLine = CTLineCreateWithAttributedString(forced)
        return CTLineCreateTruncatedLine(forcedLine, Double(maxWidth), .end, tokenLine) ?? forcedLine
    }
}

/// Native glyph metrics for runtime layout backed by `NveTypographyEngine` so `font_family`,
/// `letter_spacing`, `line_height`, `max_lines`, and CSS wrapping modes (`white_space`,
/// `word_break`, `overflow_wrap`) match `NveSceneRenderer` identically.
public final class NveCoreTextMeasurer: NveTextMeasuring {
    private let engine: NveTypographyEngine

    public init(engine: NveTypographyEngine = .shared) {
        self.engine = engine
    }

    func font(size: CGFloat, weight: UInt16, italic: Bool, family: String = "") -> CTFont? {
        engine.font(size: size, weight: weight, italic: italic, family: family)
    }

    private struct RunUtf16Range {
        let start: Int
        let end: Int
        let nodeId: UInt32
        let hidden: Bool
    }

    private func buildAttributed(
        _ paragraph: NveTextParagraphView,
        forMinContent: Bool
    ) -> (NSMutableAttributedString, [RunUtf16Range]) {
        let attributed = NSMutableAttributedString()
        var ranges: [RunUtf16Range] = []
        guard let textPtr = paragraph.text.ptr, paragraph.text.len > 0 else { return (attributed, ranges) }
        if paragraph.run_count > 0, let runsPtr = paragraph.runs {
            let runs = UnsafeBufferPointer(start: runsPtr, count: Int(paragraph.run_count))
            ranges.reserveCapacity(runs.count)
            for run in runs {
                let start = Int(run.text_off)
                let len = Int(run.text_len)
                guard len > 0, start + len <= paragraph.text.len else { continue }
                let piece = String(decoding: UnsafeBufferPointer(start: textPtr.advanced(by: start), count: len), as: UTF8.self)
                let spec = NveTypographySpec(paragraph: paragraph, run: run)
                var attrs: [NSAttributedString.Key: Any] = [
                    NSAttributedString.Key(kCTParagraphStyleAttributeName as String):
                        engine.makeParagraphStyle(spec: spec, forMinContent: forMinContent),
                ]
                if let f = engine.font(size: spec.fontSize, weight: spec.fontWeight, italic: spec.italic, family: spec.fontFamily) {
                    attrs[NSAttributedString.Key(kCTFontAttributeName as String)] = f
                }
                if spec.letterSpacing.isFinite && spec.letterSpacing != 0 {
                    attrs[NSAttributedString.Key(kCTKernAttributeName as String)] = NSNumber(value: Double(spec.letterSpacing))
                }
                let u16Start = attributed.length
                attributed.append(NSAttributedString(string: piece, attributes: attrs))
                let u16End = attributed.length
                ranges.append(RunUtf16Range(
                    start: u16Start,
                    end: u16End,
                    nodeId: run.node_id,
                    hidden: (UInt32(run.run_flags) & NVE_TEXT_RUN_FLAG_HIDDEN) != 0
                ))
            }
        } else {
            let text = String(decoding: UnsafeBufferPointer(start: textPtr, count: paragraph.text.len), as: UTF8.self)
            var spec = NveTypographySpec()
            spec.align = NveTextAlign(rawValue: UInt32(paragraph.text_align)) ?? .start
            spec.baseDirection = paragraph.base_direction
            spec.whiteSpace = NveWhiteSpace(rawValue: UInt32(paragraph.white_space)) ?? .normal
            spec.wordBreak = NveWordBreak(rawValue: UInt32(paragraph.word_break)) ?? .normal
            spec.overflowWrap = NveOverflowWrap(rawValue: UInt32(paragraph.overflow_wrap)) ?? .normal
            spec.maxLines = Int(paragraph.max_lines)
            if let built = engine.attributedString(text: text, spec: spec, color: nil, forMinContent: forMinContent) {
                attributed.append(built.attributed as NSAttributedString)
            }
        }
        return (attributed, ranges)
    }

    public func measure(paragraph: NveTextParagraphView, maxWidth: CGFloat) -> CGSize {
        let wrap = NveTextWrap.resolve(
            whiteSpace: NveWhiteSpace(rawValue: UInt32(paragraph.white_space)) ?? .normal,
            wordBreak: NveWordBreak(rawValue: UInt32(paragraph.word_break)) ?? .normal,
            overflowWrap: NveOverflowWrap(rawValue: UInt32(paragraph.overflow_wrap)) ?? .normal
        )
        let isMinContent = maxWidth == 0
        let probe = isMinContent ? wrap.minContent : wrap
        let (attributed, _) = buildAttributed(paragraph, forMinContent: isMinContent)
        guard attributed.length > 0 else { return .zero }

        var limit: CGFloat = .greatestFiniteMagnitude
        if probe != .none {
            if isMinContent {
                let ns = attributed.string as NSString
                let total = ns.length
                var widest: CGFloat = 0
                let singleRun = paragraph.run_count <= 1
                var seen = Set<String>()
                if probe == .anywhere || probe == .breakAll {
                    let nonWs = CharacterSet.whitespacesAndNewlines.inverted
                    ns.enumerateSubstrings(in: NSRange(location: 0, length: total), options: .byComposedCharacterSequences) { cluster, range, _, _ in
                        guard let cluster, !cluster.isEmpty, cluster.rangeOfCharacter(from: nonWs) != nil else { return }
                        if singleRun && !seen.insert(cluster).inserted { return }
                        let sub = attributed.attributedSubstring(from: range)
                        let w = self.engine.suggestSize(attributed: sub as CFAttributedString, limit: .greatestFiniteMagnitude, maxLines: 0).width
                        widest = max(widest, w)
                    }
                } else {
                    let ws = CharacterSet.whitespacesAndNewlines
                    var pos = 0
                    while pos < total {
                        let found = ns.rangeOfCharacter(from: ws, options: [], range: NSRange(location: pos, length: total - pos))
                        let end = found.location == NSNotFound ? total : found.location
                        if end > pos {
                            let range = NSRange(location: pos, length: end - pos)
                            let word = ns.substring(with: range)
                            if !singleRun || seen.insert(word).inserted {
                                let sub = attributed.attributedSubstring(from: range)
                                let w = engine.suggestSize(attributed: sub as CFAttributedString, limit: .greatestFiniteMagnitude, maxLines: 0).width
                                widest = max(widest, w)
                            }
                        }
                        pos = found.location == NSNotFound ? total : NSMaxRange(found)
                    }
                }
                if widest > 0 { limit = widest }
            } else if maxWidth.isFinite && maxWidth > 0 {
                limit = maxWidth
            }
        }
        return engine.suggestSize(attributed: attributed as CFAttributedString, limit: limit, maxLines: Int(paragraph.max_lines))
    }

    public func hitTest(paragraph: NveTextParagraphView, boxWidth: CGFloat, point: CGPoint) -> UInt32 {
        guard point.x.isFinite, point.y.isFinite, point.x >= 0, point.y >= 0 else { return 0 }
        let wrap = NveTextWrap.resolve(
            whiteSpace: NveWhiteSpace(rawValue: UInt32(paragraph.white_space)) ?? .normal,
            wordBreak: NveWordBreak(rawValue: UInt32(paragraph.word_break)) ?? .normal,
            overflowWrap: NveOverflowWrap(rawValue: UInt32(paragraph.overflow_wrap)) ?? .normal
        )
        let (attributed, ranges) = buildAttributed(paragraph, forMinContent: false)
        guard attributed.length > 0, !ranges.isEmpty else { return 0 }
        let framesetter = CTFramesetterCreateWithAttributedString(attributed as CFAttributedString)
        let constraintW = wrap != .none && boxWidth.isFinite && boxWidth > 0 ? boxWidth : .greatestFiniteMagnitude
        let suggested = CTFramesetterSuggestFrameSizeWithConstraints(
            framesetter, CFRange(location: 0, length: 0), nil, CGSize(width: constraintW, height: .greatestFiniteMagnitude), nil)
        let frameW = max(constraintW < 1e6 ? constraintW : suggested.width + 4, 1)
        let frameH = max(suggested.height + 4, 1)
        let path = CGPath(rect: CGRect(x: 0, y: 0, width: frameW, height: frameH), transform: nil)
        let frame = CTFramesetterCreateFrame(framesetter, CFRange(location: 0, length: 0), path, nil)
        guard let lines = CTFrameGetLines(frame) as? [CTLine], !lines.isEmpty else { return 0 }
        let visibleCount = paragraph.max_lines > 0 ? min(lines.count, Int(paragraph.max_lines)) : lines.count
        var origins = [CGPoint](repeating: .zero, count: visibleCount)
        CTFrameGetLineOrigins(frame, CFRange(location: 0, length: visibleCount), &origins)
        let ctY = frameH - point.y
        for i in 0..<visibleCount {
            let line = lines[i]
            var ascent: CGFloat = 0
            var descent: CGFloat = 0
            var leading: CGFloat = 0
            let lineWidth = CTLineGetTypographicBounds(line, &ascent, &descent, &leading)
            let trailingWs = CTLineGetTrailingWhitespaceWidth(line)
            let inkWidth = max(0, lineWidth - trailingWs)
            let origin = origins[i]
            if ctY > origin.y + ascent || ctY < origin.y - descent { continue }
            let relX = Double(point.x - origin.x)
            if relX < 0 || relX >= inkWidth { return 0 }
            let glyphRuns = CTLineGetGlyphRuns(line) as? [CTRun] ?? []
            var hitIdx: CFIndex = kCFNotFound
            for run in glyphRuns where hitIdx == kCFNotFound {
                let glyphCount = CTRunGetGlyphCount(run)
                guard glyphCount > 0 else { continue }
                var positions = [CGPoint](repeating: .zero, count: glyphCount)
                var advances = [CGSize](repeating: .zero, count: glyphCount)
                var indices = [CFIndex](repeating: 0, count: glyphCount)
                CTRunGetPositions(run, CFRange(location: 0, length: glyphCount), &positions)
                CTRunGetAdvances(run, CFRange(location: 0, length: glyphCount), &advances)
                CTRunGetStringIndices(run, CFRange(location: 0, length: glyphCount), &indices)
                for g in 0..<glyphCount {
                    let gx0 = Double(positions[g].x)
                    let gx1 = gx0 + Double(advances[g].width)
                    if relX >= gx0 && relX < gx1 {
                        hitIdx = indices[g]
                        break
                    }
                }
            }
            guard hitIdx != kCFNotFound, hitIdx >= 0 else { return 0 }
            for r in ranges where hitIdx >= r.start && hitIdx < r.end {
                return r.hidden ? 0 : r.nodeId
            }
            return 0
        }
        return 0
    }

    /// CSS `100...900` → CoreText weight trait (`-1...1`).
    static func weightTrait(_ weight: UInt16) -> CGFloat {
        NveTypographyEngine.weightTrait(weight)
    }
}
