import CNvAbi
import CoreGraphics
import NativeViewAppleCore
import NativeViewHost
import XCTest
@testable import NativeViewWatchOS

/// The color, thickness and offset of lines of text, in the pixels that `NvTypographyEngine` draws.
final class TextLinesTests: XCTestCase {
    private let red: UInt32 = 0xFF00_00FF  // packed: alpha, blue, green, red
    private let white: UInt32 = 0xFFFF_FFFF

    private func render(
        text: String = "nnn", lines: UInt32 = NvTextDecoration.underline, style: NvTextDecorationStyle = .solid,
        _ line: NvTextDecorationLine, height: Int = 60, width: Int = 200, textColor: UInt32 = 0xFF00_0000, topInset: Int = 0
    ) -> [UInt8] {
        var pixels = [UInt8](repeating: 0, count: width * height * 4)
        pixels.withUnsafeMutableBytes { bytes in
            let cg = CGContext(
                data: bytes.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue)!
            cg.translateBy(x: 0, y: CGFloat(height))
            cg.scaleBy(x: 1, y: -1)
            let spec = NvTypographySpec(fontSize: 20, decoration: lines, decorationStyle: style, decorationLine: line)
            NvTypographyEngine.shared.draw(
                text: text, spec: spec, color: NvColor(Rgba(packed: textColor)),
                in: CGRect(x: 0, y: topInset, width: width, height: height - topInset), into: cg)
        }
        return pixels
    }

    private func rows(
        text: String = "nnn", lines: UInt32 = NvTextDecoration.underline, style: NvTextDecorationStyle = .solid,
        _ line: NvTextDecorationLine, height: Int = 60, width: Int = 200, textColor: UInt32 = 0xFF00_0000, topInset: Int = 0
    ) -> [Int] {
        let pixels = render(
            text: text, lines: lines, style: style, line, height: height, width: width, textColor: textColor, topInset: topInset)
        return (0..<height).filter { y in
            (0..<width).filter { x in
                let at = (y * width + x) * 4
                return pixels[at] > 200 && pixels[at + 1] < 60 && pixels[at + 3] > 200
            }.count > 10
        }
    }

    func testAnUnderlineHasItsOwnColorThicknessAndOffset() {
        let near = rows(NvTextDecorationLine(color: red, thickness: 4, underlineOffset: 3))
        XCTAssertEqual(near.count, 4)
        XCTAssertEqual(near.last! - near.first!, 3, "one rule")
        XCTAssertEqual(rows(NvTextDecorationLine(color: red, thickness: 4, underlineOffset: 8)), near.map { $0 + 5 })
        XCTAssertEqual(
            rows(NvTextDecorationLine(color: red, thickness: 2, underlineOffset: 3)), Array(near.prefix(2)),
            "a thicker underline grows down")
    }

    func testNegativeOffsetDrawsBehindGlyphsAndLineThroughAbove() {
        for (line, covered) in [(NvTextDecoration.underline, true), (NvTextDecoration.lineThrough, false)] {
            let w = 200, h = 60
            let pixels = render(text: "MMMM", lines: line, NvTextDecorationLine(color: red, thickness: 4, underlineOffset: -8), height: h, width: w, textColor: white)
            let redRows = (0..<h).filter { y in
                (0..<w).filter { x in
                    let at = (y * w + x) * 4
                    return pixels[at] > 200 && pixels[at + 1] < 60 && pixels[at + 3] > 200
                }.count > 10
            }
            XCTAssertEqual(redRows.count, 4, "line \(line) must show 4 rows even with negative offset")
            let mid = redRows[redRows.count / 2]
            let whiteCount = (0..<w).filter { x in
                let at = (mid * w + x) * 4
                return pixels[at] > 200 && pixels[at + 1] > 200 && pixels[at + 2] > 200 && pixels[at + 3] > 200
            }.count
            XCTAssertEqual(whiteCount > 6, covered, "line \(line): expected covered=\(covered), whiteCount=\(whiteCount)")
        }
    }

    func testZeroThicknessDrawsOnePixelHairline() {
        let hair = rows(NvTextDecorationLine(color: red, thickness: 0, underlineOffset: 3))
        XCTAssertEqual(hair.count, 1)
    }

    func testTheFirstOfTwoLinesStandsAtTheOffset() {
        let first = rows(NvTextDecorationLine(color: red, thickness: 2, underlineOffset: 3)).first!
        XCTAssertEqual(
            rows(style: .double, NvTextDecorationLine(color: red, thickness: 2, underlineOffset: 3)),
            [0, 1, 3, 4].map { first + $0 })
    }

    func testALineThroughKeepsItsMiddleAndIgnoresTheOffset() {
        let thin = rows(lines: NvTextDecoration.lineThrough, NvTextDecorationLine(color: red, thickness: 2, underlineOffset: 9))
        let thick = rows(lines: NvTextDecoration.lineThrough, NvTextDecorationLine(color: red, thickness: 6))
        XCTAssertEqual(thin.count, 2)
        XCTAssertEqual(thick.count, 6)
        XCTAssertEqual(Double(thin.first! + thin.last!), Double(thick.first! + thick.last!), accuracy: 1)
        let doubleAuto = rows(lines: NvTextDecoration.lineThrough, style: .double, NvTextDecorationLine(color: red))
        let doubleWithOffset = rows(lines: NvTextDecoration.lineThrough, style: .double, NvTextDecorationLine(color: red, underlineOffset: 3))
        XCTAssertEqual(doubleAuto, doubleWithOffset, "underline offset must not alter double line-through")
    }

    func testALineWithoutAColorFollowsTheText() {
        let auto = NvTextDecorationLine(thickness: 3, underlineOffset: 6)
        XCTAssertEqual(rows(auto), [], "black text, black line")
        let colored = rows(auto, textColor: red)
        XCTAssertEqual(
            Array(colored.suffix(3)), rows(NvTextDecorationLine(color: red, thickness: 3, underlineOffset: 6)))
        let underTransparent = rows(NvTextDecorationLine(color: red, thickness: 3, underlineOffset: 6), textColor: 0)
        XCTAssertEqual(underTransparent.count, 3, "explicit line color shows under transparent text")
    }

    func testEveryWrappedLineGetsARule() {
        let rows = rows(text: "nnnn nnnn", NvTextDecorationLine(color: red, thickness: 2, underlineOffset: 3), width: 60)
        XCTAssertEqual(rows.count, 4)
        XCTAssertGreaterThan(rows[2] - rows[1], 10)
    }

    func testColorOnlyAndAllStylesRender() {
        for style in [NvTextDecorationStyle.solid, .double, .dotted, .dashed, .wavy] {
            let r = rows(text: "nnnnnn", style: style, NvTextDecorationLine(color: red))
            XCTAssertFalse(r.isEmpty, "style \(style) with color only must paint red pixels")
        }
        let over = rows(lines: NvTextDecoration.overline, NvTextDecorationLine(color: red, thickness: 2), topInset: 8)
        XCTAssertEqual(over.count, 2, "overline must paint 2px red band")
    }

    func testStyledParagraphNestedLinkHasItsOwnLine() {
        let w = 240, h = 60
        let font = NvTypographyEngine.shared.font(size: 20, weight: 400, italic: false)!
        let black = NvTypographyEngine.cgColor(from: NvColor(Rgba(packed: 0xFF00_0000))!)
        let plainUnderline = NvAppleTextDecoration(lines: UInt8(NvTextDecoration.underline), style: 0, set: 0, reserved: 0, rgba: 0, thickness: 0, offset: 0)
        let linkUnderline = NvAppleTextDecoration(
            lines: UInt8(NvTextDecoration.underline), style: 0,
            set: UInt8(NV_TEXT_DECORATION_SET_COLOR | NV_TEXT_DECORATION_SET_THICKNESS | NV_TEXT_DECORATION_SET_OFFSET),
            reserved: 0, rgba: red, thickness: 4, offset: 4)
        let runs = [
            NvTypographyEngine.StyledParagraphRun(text: "read ", font: font, color: black, background: nil, decoration: plainUnderline, letterSpacing: 0, baselineShift: 0),
            NvTypographyEngine.StyledParagraphRun(text: "link", font: font, color: black, background: nil, decoration: linkUnderline, letterSpacing: 0, baselineShift: 0),
            NvTypographyEngine.StyledParagraphRun(text: " now", font: font, color: black, background: nil, decoration: plainUnderline, letterSpacing: 0, baselineShift: 0),
        ]
        var pixels = [UInt8](repeating: 0, count: w * h * 4)
        pixels.withUnsafeMutableBytes { bytes in
            let cg = CGContext(
                data: bytes.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue)!
            cg.translateBy(x: 0, y: CGFloat(h))
            cg.scaleBy(x: 1, y: -1)
            NvTypographyEngine.shared.drawStyledParagraph(runs: runs, align: .start, baseDirection: 0, maxLines: 0, in: CGRect(x: 0, y: 0, width: w, height: h), into: cg)
        }
        let redRows = (0..<h).filter { y in
            (0..<w).filter { x in
                let at = (y * w + x) * 4
                return pixels[at] > 200 && pixels[at + 1] < 60 && pixels[at + 3] > 200
            }.count > 8
        }
        XCTAssertEqual(redRows.count, 4, "nested link run must paint its own 4px red underline")
    }

    private struct SharedCase {
        let id, before, decorated, after, lines, style, thickness, offset, fg, bg, decoColor, expect: String
        let expectedIntervals: Int
    }

    private func loadSharedCases() throws -> [SharedCase] {
        var url = URL(fileURLWithPath: #filePath)
        while url.path != "/" && url.lastPathComponent != "packages" { url.deleteLastPathComponent() }
        let file = url.appendingPathComponent("core/text/fixtures/text_lines_cases.tsv")
        let raw = try String(contentsOf: file, encoding: .utf8)
        let cases: [SharedCase] = raw.split(whereSeparator: \.isNewline).compactMap { line in
            let s = String(line)
            if s.isEmpty || s.hasPrefix("#") { return nil }
            let c = s.split(separator: "\t", omittingEmptySubsequences: false).map(String.init)
            guard c.count >= 13, let intervals = Int(c[11]) else { return nil }
            return SharedCase(
                id: c[0], before: c[1], decorated: c[2], after: c[3], lines: c[4], style: c[5],
                thickness: c[6], offset: c[7], fg: c[8], bg: c[9], decoColor: c[10], expect: c[12],
                expectedIntervals: intervals)
        }
        XCTAssertGreaterThanOrEqual(cases.count, 9)
        return cases
    }

    private func parsePackedRgba(_ hex: String) -> UInt32 {
        let v = UInt32(hex, radix: 16)!
        let r = (v >> 24) & 0xFF, g = (v >> 16) & 0xFF, b = (v >> 8) & 0xFF, a = v & 0xFF
        return (a << 24) | (b << 16) | (g << 8) | r
    }

    private func redXSpans(_ pixels: [UInt8], width w: Int, height h: Int) -> [(Int, Int)] {
        var cols = [Bool](repeating: false, count: w)
        for y in 0..<h {
            for x in 0..<w {
                let at = (y * w + x) * 4
                if pixels[at] > 200 && pixels[at + 1] < 60 && pixels[at + 2] < 60 && pixels[at + 3] > 200 {
                    cols[x] = true
                }
            }
        }
        var out: [(Int, Int)] = []
        var x = 0
        while x < w {
            if !cols[x] { x += 1; continue }
            var end = x + 1
            while end < w && cols[end] { end += 1 }
            if end - x >= 2 { out.append((x, end)) }
            x = end
        }
        return out
    }

    func testSharedCasesBidiBgAndDoubleHairline() throws {
        let cases = try loadSharedCases()
        let font = NvTypographyEngine.shared.font(size: 20, weight: 400, italic: false)!
        let w = 240, h = 60

        func drawRuns(_ runs: [NvTypographyEngine.StyledParagraphRun]) -> [UInt8] {
            var pixels = [UInt8](repeating: 0, count: w * h * 4)
            pixels.withUnsafeMutableBytes { bytes in
                let cg = CGContext(
                    data: bytes.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                    space: CGColorSpaceCreateDeviceRGB(),
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue)!
                cg.translateBy(x: 0, y: CGFloat(h))
                cg.scaleBy(x: 1, y: -1)
                NvTypographyEngine.shared.drawStyledParagraph(
                    runs: runs, align: .start, baseDirection: 0, maxLines: 0,
                    in: CGRect(x: 0, y: 0, width: w, height: h), into: cg)
            }
            return pixels
        }

        for c in cases {
            let fg = NvTypographyEngine.cgColor(from: NvColor(Rgba(packed: parsePackedRgba(c.fg)))!)
            let bgPacked = parsePackedRgba(c.bg)
            let bg: CGColor? = (bgPacked >> 24) != 0 ? NvTypographyEngine.cgColor(from: NvColor(Rgba(packed: bgPacked))!) : nil
            let plainDeco = NvAppleTextDecoration(lines: 0, style: 0, set: 0, reserved: 0, rgba: 0, thickness: 0, offset: 0)
            var lineBits: UInt8 = 0
            if c.lines.contains("underline") { lineBits |= UInt8(NvTextDecoration.underline) }
            if c.lines.contains("overline") { lineBits |= UInt8(NvTextDecoration.overline) }
            if c.lines.contains("line-through") && c.id != "bg_z_order" { lineBits |= UInt8(NvTextDecoration.lineThrough) }
            let styleByte: UInt8 = c.style == "double" ? 1 : 0
            var setBits: UInt8 = 0
            var rgba: UInt32 = 0
            if c.decoColor != "current" { setBits |= UInt8(NV_TEXT_DECORATION_SET_COLOR); rgba = parsePackedRgba(c.decoColor) }
            let thick: Float = c.thickness == "auto" ? 0 : { setBits |= UInt8(NV_TEXT_DECORATION_SET_THICKNESS); return Float(c.thickness)! }()
            let off: Float = c.offset == "auto" ? 0 : { setBits |= UInt8(NV_TEXT_DECORATION_SET_OFFSET); return Float(c.offset)! }()
            let deco = NvAppleTextDecoration(lines: lineBits, style: styleByte, set: setBits, reserved: 0, rgba: rgba, thickness: thick, offset: off)

            var runs: [NvTypographyEngine.StyledParagraphRun] = []
            if !c.before.isEmpty {
                runs.append(.init(text: c.before, font: font, color: fg, background: nil, decoration: plainDeco, letterSpacing: 0, baselineShift: 0))
            }
            runs.append(.init(text: c.decorated, font: font, color: fg, background: bg, decoration: deco, letterSpacing: 0, baselineShift: 0))
            if !c.after.isEmpty {
                runs.append(.init(text: c.after, font: font, color: fg, background: nil, decoration: plainDeco, letterSpacing: 0, baselineShift: 0))
            }

            if c.id == "bidi_single_rtl" {
                let pixels = drawRuns(runs)
                let xs = redXSpans(pixels, width: w, height: h)
                XCTAssertEqual(xs.count, c.expectedIntervals)
                // Measure exact CoreText glyph position of 'א' in "ABC אבג DEF".
                let attr = NSMutableAttributedString(string: c.before + c.decorated + c.after, attributes: [.font: font])
                attr.addAttribute(NSAttributedString.Key("nv.probe"), value: true, range: NSRange(location: 4, length: 1))
                let ctLine = CTLineCreateWithAttributedString(attr)
                var alephLo: CGFloat = 0, alephHi: CGFloat = 0
                for gr in (CTLineGetGlyphRuns(ctLine) as? [CTRun]) ?? [] where CTRunGetStringRange(gr).location == 4 {
                    var pos = CGPoint.zero; var adv = CGSize.zero
                    CTRunGetPositions(gr, CFRange(location: 0, length: 1), &pos)
                    CTRunGetAdvances(gr, CFRange(location: 0, length: 1), &adv)
                    alephLo = pos.x; alephHi = pos.x + adv.width
                }
                XCTAssertGreaterThan(alephHi, alephLo)
                if let first = xs.first {
                    XCTAssertEqual(Double(first.0), Double(alephLo), accuracy: 2.0, "got \(first), expected [\(alephLo), \(alephHi)]")
                    XCTAssertEqual(Double(first.1), Double(alephHi), accuracy: 2.0, "got \(first), expected [\(alephLo), \(alephHi)]")
                }
            } else if c.id == "bidi_split_prefix" {
                let pixels = drawRuns(runs)
                let xs = redXSpans(pixels, width: w, height: h)
                XCTAssertEqual(xs.count, c.expectedIntervals, "expected 2 disjoint intervals for 'ABC א', got \(xs)")
                if xs.count == 2 {
                    XCTAssertGreaterThanOrEqual(xs[1].0 - xs[0].1, 8, "gap over 'גב' must stay undecorated: \(xs)")
                }
            } else if c.id == "bg_z_order" {
                let pixels = drawRuns(runs)
                let redRows = (0..<h).filter { y in
                    (0..<w).filter { x in
                        let at = (y * w + x) * 4
                        return pixels[at] > 200 && pixels[at + 1] < 60 && pixels[at + 2] < 60 && pixels[at + 3] > 200
                    }.count > 8
                }
                XCTAssertEqual(redRows.count, 4)
                let mid = redRows[redRows.count / 2]
                let whitePx = (0..<w).filter { x in
                    let at = (mid * w + x) * 4
                    return pixels[at] > 200 && pixels[at + 1] > 200 && pixels[at + 2] > 200 && pixels[at + 3] > 200
                }.count
                let bluePx = (0..<(w * h)).filter { i in
                    let at = i * 4
                    return pixels[at + 2] > 200 && pixels[at] < 60 && pixels[at + 1] < 60 && pixels[at + 3] > 200
                }.count
                XCTAssertGreaterThan(bluePx, 20)
                XCTAssertGreaterThan(whitePx, 6, "white glyphs must paint over red underline even with blue run background")
            } else if c.id == "double_zero_hairline" {
                let pixels = drawRuns(runs)
                let redRows = (0..<h).filter { y in
                    (0..<w).filter { x in
                        let at = (y * w + x) * 4
                        return pixels[at] > 200 && pixels[at + 1] < 60 && pixels[at + 2] < 60 && pixels[at + 3] > 200
                    }.count > 10
                }
                XCTAssertEqual(redRows.count, 2, "double zero-thickness hairline at 1x must be two 1px rows")
                if redRows.count == 2 {
                    XCTAssertGreaterThan(redRows[1] - redRows[0], 1, "two hairline bars must leave a gap: \(redRows)")
                }
            }
        }
    }
}
