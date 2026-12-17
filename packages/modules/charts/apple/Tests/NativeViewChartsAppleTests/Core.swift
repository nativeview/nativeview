import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewChartsApple
#if canImport(SwiftUI) && canImport(Charts)
import SwiftUI
#endif

// MARK: - Minimal SceneViewABI test fixtures

private struct ChartTestNodeRow: NodeRowABI {
    var table_set: (UInt32, UInt32, UInt32, UInt32) = (0, 0, 0, 0)
    var parent: UInt32 = 0
    var child_off: UInt32 = 0
    var child_len: UInt32 = 0
    var generation: UInt8 = 0
    var primary_slot: UInt8 = primarySlotNone
    var effects: UInt8 = 0
    var flags: UInt8 = 0
}
private struct ChartTestLayoutRect: LayoutRectABI { var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0 }
private struct ChartTestScrollOffset: ScrollOffsetABI { var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0 }
private struct ChartTestTextRun: TextRunABI {
    var text_off: UInt32 = 0; var text_len: UInt32 = 0; var node_id: UInt32 = 0
    var color: UInt32 = 0; var background: UInt32 = 0; var font_size: Float = 0
    var letter_spacing: Float = 0; var line_height: Float = 0; var font_family_off: UInt32 = 0
    var font_family_len: UInt32 = 0; var font_weight: UInt16 = 400; var line_height_unit: UInt8 = 0
    var font_style: UInt8 = 0; var text_decoration: UInt8 = 0; var run_flags: UInt8 = 0
    var font_variations: UInt32 = 0; var font_var_off: UInt16 = 0; var font_var_len: UInt16 = 0
    var font_features: UInt32 = 0; var font_feat_off: UInt16 = 0; var font_feat_len: UInt16 = 0; var baseline_shift: Float = 0
}
private struct ChartTestParagraphSpan: ParagraphSpanABI {
    var owner_node_id: UInt32 = 0; var text_off: UInt32 = 0; var text_len: UInt32 = 0
    var run_off: UInt32 = 0; var run_len: UInt32 = 0; var max_lines: UInt32 = 0
    var text_align: UInt8 = 0; var white_space: UInt8 = 0; var word_break: UInt8 = 0
    var overflow_wrap: UInt8 = 0; var base_direction: UInt8 = 0; var flags: UInt8 = 0
}
private struct ChartTestOverlayItem: OverlayItemABI {
    var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0
    var flags: UInt16 = 0; var layer: UInt8 = 0; var _pad: UInt8 = 0
    var backdrop_color: UInt32 = 0; var anchor_node_id: UInt32 = 0
}
private struct ChartTestSceneFact: SceneFactABI {
    var fact_id: UInt64; var stride: UInt32; var count: UInt32; var data: UnsafePointer<UInt8>!
}
private struct ChartTestTableView: TableViewABI {
    var key_lo: UInt32; var key_hi: UInt32; var slot: UInt32; var words: UInt32
    var row_count: UInt32; var dirty_count: UInt32 = 0; var detached_count: UInt32 = 0
    var row_index_dir_len: UInt32; var row_index_page_count: UInt32
    var rows: UnsafePointer<UInt32>!; var owners: UnsafePointer<UInt32>!
    var dirty_owners: UnsafePointer<UInt32>! = nil; var detached_owners: UnsafePointer<UInt32>! = nil
    var row_index_dir: UnsafePointer<UInt32>!; var row_index_pages: UnsafePointer<UInt32>!
}
private struct ChartTestSceneView: SceneViewABI {
    typealias Row = ChartTestNodeRow; typealias Rect = ChartTestLayoutRect; typealias Table = ChartTestTableView
    typealias Scroll = ChartTestScrollOffset; typealias ParagraphSpan = ChartTestParagraphSpan
    typealias TextRun = ChartTestTextRun
    typealias OverlayItem = ChartTestOverlayItem; typealias Fact = ChartTestSceneFact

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

// MARK: - Rust-exact ChartSpec / ChartPalette binary encoder helpers for tests

private func appendStrWords(_ text: String, to out: inout [UInt32]) {
    let utf8 = Array(text.utf8)
    out.append(UInt32(utf8.count))
    let paddedLen = ((utf8.count + 3) >> 2) * 4
    var i = 0
    while i < paddedLen {
        let b0 = i < utf8.count ? UInt32(utf8[i]) : 0
        let b1 = (i + 1) < utf8.count ? UInt32(utf8[i + 1]) : 0
        let b2 = (i + 2) < utf8.count ? UInt32(utf8[i + 2]) : 0
        let b3 = (i + 3) < utf8.count ? UInt32(utf8[i + 3]) : 0
        out.append(b0 | (b1 << 8) | (b2 << 16) | (b3 << 24))
        i += 4
    }
}

private func encodeChartSpecBytes(
    kind: NvChartKind,
    flags: UInt32 = NvChartSpecModel.flagShowGrid | NvChartSpecModel.flagShowAxes,
    yScale: NvAxisScale = .linear,
    yFormat: NvAxisFormat = .auto,
    weighting: NvTreemapWeighting = .sqrt,
    yMin: Float = 0,
    yMax: Float = 0,
    opCount: UInt32,
    opWords: [UInt32]
) -> [UInt8] {
    var body: [UInt32] = [
        UInt32(kind.rawValue),
        flags,
        UInt32(yScale.rawValue),
        UInt32(yFormat.rawValue),
        UInt32(weighting.rawValue),
        yMin.bitPattern,
        yMax.bitPattern,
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
    return wordsToBytes(words)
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

private func encodePaletteBytes(_ palette: NvChartPalette) -> [UInt8] {
    let words: [UInt32] = [
        palette.bg.packed,
        palette.surface.packed,
        palette.grid.packed,
        palette.axis.packed,
        palette.text.packed,
        palette.textMuted.packed,
        palette.focus.packed,
        palette.threshold.packed,
        palette.series[0].packed,
        palette.series[1].packed,
        palette.series[2].packed,
        palette.series[3].packed,
        palette.series[4].packed,
        palette.series[5].packed,
    ]
    return wordsToBytes(words)
}

// MARK: - Test Suite

final class NativeViewChartsAppleTests: XCTestCase {
    private func makeLineBytes() -> [UInt8] {
        var ops: [UInt32] = []
        var count: UInt32 = 0

        func axisLabel(_ axis: UInt32, _ idx: UInt32, _ text: String) {
            ops.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, axis, idx])
            appendStrWords(text, to: &ops)
            count += 1
        }
        axisLabel(NvChartSpecModel.axisXTitle, 0, "Month")
        axisLabel(NvChartSpecModel.axisYTitle, 0, "Coverage")
        for (i, label) in ["Jan", "Feb", "Mar", "Apr"].enumerated() {
            axisLabel(NvChartSpecModel.axisX, UInt32(i), label)
        }
        // Series 0 with area_fill
        ops.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, 0, 0, NvChartSpecModel.seriesFlagAreaFill])
        appendStrWords("L2+", to: &ops)
        count += 1
        for (i, y) in [Float(20), 45, 72, 88].enumerated() {
            ops.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(i).bitPattern, y.bitPattern])
            appendStrWords("", to: &ops)
            count += 1
        }
        // Series 1 dashed
        ops.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, 1, 1, NvChartSpecModel.seriesFlagDashed])
        appendStrWords("L3+", to: &ops)
        count += 1
        for (i, y) in [Float(5), 12, 28, 40].enumerated() {
            ops.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 1, Float(i).bitPattern, y.bitPattern])
            appendStrWords("", to: &ops)
            count += 1
        }
        // Threshold reference line
        ops.append(contentsOf: [
            NvChartSpecOpcode.referenceLine.rawValue,
            NvChartSpecModel.axisY,
            Float(80).bitPattern,
            UInt32(NvChartColorSlot.threshold.rawValue),
            NvChartSpecModel.refLineFlagDashed,
        ])
        appendStrWords("Target 80%", to: &ops)
        count += 1

        let flags = NvChartSpecModel.flagShowGrid
            | NvChartSpecModel.flagShowAxes
            | NvChartSpecModel.flagShowLegend
            | NvChartSpecModel.flagHasYMin
            | NvChartSpecModel.flagHasYMax
        return encodeChartSpecBytes(
            kind: .line,
            flags: flags,
            yScale: .linear,
            yFormat: .percent,
            yMin: 0,
            yMax: 100,
            opCount: count,
            opWords: ops
        )
    }

    private func makeTreemapBytes() -> [UInt8] {
        var ops: [UInt32] = []
        var count: UInt32 = 0
        ops.append(contentsOf: [NvChartSpecOpcode.treemapGroup.rawValue, 0, 0, 0])
        appendStrWords("Core", to: &ops)
        count += 1
        ops.append(contentsOf: [NvChartSpecOpcode.treemapTile.rawValue, 0, Float(100).bitPattern, 1, 0])
        appendStrWords("store", to: &ops)
        appendStrWords("L2", to: &ops)
        count += 1
        ops.append(contentsOf: [
            NvChartSpecOpcode.treemapTile.rawValue,
            0,
            Float(16).bitPattern,
            2,
            NvChartSpecModel.tileFlagHatched,
        ])
        appendStrWords("legacy", to: &ops)
        appendStrWords("L1", to: &ops)
        count += 1

        ops.append(contentsOf: [NvChartSpecOpcode.treemapGroup.rawValue, 1, 3, 0])
        appendStrWords("Modules", to: &ops)
        count += 1
        ops.append(contentsOf: [NvChartSpecOpcode.treemapTile.rawValue, 1, Float(49).bitPattern, 0, 0])
        appendStrWords("charts", to: &ops)
        appendStrWords("L2", to: &ops)
        count += 1

        return encodeChartSpecBytes(kind: .treemap, flags: 0, weighting: .sqrt, opCount: count, opWords: ops)
    }

    private func makeHeatmapBytes() -> [UInt8] {
        var ops: [UInt32] = []
        var count: UInt32 = 0
        for (i, lbl) in ["Web", "Skia", "Apple"].enumerated() {
            ops.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisX, UInt32(i)])
            appendStrWords(lbl, to: &ops)
            count += 1
        }
        for (i, lbl) in ["Charts", "Gauge"].enumerated() {
            ops.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisY, UInt32(i)])
            appendStrWords(lbl, to: &ops)
            count += 1
        }
        let cells: [(UInt32, UInt32, Float, UInt32, String)] = [
            (0, 0, 2, 1, "L2"),
            (0, 1, 2, 1, "L2"),
            (0, 2, 2, 1, "L2"),
            (1, 0, 1, 2, "L1"),
        ]
        for (r, c, v, slot, lbl) in cells {
            ops.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, r, c, v.bitPattern, slot, 0])
            appendStrWords(lbl, to: &ops)
            count += 1
        }
        return encodeChartSpecBytes(kind: .heatmap, flags: 0, opCount: count, opWords: ops)
    }

    func testDecodeAllSevenChartKinds() throws {
        // Line
        let line = try XCTUnwrap(NvChartSpecModel.decode(bytes: makeLineBytes()))
        let sendableCheck: any Sendable = line
        XCTAssertNotNil(sendableCheck)
        XCTAssertEqual(line.kind, .line)
        XCTAssertTrue(line.showLegend)
        XCTAssertEqual(line.yFormat, .percent)
        XCTAssertEqual(line.yMin, 0)
        XCTAssertEqual(line.yMax, 100)
        XCTAssertEqual(line.xTitle, "Month")
        XCTAssertEqual(line.yTitle, "Coverage")
        XCTAssertEqual(line.xLabels, ["Jan", "Feb", "Mar", "Apr"])
        XCTAssertEqual(line.series.count, 2)
        XCTAssertTrue(line.series[0].areaFill)
        XCTAssertTrue(line.series[1].dashed)
        XCTAssertEqual(line.referenceLines.count, 1)
        XCTAssertEqual(line.referenceLines[0].label, "Target 80%")

        // Bar, StackedBar, Area, Sparkline
        for kind in [NvChartKind.bar, .stackedBar, .area, .sparkline] {
            var ops: [UInt32] = [NvChartSpecOpcode.seriesMeta.rawValue, 0, 2, 0]
            appendStrWords("Metric", to: &ops)
            ops.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(42.5).bitPattern])
            appendStrWords("Q1", to: &ops)
            let bytes = encodeChartSpecBytes(
                kind: kind,
                flags: kind == .bar ? (NvChartSpecModel.flagHorizontal | NvChartSpecModel.flagShowAxes) : 0,
                yScale: kind == .area ? .log10 : .linear,
                yFormat: kind == .bar ? .durationNs : .bytes,
                opCount: 2,
                opWords: ops
            )
            let decoded = try XCTUnwrap(NvChartSpecModel.decode(bytes: bytes))
            XCTAssertEqual(decoded.kind, kind)
            XCTAssertEqual(decoded.series.count, 1)
            XCTAssertEqual(decoded.series[0].points[0].y, 42.5)
            XCTAssertEqual(decoded.series[0].points[0].label, "Q1")
        }

        // Treemap
        let treemap = try XCTUnwrap(NvChartSpecModel.decode(bytes: makeTreemapBytes()))
        XCTAssertEqual(treemap.kind, .treemap)
        XCTAssertEqual(treemap.weighting, .sqrt)
        XCTAssertEqual(treemap.treemapGroups.count, 2)
        XCTAssertEqual(treemap.treemapGroups[0].items.count, 2)
        XCTAssertTrue(treemap.treemapGroups[0].items[1].hatched)
        XCTAssertEqual(treemap.treemapGroups[0].items[1].detail, "L1")

        // Heatmap
        let heatmap = try XCTUnwrap(NvChartSpecModel.decode(bytes: makeHeatmapBytes()))
        XCTAssertEqual(heatmap.kind, .heatmap)
        XCTAssertEqual(heatmap.xLabels, ["Web", "Skia", "Apple"])
        XCTAssertEqual(heatmap.yLabels, ["Charts", "Gauge"])
        XCTAssertEqual(heatmap.heatmapCells.count, 4)
        XCTAssertEqual(heatmap.heatmapCells[3].label, "L1")
    }

    func testRejectsMalformedBuffers() {
        let valid = makeLineBytes()
        XCTAssertNotNil(NvChartSpecModel.decode(bytes: valid))

        // Every truncation fails.
        for cut in stride(from: 0, to: valid.count, by: 4) {
            XCTAssertNil(NvChartSpecModel.decode(bytes: Array(valid.prefix(cut))), "cut \(cut)")
        }
        // Trailing word fails.
        XCTAssertNil(NvChartSpecModel.decode(bytes: valid + [0, 0, 0, 0]))
        // Spoofed hash fails.
        var badHash = valid
        badHash[4] ^= 1
        XCTAssertNil(NvChartSpecModel.decode(bytes: badHash))
        // Unknown header flag bit fails.
        let badFlags = encodeChartSpecBytes(kind: .bar, flags: 1 << 7, opCount: 0, opWords: [])
        XCTAssertNil(NvChartSpecModel.decode(bytes: badFlags))
        // Invalid ChartKind fails (valid hash, out-of-range enum).
        var badKindWords: [UInt32] = [0, 0, 0, 99, 0, 0, 0, 0, 0, 0]
        var h = Xxh64Hasher(seed: 0)
        for w in badKindWords[3...] { h.update(u32: w) }
        let d = h.digest()
        badKindWords[1] = UInt32(truncatingIfNeeded: d)
        badKindWords[2] = UInt32(truncatingIfNeeded: d >> 32)
        XCTAssertNil(NvChartSpecModel.decode(bytes: wordsToBytes(badKindWords)))
        // NaN y_min fails.
        let nanMin = encodeChartSpecBytes(kind: .line, yMin: .nan, opCount: 0, opWords: [])
        XCTAssertNil(NvChartSpecModel.decode(bytes: nanMin))
        // Negative treemap tile weight fails.
        var negTile: [UInt32] = [NvChartSpecOpcode.treemapTile.rawValue, 0, Float(-5).bitPattern, 0, 0]
        appendStrWords("bad", to: &negTile)
        appendStrWords("", to: &negTile)
        XCTAssertNil(NvChartSpecModel.decode(bytes: encodeChartSpecBytes(kind: .treemap, opCount: 1, opWords: negTile)))
        // Unknown opcode fails.
        XCTAssertNil(NvChartSpecModel.decode(bytes: encodeChartSpecBytes(kind: .bar, opCount: 1, opWords: [999])))
    }

    func testPaletteDecodeAndSlotResolution() throws {
        let lightBytes = encodePaletteBytes(.defaultLight)
        XCTAssertEqual(lightBytes.count, NvChartPalette.byteCount)
        let decoded = try XCTUnwrap(NvChartPalette.decode(bytes: lightBytes))
        XCTAssertEqual(decoded, .defaultLight)
        XCTAssertEqual(decoded.color(.bg), NvChartPalette.defaultLight.bg)
        XCTAssertEqual(decoded.color(.threshold), NvChartPalette.defaultLight.threshold)
        XCTAssertEqual(decoded.color(.series0), NvChartPalette.defaultLight.series[0])
        XCTAssertEqual(decoded.color(.series5), NvChartPalette.defaultLight.series[5])
        // Wrong length rejected.
        XCTAssertNil(NvChartPalette.decode(bytes: Array(lightBytes.dropLast(4))))
    }

    func testTreemapSquarifiedLayoutAndAxisFormatting() throws {
        let spec = try XCTUnwrap(NvChartSpecModel.decode(bytes: makeTreemapBytes()))
        let layout = NvChartLayout.computeTreemap(spec: spec, refWidth: 640, refHeight: 360)
        XCTAssertEqual(layout.groups.count, 2)
        XCTAssertEqual(layout.tiles.count, 3)
        for g in layout.groups {
            XCTAssertGreaterThanOrEqual(g.rect.x, 0)
            XCTAssertGreaterThanOrEqual(g.rect.y, 0)
            XCTAssertLessThanOrEqual(g.rect.x + g.rect.w, 1.001)
            XCTAssertLessThanOrEqual(g.rect.y + g.rect.h, 1.001)
        }
        XCTAssertTrue(layout.tiles.contains { $0.hatched && $0.label == "legacy" })

        XCTAssertEqual(NvAxisFormat.percent.format(85), "85%")
        XCTAssertEqual(NvAxisFormat.durationNs.format(500), "500ns")
        XCTAssertEqual(NvAxisFormat.durationNs.format(2_500), "2.5µs")
        XCTAssertEqual(NvAxisFormat.durationNs.format(1_500_000), "1.5ms")
        XCTAssertEqual(NvAxisFormat.bytes.format(4096), "4KB")
        XCTAssertEqual(NvAxisFormat.bytes.format(2_097_152), "2MB")
    }

    func testSceneReaderDecodeChartTableAndSwiftUIViewInstantiation() throws {
        let schema = Key64(0x4348_5254)
        let specBytes = makeLineBytes()
        let palBytes = encodePaletteBytes(.defaultLight)
        let titleText = "Maturity Trend"
        let ariaText = "L2+ module maturity over time"
        let textBytes = Array((titleText + ariaText).utf8)
        let titleLen = UInt32(titleText.utf8.count)
        let ariaOff = titleLen
        let ariaLen = UInt32(ariaText.utf8.count)

        let slot: UInt32 = 2
        let nodeIdx = 1
        let nodeId = NodeId(index: UInt32(nodeIdx), generation: 0)
        var rows = [ChartTestNodeRow(), ChartTestNodeRow()]
        rows[nodeIdx].flags = nodeRowFlagLive
        rows[nodeIdx].table_set.0 = UInt32(1) << slot
        let rects = [ChartTestLayoutRect](repeating: ChartTestLayoutRect(), count: rows.count)
        // `nv.chart` sparse row (9 words): events=0, spec=11, palette=12, title=(0, len), aria=(off, len),
        // selectedGroup=Some(2), selectedItem=Some(5) (bit0Present encoding: (v << 1) | 1).
        let tableWords: [UInt32] = [0, 11, 12, 0, titleLen, ariaOff, ariaLen, (2 << 1) | 1, (5 << 1) | 1]
        let owners: [UInt32] = [nodeId.raw]
        let dir: [UInt32] = [0]
        var pages = [UInt32](repeating: 0, count: Int(nvRowIndexPageLen))
        pages[nodeIdx] = 1
        let facts = SceneFactsTable<ChartTestSceneFact>(nodeCapacity: rows.count) {
            ChartTestSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        var decodedModel: NvChartModel?
        try rows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try tableWords.withUnsafeBufferPointer { twp in
                    try owners.withUnsafeBufferPointer { op in
                        try dir.withUnsafeBufferPointer { dp in
                            try pages.withUnsafeBufferPointer { pp in
                                try textBytes.withUnsafeBufferPointer { tbp in
                                    var tv = ChartTestTableView(
                                        key_lo: NvChartsTables.Chart.key.lo,
                                        key_hi: NvChartsTables.Chart.key.hi,
                                        slot: slot,
                                        words: UInt32(NvChartsTables.Chart.words),
                                        row_count: 1,
                                        row_index_dir_len: 1,
                                        row_index_page_count: 1,
                                        rows: twp.baseAddress,
                                        owners: op.baseAddress,
                                        row_index_dir: dp.baseAddress,
                                        row_index_pages: pp.baseAddress
                                    )
                                    try withUnsafePointer(to: &tv) { tvp in
                                        let view = ChartTestSceneView(
                                            schema_hash: schema.value,
                                            node_capacity: UInt32(rows.count),
                                            text_slab_len: UInt32(textBytes.count),
                                            table_count: 1,
                                            rows: rp.baseAddress,
                                            rects: rcp.baseAddress,
                                            text_slab: tbp.baseAddress,
                                            tables: tvp,
                                            facts: UnsafePointer(facts.entries.baseAddress),
                                            fact_count: facts.count
                                        )
                                        let reader = try SceneReader.open(view, expectedSchema: schema)
                                        decodedModel = NvChartModel.decode(reader: reader, node: nodeIdx) { rid in
                                            if rid == 11 { return Data(specBytes) }
                                            if rid == 12 { return Data(palBytes) }
                                            return nil
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let model = try XCTUnwrap(decodedModel)
        XCTAssertEqual(model.title, titleText)
        XCTAssertEqual(model.ariaLabel, ariaText)
        XCTAssertEqual(model.palette, .defaultLight)
        XCTAssertEqual(model.spec.kind, .line)
        XCTAssertEqual(model.selected, NvChartSelection(groupIdx: 2, itemIdx: 5))

        #if canImport(SwiftUI) && canImport(Charts)
        let lineView = NvChartView(model: model)
        XCTAssertEqual(lineView.model.title, titleText)

        let treemapSpec = try XCTUnwrap(NvChartSpecModel.decode(bytes: makeTreemapBytes()))
        let treemapView = NvChartView(model: NvChartModel(spec: treemapSpec, title: "Modules"))
        XCTAssertEqual(treemapView.model.spec.kind, .treemap)

        let heatmapSpec = try XCTUnwrap(NvChartSpecModel.decode(bytes: makeHeatmapBytes()))
        let heatmapView = NvChartView(model: NvChartModel(spec: heatmapSpec, title: "Coverage"))
        XCTAssertEqual(heatmapView.model.spec.kind, .heatmap)

        #if canImport(Accessibility)
        let axDesc = NvChartAXDescriptor(model: model).makeChartDescriptor()
        XCTAssertEqual(axDesc.title, titleText)
        XCTAssertEqual(axDesc.series.count, 2)
        #endif
        #endif
    }
}
