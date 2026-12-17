import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewSvgApple
#if canImport(SwiftUI)
import SwiftUI
#endif

private struct SvgTestNodeRow: NodeRowABI {
    var table_set: (UInt32, UInt32, UInt32, UInt32) = (0, 0, 0, 0)
    var parent: UInt32 = 0
    var child_off: UInt32 = 0
    var child_len: UInt32 = 0
    var generation: UInt8 = 0
    var primary_slot: UInt8 = primarySlotNone
    var effects: UInt8 = 0
    var flags: UInt8 = 0
}
private struct SvgTestLayoutRect: LayoutRectABI { var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0 }
private struct SvgTestScrollOffset: ScrollOffsetABI { var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0 }
private struct SvgTestTextRun: TextRunABI {
    var text_off: UInt32 = 0; var text_len: UInt32 = 0; var node_id: UInt32 = 0
    var color: UInt32 = 0; var background: UInt32 = 0; var font_size: Float = 0
    var letter_spacing: Float = 0; var line_height: Float = 0; var font_family_off: UInt32 = 0
    var font_family_len: UInt32 = 0; var font_weight: UInt16 = 400; var line_height_unit: UInt8 = 0
    var font_style: UInt8 = 0; var text_decoration: UInt8 = 0; var run_flags: UInt8 = 0
    var font_variations: UInt32 = 0; var font_var_off: UInt16 = 0; var font_var_len: UInt16 = 0
    var font_features: UInt32 = 0; var font_feat_off: UInt16 = 0; var font_feat_len: UInt16 = 0; var baseline_shift: Float = 0
}
private struct SvgTestParagraphSpan: ParagraphSpanABI {
    var owner_node_id: UInt32 = 0; var text_off: UInt32 = 0; var text_len: UInt32 = 0
    var run_off: UInt32 = 0; var run_len: UInt32 = 0; var max_lines: UInt32 = 0
    var text_align: UInt8 = 0; var white_space: UInt8 = 0; var word_break: UInt8 = 0
    var overflow_wrap: UInt8 = 0; var base_direction: UInt8 = 0; var flags: UInt8 = 0
}
private struct SvgTestOverlayItem: OverlayItemABI {
    var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0
    var flags: UInt16 = 0; var layer: UInt8 = 0; var _pad: UInt8 = 0
    var backdrop_color: UInt32 = 0; var anchor_node_id: UInt32 = 0
}
private struct SvgTestSceneFact: SceneFactABI {
    var fact_id: UInt64; var stride: UInt32; var count: UInt32; var data: UnsafePointer<UInt8>!
}
private struct SvgTestTableView: TableViewABI {
    var key_lo: UInt32; var key_hi: UInt32; var slot: UInt32; var words: UInt32
    var row_count: UInt32; var dirty_count: UInt32 = 0; var detached_count: UInt32 = 0
    var row_index_dir_len: UInt32; var row_index_page_count: UInt32
    var rows: UnsafePointer<UInt32>!; var owners: UnsafePointer<UInt32>!
    var dirty_owners: UnsafePointer<UInt32>! = nil; var detached_owners: UnsafePointer<UInt32>! = nil
    var row_index_dir: UnsafePointer<UInt32>!; var row_index_pages: UnsafePointer<UInt32>!
}
private struct SvgTestSceneView: SceneViewABI {
    typealias Row = SvgTestNodeRow; typealias Rect = SvgTestLayoutRect; typealias Table = SvgTestTableView
    typealias Scroll = SvgTestScrollOffset; typealias ParagraphSpan = SvgTestParagraphSpan
    typealias TextRun = SvgTestTextRun
    typealias OverlayItem = SvgTestOverlayItem; typealias Fact = SvgTestSceneFact

    var schema_hash: UInt64; var frame_id: UInt64 = 1; var node_capacity: UInt32
    var dirty_count: UInt32 = 0; var removed_count: UInt32 = 0; var text_slab_len: UInt32 = 0
    var children_slab_len: UInt32 = 0; var table_count: UInt32; var scroll_count: UInt32 = 0
    var scene_epoch: UInt32 = 1; var dirty_resource_count: UInt32 = 0; var moved_count: UInt32 = 0
    var paragraph_count: UInt32 = 0; var paragraph_run_count: UInt32 = 0; var paragraph_text_len: UInt32 = 0
    var overlay_count: UInt32 = 0
    var rows: UnsafePointer<Row>!; var rects: UnsafePointer<Rect>!
    var text_slab: UnsafePointer<UInt8>! = nil; var children_slab: UnsafePointer<UInt32>! = nil
    var dirty_indices: UnsafePointer<UInt32>! = nil; var removed_ids: UnsafePointer<UInt32>! = nil
    var tables: UnsafePointer<Table>!; var scroll_offsets: UnsafePointer<Scroll>! = nil
    var dirty_resources: UnsafePointer<UInt32>! = nil; var moved_indices: UnsafePointer<UInt32>! = nil
    var node_to_paragraph: UnsafePointer<UInt32>! = nil; var paragraphs: UnsafePointer<ParagraphSpan>! = nil
    var paragraph_runs: UnsafePointer<TextRun>! = nil; var paragraph_text: UnsafePointer<UInt8>! = nil
    var overlays: UnsafePointer<OverlayItem>! = nil; var facts: UnsafePointer<Fact>!; var fact_count: UInt32
}

private func encodeSvgPictureWords(
    opCount: UInt32,
    viewBox: (Float, Float, Float, Float),
    opWords: [UInt32]
) -> [UInt32] {
    var body: [UInt32] = [
        viewBox.0.bitPattern,
        viewBox.1.bitPattern,
        viewBox.2.bitPattern,
        viewBox.3.bitPattern,
    ]
    body.append(contentsOf: opWords)
    var hasher = Xxh64Hasher(seed: 0)
    for w in body {
        hasher.update(u32: w)
    }
    let digest = hasher.digest()
    var words: [UInt32] = [
        opCount,
        UInt32(truncatingIfNeeded: digest),
        UInt32(truncatingIfNeeded: digest >> 32),
    ]
    words.append(contentsOf: body)
    return words
}

private func wordsToBytes(_ words: [UInt32]) -> [UInt8] {
    var out: [UInt8] = []
    out.reserveCapacity(words.count * 4)
    for w in words {
        let le = w.littleEndian
        withUnsafeBytes(of: le) { out.append(contentsOf: $0) }
    }
    return out
}

final class NativeViewSvgAppleTests: XCTestCase {
    private func makeRichPictureWords() -> [UInt32] {
        let ops: [UInt32] = [
            // Shape 0: all 6 opcodes (MoveTo, LineTo, QuadTo, CubicTo, Close, PaintPath)
            NvSvgPictureOpcode.moveTo.rawValue, Float(0).bitPattern, Float(0).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(12.5).bitPattern, Float(4).bitPattern,
            NvSvgPictureOpcode.quadTo.rawValue, Float(16).bitPattern, Float(8).bitPattern, Float(24).bitPattern, Float(16).bitPattern,
            NvSvgPictureOpcode.cubicTo.rawValue, Float(28).bitPattern, Float(20).bitPattern, Float(32).bitPattern, Float(12).bitPattern, Float(48).bitPattern, Float(36).bitPattern,
            NvSvgPictureOpcode.close.rawValue,
            NvSvgPictureOpcode.paintPath.rawValue,
            NvSvgModel.paintFillFlag | NvSvgModel.paintStrokeFlag | NvSvgModel.paintStrokeCurrentColorFlag | NvSvgModel.paintEvenOddFlag,
            Rgba(r: 10, g: 20, b: 30, a: 200).packed,
            UInt32(128) << 24,
            Float(2.5).bitPattern,
            // Shape 1: currentColor fill only, nonZero
            NvSvgPictureOpcode.moveTo.rawValue, Float(2).bitPattern, Float(2).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(22).bitPattern, Float(22).bitPattern,
            NvSvgPictureOpcode.close.rawValue,
            NvSvgPictureOpcode.paintPath.rawValue,
            NvSvgModel.paintFillFlag | NvSvgModel.paintFillCurrentColorFlag,
            UInt32(255) << 24,
            0,
            Float(0).bitPattern,
        ]
        return encodeSvgPictureWords(opCount: 10, viewBox: (1, 2, 64, 48), opWords: ops)
    }

    func testDecodeAllSixOpcodesAndPaintResolution() throws {
        let words = makeRichPictureWords()
        let bytes = wordsToBytes(words)
        let tint = Rgba(r: 32, g: 96, b: 192, a: 204)
        let model = try XCTUnwrap(NvSvgModel.decode(pictureBytes: bytes, tint: tint, mirrorDirectional: true))
        let sendableCheck: any Sendable = model
        XCTAssertNotNil(sendableCheck)

        XCTAssertEqual(model.viewBox, NvSvgViewBox(x: 1, y: 2, width: 64, height: 48))
        XCTAssertEqual(model.tint, tint)
        XCTAssertTrue(model.mirrorDirectional)
        XCTAssertEqual(model.shapes.count, 2)

        let first = model.shapes[0]
        XCTAssertEqual(first.commands, [
            .moveTo(x: 0, y: 0),
            .lineTo(x: 12.5, y: 4),
            .quadTo(cx: 16, cy: 8, x: 24, y: 16),
            .cubicTo(c1x: 28, c1y: 20, c2x: 32, c2y: 12, x: 48, y: 36),
            .close,
        ])
        XCTAssertEqual(first.fill, .color(Rgba(r: 10, g: 20, b: 30, a: 200)))
        XCTAssertEqual(first.stroke, .currentColor(alpha: 128))
        XCTAssertEqual(first.strokeWidth, 2.5)
        XCTAssertEqual(first.fillRule, .evenOdd)

        // Exact rounding parity with `nativeview_svg::Paint::resolve` from the shared fixture.
        XCTAssertEqual(first.fill?.resolve(tint: tint), Rgba(r: 10, g: 20, b: 30, a: 200))
        let expectUrl = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("tests/fixtures/native_paint.expect")
        let expectText = (try? String(contentsOf: expectUrl, encoding: .utf8)) ?? ""
        var vectors: [(UInt8, UInt8, UInt8)] = []
        for line in expectText.split(separator: "\n") where line.hasPrefix("round ") {
            let f = line.split(separator: " ")
            if f.count == 4, let ta = UInt8(f[1]), let pa = UInt8(f[2]), let wa = UInt8(f[3]) {
                vectors.append((ta, pa, wa))
            }
        }
        XCTAssertGreaterThanOrEqual(vectors.count, 9)
        for (tintA, alpha, want) in vectors {
            let resolved = NvSvgPaint.currentColor(alpha: alpha).resolve(tint: Rgba(r: 32, g: 96, b: 192, a: tintA))
            XCTAssertEqual(resolved, Rgba(r: 32, g: 96, b: 192, a: want))
        }
        XCTAssertEqual(NvSvgPaint.currentColor(alpha: 77).resolve(tint: nil), Rgba(r: 0, g: 0, b: 0, a: 77))
        XCTAssertTrue(model.hasCurrentColor)

        let second = model.shapes[1]
        XCTAssertEqual(second.fill, .currentColor(alpha: 255))
        XCTAssertNil(second.stroke)
        XCTAssertEqual(second.fillRule, .nonZero)
    }

    func testRejectsMalformedAndForgedPayloads() {
        let validWords = makeRichPictureWords()
        let validBytes = wordsToBytes(validWords)
        XCTAssertNotNil(NvSvgModel.decode(pictureBytes: validBytes))

        // Every truncation prefix fails.
        for cut in stride(from: 0, to: validBytes.count, by: 4) {
            XCTAssertNil(NvSvgModel.decode(pictureBytes: Array(validBytes.prefix(cut))), "cut \(cut)")
        }
        // Trailing bytes rejected.
        XCTAssertNil(NvSvgModel.decode(pictureBytes: validBytes + [0, 0, 0, 0]))

        // Forged hash rejected.
        var badHash = validWords
        badHash[1] ^= 1
        XCTAssertNil(NvSvgModel.decode(pictureBytes: wordsToBytes(badHash)))

        // Non-positive viewBox rejected even with matching hash.
        let zeroVb = encodeSvgPictureWords(opCount: 0, viewBox: (0, 0, 0, 24), opWords: [])
        XCTAssertNil(NvSvgModel.decode(pictureBytes: wordsToBytes(zeroVb)))

        // Unknown opcode rejected.
        let badOp = encodeSvgPictureWords(opCount: 1, viewBox: (0, 0, 24, 24), opWords: [99])
        XCTAssertNil(NvSvgModel.decode(pictureBytes: wordsToBytes(badOp)))

        // Dangling unpainted command rejected.
        let dangling = encodeSvgPictureWords(
            opCount: 1,
            viewBox: (0, 0, 24, 24),
            opWords: [NvSvgPictureOpcode.moveTo.rawValue, Float(1).bitPattern, Float(2).bitPattern]
        )
        XCTAssertNil(NvSvgModel.decode(pictureBytes: wordsToBytes(dangling)))

        // Non-canonical currentColor RGB bits rejected directly by generated validator.
        let badCurrentColor = encodeSvgPictureWords(
            opCount: 2,
            viewBox: (0, 0, 24, 24),
            opWords: [
                NvSvgPictureOpcode.close.rawValue,
                NvSvgPictureOpcode.paintPath.rawValue,
                NvSvgPicture.paintFill | NvSvgPicture.paintFillCurrentColor,
                0xFF00_0001,
                0,
                0,
            ]
        )
        XCTAssertEqual(NvSvgPicture.validate(wordsToBytes(badCurrentColor)), .invalidFlags)
        XCTAssertNil(NvSvgModel.decode(pictureBytes: wordsToBytes(badCurrentColor)))

        // Unknown paint flag bit rejected directly by generated validator.
        let badFlag = encodeSvgPictureWords(
            opCount: 2,
            viewBox: (0, 0, 24, 24),
            opWords: [
                NvSvgPictureOpcode.close.rawValue,
                NvSvgPictureOpcode.paintPath.rawValue,
                1 << 5,
                0,
                0,
                0,
            ]
        )
        XCTAssertEqual(NvSvgPicture.validate(wordsToBytes(badFlag)), .invalidFlags)
        XCTAssertNil(NvSvgModel.decode(pictureBytes: wordsToBytes(badFlag)))

        // Non-zero absent-paint words and dangling currentColor bits rejected.
        let nonZeroAbsentFill = encodeSvgPictureWords(
            opCount: 1,
            viewBox: (0, 0, 24, 24),
            opWords: [NvSvgPictureOpcode.paintPath.rawValue, 0, 0xFF00_00FF, 0, 0]
        )
        XCTAssertNil(NvSvgModel.decode(pictureBytes: wordsToBytes(nonZeroAbsentFill)))

        let nonZeroAbsentStroke = encodeSvgPictureWords(
            opCount: 1,
            viewBox: (0, 0, 24, 24),
            opWords: [NvSvgPictureOpcode.paintPath.rawValue, 0, 0, 0xFF00_00FF, 0]
        )
        XCTAssertNil(NvSvgModel.decode(pictureBytes: wordsToBytes(nonZeroAbsentStroke)))

        let absentFillCurrentColor = encodeSvgPictureWords(
            opCount: 1,
            viewBox: (0, 0, 24, 24),
            opWords: [NvSvgPictureOpcode.paintPath.rawValue, NvSvgModel.paintFillCurrentColorFlag, 0, 0, 0]
        )
        XCTAssertNil(NvSvgModel.decode(pictureBytes: wordsToBytes(absentFillCurrentColor)))

        let absentStrokeCurrentColor = encodeSvgPictureWords(
            opCount: 1,
            viewBox: (0, 0, 24, 24),
            opWords: [NvSvgPictureOpcode.paintPath.rawValue, NvSvgModel.paintStrokeCurrentColorFlag, 0, 0, 0]
        )
        XCTAssertNil(NvSvgModel.decode(pictureBytes: wordsToBytes(absentStrokeCurrentColor)))

        // Negative, NaN, and infinite strokeWidth rejected.
        for badWidth in [Float(-1.0), Float.nan, Float.infinity, -Float.infinity] {
            let badStroke = encodeSvgPictureWords(
                opCount: 1,
                viewBox: (0, 0, 24, 24),
                opWords: [
                    NvSvgPictureOpcode.paintPath.rawValue,
                    NvSvgModel.paintStrokeFlag,
                    0,
                    0xFF00_00FF,
                    badWidth.bitPattern,
                ]
            )
            XCTAssertNil(NvSvgModel.decode(pictureBytes: wordsToBytes(badStroke)))
        }
    }

    func testShapeAndCommandCaps() throws {
        // Exact maxShapes (4096) succeeds; maxShapes + 1 (4097) is rejected.
        var maxShapesOps: [UInt32] = []
        maxShapesOps.reserveCapacity(NvSvgModel.maxShapes * 5)
        for _ in 0..<NvSvgModel.maxShapes {
            maxShapesOps.append(contentsOf: [NvSvgPictureOpcode.paintPath.rawValue, 0, 0, 0, 0])
        }
        let okShapes = encodeSvgPictureWords(
            opCount: UInt32(NvSvgModel.maxShapes),
            viewBox: (0, 0, 10, 10),
            opWords: maxShapesOps
        )
        let decodedMaxShapes = try XCTUnwrap(NvSvgModel.decode(pictureBytes: wordsToBytes(okShapes)))
        XCTAssertEqual(decodedMaxShapes.shapes.count, NvSvgModel.maxShapes)

        maxShapesOps.append(contentsOf: [NvSvgPictureOpcode.paintPath.rawValue, 0, 0, 0, 0])
        let tooManyShapes = encodeSvgPictureWords(
            opCount: UInt32(NvSvgModel.maxShapes + 1),
            viewBox: (0, 0, 10, 10),
            opWords: maxShapesOps
        )
        XCTAssertNil(NvSvgModel.decode(pictureBytes: wordsToBytes(tooManyShapes)))

        // Exact maxCommandsPerShape (65536) succeeds; maxCommandsPerShape + 1 (65537) is rejected.
        var cmdOps = [UInt32](repeating: NvSvgPictureOpcode.close.rawValue, count: NvSvgModel.maxCommandsPerShape)
        cmdOps.append(contentsOf: [NvSvgPictureOpcode.paintPath.rawValue, 0, 0, 0, 0])
        let okCmds = encodeSvgPictureWords(
            opCount: UInt32(NvSvgModel.maxCommandsPerShape + 1),
            viewBox: (0, 0, 10, 10),
            opWords: cmdOps
        )
        let decodedMaxCmds = try XCTUnwrap(NvSvgModel.decode(pictureBytes: wordsToBytes(okCmds)))
        XCTAssertEqual(decodedMaxCmds.shapes[0].commands.count, NvSvgModel.maxCommandsPerShape)

        var tooManyCmdOps = [UInt32](repeating: NvSvgPictureOpcode.close.rawValue, count: NvSvgModel.maxCommandsPerShape + 1)
        tooManyCmdOps.append(contentsOf: [NvSvgPictureOpcode.paintPath.rawValue, 0, 0, 0, 0])
        let tooManyCmds = encodeSvgPictureWords(
            opCount: UInt32(NvSvgModel.maxCommandsPerShape + 2),
            viewBox: (0, 0, 10, 10),
            opWords: tooManyCmdOps
        )
        XCTAssertNil(NvSvgModel.decode(pictureBytes: wordsToBytes(tooManyCmds)))
    }

    func testSceneReaderDecodeZeroCopyPictureIdZeroAndTruncatedTableWords() throws {
        let schema = Key64(0x5647_0001)
        let pictureBytes = wordsToBytes(makeRichPictureWords())
        let pictureData = Data(pictureBytes)
        let tint = Rgba(r: 255, g: 128, b: 64, a: 255)
        let slot: UInt32 = 3
        let nodeIndex = 1
        let zeroPicNodeIndex = 2
        let unattachedNodeIndex = 3
        let nodeId = NodeId(index: UInt32(nodeIndex), generation: 0)
        let zeroPicNodeId = NodeId(index: UInt32(zeroPicNodeIndex), generation: 0)

        var nodeRows = [SvgTestNodeRow(), SvgTestNodeRow(), SvgTestNodeRow(), SvgTestNodeRow()]
        nodeRows[nodeIndex].flags = nodeRowFlagLive
        nodeRows[nodeIndex].table_set.0 = UInt32(1) << slot
        nodeRows[zeroPicNodeIndex].flags = nodeRowFlagLive
        nodeRows[zeroPicNodeIndex].table_set.0 = UInt32(1) << slot
        nodeRows[unattachedNodeIndex].flags = nodeRowFlagLive

        let rects = [SvgTestLayoutRect](repeating: SvgTestLayoutRect(), count: nodeRows.count)
        let tableWords: [UInt32] = [
            42,          // row 0 word 0: picture resource id
            0b11,        // row 0 word 1: tint present (bit 0) | mirrorDirectional (bit 1)
            tint.packed, // row 0 word 2: tint RGBA
            0,           // row 1 word 0: pictureId == 0 (must be rejected)
            0b00,        // row 1 word 1
            0,           // row 1 word 2
        ]
        let owners: [UInt32] = [nodeId.raw, zeroPicNodeId.raw]
        let dir: [UInt32] = [0]
        var pages = [UInt32](repeating: 0, count: Int(nvRowIndexPageLen))
        pages[nodeIndex] = 1
        pages[zeroPicNodeIndex] = 2
        let facts = SceneFactsTable<SvgTestSceneFact>(nodeCapacity: nodeRows.count) {
            SvgTestSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        try nodeRows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try tableWords.withUnsafeBufferPointer { twp in
                    try owners.withUnsafeBufferPointer { op in
                        try dir.withUnsafeBufferPointer { dp in
                            try pages.withUnsafeBufferPointer { pp in
                                var tv = SvgTestTableView(
                                    key_lo: NvSvgTables.Svg.key.lo,
                                    key_hi: NvSvgTables.Svg.key.hi,
                                    slot: slot,
                                    words: UInt32(NvSvgTables.Svg.words),
                                    row_count: 2,
                                    row_index_dir_len: UInt32(dir.count),
                                    row_index_page_count: 1,
                                    rows: twp.baseAddress,
                                    owners: op.baseAddress,
                                    row_index_dir: dp.baseAddress,
                                    row_index_pages: pp.baseAddress
                                )
                                try withUnsafePointer(to: &tv) { tvp in
                                    let view = SvgTestSceneView(
                                        schema_hash: schema.value,
                                        node_capacity: UInt32(nodeRows.count),
                                        table_count: 1,
                                        rows: rp.baseAddress,
                                        rects: rcp.baseAddress,
                                        tables: tvp,
                                        facts: UnsafePointer(facts.entries.baseAddress),
                                        fact_count: facts.count
                                    )
                                    let reader = try SceneReader.open(view, expectedSchema: schema)
                                    let decoded = try XCTUnwrap(NvSvgModel.decode(reader: reader, node: nodeIndex) { rid in
                                        rid == 42 ? pictureData : nil
                                    })
                                    XCTAssertEqual(decoded.tint, tint)
                                    XCTAssertTrue(decoded.mirrorDirectional)
                                    XCTAssertEqual(decoded.shapes.count, 2)

                                    // Zero-copy borrowed UnsafeRawBufferPointer overloads match Data overload.
                                    let zeroCopy = try XCTUnwrap(NvSvgModel.decode(reader: reader, node: nodeIndex) { rid, consume in
                                        guard rid == 42 else { return nil }
                                        return pictureBytes.withUnsafeBytes(consume)
                                    })
                                    XCTAssertEqual(zeroCopy, decoded)

                                    // Direct TableReader(table:row:) overloads (zero-copy and Data).
                                    let table = try XCTUnwrap(reader.table(key: NvSvgTables.Svg.key))
                                    let byRowZeroCopy = try XCTUnwrap(NvSvgModel.decode(table: table, row: 0) { rid, consume in
                                        guard rid == 42 else { return nil }
                                        return pictureBytes.withUnsafeBytes(consume)
                                    })
                                    XCTAssertEqual(byRowZeroCopy, decoded)
                                    let byRowData = try XCTUnwrap(NvSvgModel.decode(table: table, row: 0) { rid in
                                        rid == 42 ? pictureData : nil
                                    })
                                    XCTAssertEqual(byRowData, decoded)

                                    // pictureId == 0 is rejected without calling resourcePayload.
                                    var calledForZero = false
                                    XCTAssertNil(NvSvgModel.decode(reader: reader, node: zeroPicNodeIndex) { _, consume in
                                        calledForZero = true
                                        return pictureBytes.withUnsafeBytes(consume)
                                    })
                                    XCTAssertFalse(calledForZero)

                                    XCTAssertNil(NvSvgModel.decode(reader: reader, node: unattachedNodeIndex) { _ in pictureData })
                                    XCTAssertNil(NvSvgModel.decode(reader: reader, node: nodeIndex) { _ in nil })
                                }
                            }
                        }
                    }
                }
            }
        }

        // Truncated TableReader.words (< NvSvgTables.Svg.words) must be rejected.
        let shortWords: [UInt32] = [42, 0b10]
        shortWords.withUnsafeBufferPointer { swp in
            guard let shortTable = TableReader(
                key: NvSvgTables.Svg.key,
                slot: slot,
                words: NvSvgTables.Svg.words - 1,
                rowCount: 1,
                rows: swp
            ) else {
                XCTFail("failed to construct truncated TableReader")
                return
            }
            XCTAssertNil(NvSvgModel.decode(table: shortTable, row: 0) { rid, consume in
                rid == 42 ? pictureBytes.withUnsafeBytes(consume) : nil
            })
            XCTAssertNil(NvSvgModel.decode(table: shortTable, row: 0) { _ in pictureData })
        }
    }

    func testViewBoxTransformAndSwiftUIPathGeometry() throws {
        let vb = NvSvgViewBox(x: 0, y: 0, width: 20, height: 10)
        let wide = try XCTUnwrap(vb.aspectFitTransform(dstWidth: 100, dstHeight: 30))
        XCTAssertEqual(wide.scale, 3.0, accuracy: 1e-5)
        XCTAssertEqual(wide.offsetX, 20.0, accuracy: 1e-5)
        XCTAssertEqual(wide.offsetY, 0.0, accuracy: 1e-5)

        let tall = try XCTUnwrap(vb.aspectFitTransform(dstWidth: 40, dstHeight: 100))
        XCTAssertEqual(tall.scale, 2.0, accuracy: 1e-5)
        XCTAssertEqual(tall.offsetX, 0.0, accuracy: 1e-5)
        XCTAssertEqual(tall.offsetY, 40.0, accuracy: 1e-5)

        XCTAssertNil(vb.aspectFitTransform(dstWidth: 0, dstHeight: 10))
        XCTAssertNil(vb.aspectFitTransform(dstWidth: .nan, dstHeight: 10))
        XCTAssertNil(NvSvgViewBox(x: 0, y: 0, width: 0, height: 10).aspectFitTransform(dstWidth: 20, dstHeight: 20))

        #if canImport(SwiftUI)
        let cmds: [NvSvgPathCommand] = [
            .moveTo(x: 0, y: 0),
            .lineTo(x: 20, y: 0),
            .lineTo(x: 20, y: 10),
            .close,
        ]
        let path = NvSvgPathView.buildPath(commands: cmds, viewBox: vb, in: CGRect(x: 0, y: 0, width: 100, height: 30))
        XCTAssertFalse(path.isEmpty)
        XCTAssertEqual(path.boundingRect.minX, 20.0, accuracy: 1e-3)
        XCTAssertEqual(path.boundingRect.minY, 0.0, accuracy: 1e-3)
        XCTAssertEqual(path.boundingRect.width, 60.0, accuracy: 1e-3)
        XCTAssertEqual(path.boundingRect.height, 30.0, accuracy: 1e-3)

        let emptyRectPath = NvSvgPathView.buildPath(commands: cmds, viewBox: vb, in: .zero)
        XCTAssertTrue(emptyRectPath.isEmpty)

        let model = try XCTUnwrap(NvSvgModel.decode(pictureBytes: wordsToBytes(makeRichPictureWords())))
        let view = NvSvgPathView(model: model, tintOverride: .accentColor)
        XCTAssertEqual(view.model.shapes.count, 2)
        #endif
    }

    func testGradientPaintsDecodeFallbackInsteadOfTransparentBlack() throws {
        let firstFill = Rgba(r: 255, g: 64, b: 0, a: 255)
        let secondFill = Rgba(r: 0, g: 64, b: 255, a: 255)
        let firstStroke = Rgba(r: 0, g: 200, b: 100, a: 255)
        let secondStroke = Rgba(r: 200, g: 0, b: 100, a: 255)
        let ops: [UInt32] = [
            // Shape 0: gradient fill + gradient stroke (canonical 0 fill/stroke words).
            NvSvgPictureOpcode.beginLinearGradient.rawValue, 0, 0,
            Float(0).bitPattern, Float(0).bitPattern, Float(24).bitPattern, Float(0).bitPattern,
            Float(1).bitPattern, Float(0).bitPattern, Float(0).bitPattern, Float(1).bitPattern, Float(0).bitPattern, Float(0).bitPattern,
            NvSvgPictureOpcode.gradientStop.rawValue, Float(0).bitPattern, firstFill.packed,
            NvSvgPictureOpcode.gradientStop.rawValue, Float(1).bitPattern, secondFill.packed,
            NvSvgPictureOpcode.beginRadialGradient.rawValue, 1, 0,
            Float(12).bitPattern, Float(12).bitPattern, Float(10).bitPattern, Float(12).bitPattern, Float(12).bitPattern, Float(0).bitPattern,
            Float(1).bitPattern, Float(0).bitPattern, Float(0).bitPattern, Float(1).bitPattern, Float(0).bitPattern, Float(0).bitPattern,
            NvSvgPictureOpcode.gradientStop.rawValue, Float(0).bitPattern, firstStroke.packed,
            NvSvgPictureOpcode.gradientStop.rawValue, Float(1).bitPattern, secondStroke.packed,
            NvSvgPictureOpcode.moveTo.rawValue, Float(0).bitPattern, Float(0).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(24).bitPattern, Float(24).bitPattern,
            NvSvgPictureOpcode.paintPath.rawValue,
            NvSvgModel.paintFillFlag | NvSvgModel.paintFillGradientFlag | NvSvgModel.paintStrokeFlag | NvSvgModel.paintStrokeGradientFlag,
            0, 0, Float(2).bitPattern,
            // Shape 1: gradient flag with < 2 stops must decode as nil (NOT transparent black).
            NvSvgPictureOpcode.moveTo.rawValue, Float(1).bitPattern, Float(1).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(5).bitPattern, Float(5).bitPattern,
            NvSvgPictureOpcode.paintPath.rawValue,
            NvSvgModel.paintFillFlag | NvSvgModel.paintFillGradientFlag,
            0, 0, Float(0).bitPattern,
        ]
        let words = encodeSvgPictureWords(opCount: 12, viewBox: (0, 0, 24, 24), opWords: ops)
        let model = try XCTUnwrap(NvSvgModel.decode(pictureBytes: wordsToBytes(words)))
        XCTAssertEqual(model.shapes.count, 2)
        XCTAssertEqual(model.shapes[0].fill, .gradient(fallback: firstFill))
        XCTAssertTrue(model.shapes[0].fill?.isGradient == true)
        XCTAssertEqual(model.shapes[0].fill?.resolve(tint: nil), firstFill)
        XCTAssertEqual(model.shapes[0].stroke, .gradient(fallback: firstStroke))
        XCTAssertTrue(model.shapes[0].stroke?.isGradient == true)
        XCTAssertNil(model.shapes[1].fill)
    }
}
