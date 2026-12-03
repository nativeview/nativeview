import Foundation
import NveHost
import XCTest
@testable import NveGaugeApple
#if canImport(SwiftUI)
import SwiftUI
#endif

private struct GaugeTestNodeRow: NodeRowABI {
    var table_set: (UInt32, UInt32, UInt32, UInt32) = (0, 0, 0, 0)
    var parent: UInt32 = 0; var child_off: UInt32 = 0; var child_len: UInt32 = 0
    var generation: UInt8 = 0; var primary_slot: UInt8 = primarySlotNone; var effects: UInt8 = 0; var flags: UInt8 = 0
}
private struct GaugeTestLayoutRect: LayoutRectABI { var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0 }
private struct GaugeTestScrollOffset: ScrollOffsetABI { var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0 }
private struct GaugeTestTextRun: TextRunABI {
    var text_off: UInt32 = 0; var text_len: UInt32 = 0; var node_id: UInt32 = 0
    var color: UInt32 = 0; var background: UInt32 = 0; var font_size: Float = 0
    var letter_spacing: Float = 0; var line_height: Float = 0; var font_family_off: UInt32 = 0
    var font_family_len: UInt32 = 0; var font_weight: UInt16 = 400; var line_height_unit: UInt8 = 0
    var font_style: UInt8 = 0; var text_decoration: UInt8 = 0; var vertical_align: UInt8 = 0; var run_flags: UInt8 = 0
}
private struct GaugeTestParagraphSpan: ParagraphSpanABI {
    var owner_node_id: UInt32 = 0; var text_off: UInt32 = 0; var text_len: UInt32 = 0
    var run_off: UInt32 = 0; var run_len: UInt32 = 0; var max_lines: UInt32 = 0
    var text_align: UInt8 = 0; var white_space: UInt8 = 0; var word_break: UInt8 = 0
    var overflow_wrap: UInt8 = 0; var base_direction: UInt8 = 0; var flags: UInt8 = 0
}
private struct GaugeTestTableCommand: TableCommandABI {
    var table_key_lo: UInt32 = 0; var table_key_hi: UInt32 = 0; var node: UInt32 = 0
    var op: UInt32 = 0; var payload_off: UInt32 = 0; var payload_len: UInt32 = 0
}
private struct GaugeTestOverlayItem: OverlayItemABI {
    var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0
    var flags: UInt16 = 0; var layer: UInt8 = 0; var _pad: UInt8 = 0
    var backdrop_color: UInt32 = 0; var anchor_node_id: UInt32 = 0
}
private struct GaugeTestSceneFact: SceneFactABI {
    var fact_id: UInt64; var stride: UInt32; var count: UInt32; var data: UnsafePointer<UInt8>!
}
private struct GaugeTestTableView: TableViewABI {
    var key_lo: UInt32; var key_hi: UInt32; var slot: UInt32; var words: UInt32
    var row_count: UInt32; var dirty_count: UInt32 = 0; var detached_count: UInt32 = 0
    var row_index_dir_len: UInt32; var row_index_page_count: UInt32
    var rows: UnsafePointer<UInt32>!; var owners: UnsafePointer<UInt32>!
    var dirty_owners: UnsafePointer<UInt32>! = nil; var detached_owners: UnsafePointer<UInt32>! = nil
    var row_index_dir: UnsafePointer<UInt32>!; var row_index_pages: UnsafePointer<UInt32>!
}
private struct GaugeTestSceneView: SceneViewABI {
    typealias Row = GaugeTestNodeRow; typealias Rect = GaugeTestLayoutRect; typealias Table = GaugeTestTableView
    typealias Scroll = GaugeTestScrollOffset; typealias ParagraphSpan = GaugeTestParagraphSpan
    typealias TextRun = GaugeTestTextRun; typealias TableCommand = GaugeTestTableCommand
    typealias OverlayItem = GaugeTestOverlayItem; typealias Fact = GaugeTestSceneFact

    var schema_hash: UInt64; var frame_id: UInt64 = 1; var node_capacity: UInt32
    var dirty_count: UInt32 = 0; var removed_count: UInt32 = 0; var text_slab_len: UInt32
    var children_slab_len: UInt32 = 0; var table_count: UInt32; var scroll_count: UInt32 = 0
    var scene_epoch: UInt32 = 1; var dirty_resource_count: UInt32 = 0; var moved_count: UInt32 = 0
    var paragraph_count: UInt32 = 0; var paragraph_run_count: UInt32 = 0; var paragraph_text_len: UInt32 = 0
    var command_count: UInt32 = 0; var command_bytes_len: UInt32 = 0; var overlay_count: UInt32 = 0
    var rows: UnsafePointer<Row>!; var rects: UnsafePointer<Rect>!
    var text_slab: UnsafePointer<UInt8>!; var children_slab: UnsafePointer<UInt32>! = nil
    var dirty_indices: UnsafePointer<UInt32>! = nil; var removed_ids: UnsafePointer<UInt32>! = nil
    var tables: UnsafePointer<Table>!; var scroll_offsets: UnsafePointer<Scroll>! = nil
    var dirty_resources: UnsafePointer<UInt32>! = nil; var moved_indices: UnsafePointer<UInt32>! = nil
    var node_to_paragraph: UnsafePointer<UInt32>! = nil; var paragraphs: UnsafePointer<ParagraphSpan>! = nil
    var paragraph_runs: UnsafePointer<TextRun>! = nil; var paragraph_text: UnsafePointer<UInt8>! = nil
    var commands: UnsafePointer<TableCommand>! = nil; var command_bytes: UnsafePointer<UInt8>! = nil
    var overlays: UnsafePointer<OverlayItem>! = nil; var facts: UnsafePointer<Fact>!; var fact_count: UInt32
}

final class NveGaugeAppleTests: XCTestCase {
    func testNormalizeMatchesRustEdgeCases() {
        XCTAssertEqual(NveGaugeModel.normalize(value: 50, min: 0, max: 100), 0.5, accuracy: 1e-9)
        XCTAssertEqual(NveGaugeModel.normalize(value: -10, min: 0, max: 100), 0.0)
        XCTAssertEqual(NveGaugeModel.normalize(value: 150, min: 0, max: 100), 1.0)
        XCTAssertEqual(NveGaugeModel.normalize(value: 0, min: -50, max: 50), 0.5, accuracy: 1e-9)

        // Degenerate ranges & non-finite inputs always clamp to +0.0.
        XCTAssertEqual(NveGaugeModel.normalize(value: 5, min: 10, max: 10), 0.0)
        XCTAssertEqual(NveGaugeModel.normalize(value: 5, min: 20, max: 10), 0.0)
        XCTAssertEqual(NveGaugeModel.normalize(value: .nan, min: 0, max: 1), 0.0)
        XCTAssertEqual(NveGaugeModel.normalize(value: 0.5, min: .nan, max: 1), 0.0)
        XCTAssertEqual(NveGaugeModel.normalize(value: 0.5, min: 0, max: .nan), 0.0)
        XCTAssertEqual(NveGaugeModel.normalize(value: .infinity, min: 0, max: 1), 0.0)
        XCTAssertEqual(NveGaugeModel.normalize(value: -.infinity, min: 0, max: 1), 0.0)
        XCTAssertEqual(NveGaugeModel.normalize(value: 0.5, min: -.infinity, max: 1), 0.0)
        XCTAssertEqual(NveGaugeModel.normalize(value: 0.5, min: 0, max: .infinity), 0.0)

        // Extreme finite bounds do not overflow.
        let extreme = NveGaugeModel.normalize(value: 0, min: -Float.greatestFiniteMagnitude, max: Float.greatestFiniteMagnitude)
        XCTAssertEqual(extreme, 0.5, accuracy: 1e-6)

        // -0.0 normalizes strictly to +0.0.
        let negZero = NveGaugeModel.normalize(value: -0.0, min: 0, max: 1)
        XCTAssertEqual(negZero, 0.0)
        XCTAssertEqual(negZero.sign, .plus)

        // Subnormal values work cleanly.
        let subMax = Float.leastNormalMagnitude * 0.5
        let subVal = subMax * 0.5
        XCTAssertEqual(NveGaugeModel.normalize(value: subVal, min: 0, max: subMax), 0.5, accuracy: 1e-6)
    }

    func testDecodeAllStylesDefaultsAndLabelsFromSceneReader() throws {
        let schema = Key64(0x6A06_E001)
        let textBytes = Array("Battery72%".utf8)
        let tint = Rgba(r: 52, g: 199, b: 89, a: 255)
        let slot: UInt32 = 2

        // Nodes 1..5 carry rows: 1=defaults, 2=circular, 3=circularCapacity, 4=linear, 5=linearCapacity. Node 6 unattached.
        var nodeRows = [GaugeTestNodeRow](repeating: GaugeTestNodeRow(), count: 7)
        for i in 1...6 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 5 {
                nodeRows[i].table_set.0 = UInt32(1) << slot
            }
        }
        let rects = [GaugeTestLayoutRect](repeating: GaugeTestLayoutRect(), count: nodeRows.count)

        func encodeRow(
            value: Float, min: Float, max: Float, style: NveGaugeStyle,
            label: (UInt32, UInt32), valueText: (UInt32, UInt32), tint: Rgba?
        ) -> [UInt32] {
            let word3 = style.rawValue | (tint != nil ? (1 << 2) : 0)
            return [
                value.bitPattern, min.bitPattern, max.bitPattern, word3,
                label.0, label.1, valueText.0, valueText.1, tint?.packed ?? 0,
            ]
        }

        var tableWords: [UInt32] = []
        tableWords.append(contentsOf: NveModuleTables.Gauge.defaults)
        tableWords.append(contentsOf: encodeRow(value: 0.25, min: 0, max: 1, style: .circular, label: (0, 7), valueText: (7, 3), tint: nil))
        tableWords.append(contentsOf: encodeRow(value: 72, min: 0, max: 100, style: .circularCapacity, label: (0, 7), valueText: (7, 3), tint: tint))
        tableWords.append(contentsOf: encodeRow(value: .nan, min: 10, max: 5, style: .linear, label: (0, 0), valueText: (0, 0), tint: nil))
        tableWords.append(contentsOf: encodeRow(value: 120, min: 0, max: 100, style: .linearCapacity, label: (0, 7), valueText: (7, 3), tint: tint))

        let owners: [UInt32] = (1...5).map { NodeId(index: UInt32($0), generation: 0).raw }
        let dir: [UInt32] = [0]
        var pages = [UInt32](repeating: 0, count: Int(nveRowIndexPageLen))
        for i in 1...5 { pages[i] = UInt32(i) }
        let facts = SceneFactsTable<GaugeTestSceneFact>(nodeCapacity: nodeRows.count) {
            GaugeTestSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        try nodeRows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try textBytes.withUnsafeBufferPointer { txp in
                    try tableWords.withUnsafeBufferPointer { twp in
                        try owners.withUnsafeBufferPointer { op in
                            try dir.withUnsafeBufferPointer { dp in
                                try pages.withUnsafeBufferPointer { pp in
                                    var tv = GaugeTestTableView(
                                        key_lo: NveModuleTables.Gauge.key.lo,
                                        key_hi: NveModuleTables.Gauge.key.hi,
                                        slot: slot,
                                        words: UInt32(NveModuleTables.Gauge.words),
                                        row_count: 5,
                                        row_index_dir_len: UInt32(dir.count),
                                        row_index_page_count: 1,
                                        rows: twp.baseAddress,
                                        owners: op.baseAddress,
                                        row_index_dir: dp.baseAddress,
                                        row_index_pages: pp.baseAddress
                                    )
                                    try withUnsafePointer(to: &tv) { tvp in
                                        let view = GaugeTestSceneView(
                                            schema_hash: schema.value,
                                            node_capacity: UInt32(nodeRows.count),
                                            text_slab_len: UInt32(textBytes.count),
                                            table_count: 1,
                                            rows: rp.baseAddress,
                                            rects: rcp.baseAddress,
                                            text_slab: txp.baseAddress,
                                            tables: tvp,
                                            facts: UnsafePointer(facts.entries.baseAddress),
                                            fact_count: facts.count
                                        )
                                        let reader = try SceneReader.open(view, expectedSchema: schema)

                                        let def = try XCTUnwrap(NveGaugeModel.decode(reader: reader, node: 1))
                                        XCTAssertEqual(def, NveGaugeModel(value: 0, min: 0, max: 1, style: .circular, label: "", valueText: "", tint: nil))
                                        XCTAssertEqual(def.normalizedFraction, 0.0)

                                        let c = try XCTUnwrap(NveGaugeModel.decode(reader: reader, node: 2))
                                        XCTAssertEqual(c.style, .circular)
                                        XCTAssertEqual(c.label, "Battery")
                                        XCTAssertEqual(c.valueText, "72%")
                                        XCTAssertEqual(c.normalizedFraction, 0.25, accuracy: 1e-6)
                                        XCTAssertNil(c.tint)

                                        let cc = try XCTUnwrap(NveGaugeModel.decode(reader: reader, node: 3))
                                        XCTAssertEqual(cc.style, .circularCapacity)
                                        XCTAssertEqual(cc.tint, tint)
                                        XCTAssertEqual(cc.normalizedFraction, 0.72, accuracy: 1e-6)

                                        let lin = try XCTUnwrap(NveGaugeModel.decode(reader: reader, node: 4))
                                        XCTAssertEqual(lin.style, .linear)
                                        XCTAssertEqual(lin.normalizedFraction, 0.0)

                                        let lc = try XCTUnwrap(NveGaugeModel.decode(reader: reader, node: 5))
                                        XCTAssertEqual(lc.style, .linearCapacity)
                                        XCTAssertEqual(lc.normalizedFraction, 1.0)

                                        XCTAssertNil(NveGaugeModel.decode(reader: reader, node: 6))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    func testRejectsTruncatedTableWords() {
        let shortWords = [UInt32](repeating: 0, count: NveModuleTables.Gauge.words - 1)
        shortWords.withUnsafeBufferPointer { swp in
            guard let shortTable = TableReader(
                key: NveModuleTables.Gauge.key,
                slot: 2,
                words: NveModuleTables.Gauge.words - 1,
                rowCount: 1,
                rows: swp
            ) else {
                XCTFail("failed to construct truncated TableReader")
                return
            }
            XCTAssertNil(NveGaugeModel.decode(table: shortTable, row: 0) { _ in "" })
        }
    }

    #if canImport(SwiftUI)
    @MainActor
    func testImageRendererRendersAllGaugeStylesAndDensities() throws {
        let tint = Rgba(r: 52, g: 199, b: 89, a: 255)
        let models: [(NveGaugeModel, NveGaugeDensity, Color?)] = [
            (NveGaugeModel(value: 0.25, min: 0, max: 1, style: .circular, label: "CPU", valueText: "25%"), .accessory, nil),
            (NveGaugeModel(value: 72, min: 0, max: 100, style: .circularCapacity, label: "Battery", valueText: "72%", tint: tint), .accessory, nil),
            (NveGaugeModel(value: 0.6, min: 0, max: 1, style: .linear, label: "", valueText: ""), .accessory, .blue),
            (NveGaugeModel(value: 0.8, min: 0, max: 1, style: .linearCapacity, label: "Disk", valueText: "80%", tint: tint), .accessory, nil),
            (NveGaugeModel(value: .nan, min: 10, max: 5, style: .linearCapacity, label: "Degenerate", valueText: "0%"), .standard, nil),
        ]
        for (model, density, overrideTint) in models {
            let view = NveGaugeView(model: model, density: density, tintOverride: overrideTint)
                .frame(width: 120, height: 60)
            let renderer = ImageRenderer(content: view)
            renderer.scale = 1
            let image = try XCTUnwrap(renderer.cgImage, "failed to render gauge style \(model.style)")
            XCTAssertGreaterThan(image.width, 0)
            XCTAssertGreaterThan(image.height, 0)
        }
    }
    #endif
}
