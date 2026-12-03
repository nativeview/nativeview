import Foundation
import NveHost
import XCTest
@testable import NveToggleApple
#if canImport(SwiftUI)
import SwiftUI
#endif
#if canImport(AppIntents)
import AppIntents
#endif

private struct ToggleTestNodeRow: NodeRowABI {
    var table_set: (UInt32, UInt32, UInt32, UInt32) = (0, 0, 0, 0)
    var parent: UInt32 = 0; var child_off: UInt32 = 0; var child_len: UInt32 = 0
    var generation: UInt8 = 0; var primary_slot: UInt8 = primarySlotNone; var effects: UInt8 = 0; var flags: UInt8 = 0
}
private struct ToggleTestLayoutRect: LayoutRectABI { var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0 }
private struct ToggleTestScrollOffset: ScrollOffsetABI { var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0 }
private struct ToggleTestTextRun: TextRunABI {
    var text_off: UInt32 = 0; var text_len: UInt32 = 0; var node_id: UInt32 = 0
    var color: UInt32 = 0; var background: UInt32 = 0; var font_size: Float = 0
    var letter_spacing: Float = 0; var line_height: Float = 0; var font_family_off: UInt32 = 0
    var font_family_len: UInt32 = 0; var font_weight: UInt16 = 400; var line_height_unit: UInt8 = 0
    var font_style: UInt8 = 0; var text_decoration: UInt8 = 0; var vertical_align: UInt8 = 0; var run_flags: UInt8 = 0
}
private struct ToggleTestParagraphSpan: ParagraphSpanABI {
    var owner_node_id: UInt32 = 0; var text_off: UInt32 = 0; var text_len: UInt32 = 0
    var run_off: UInt32 = 0; var run_len: UInt32 = 0; var max_lines: UInt32 = 0
    var text_align: UInt8 = 0; var white_space: UInt8 = 0; var word_break: UInt8 = 0
    var overflow_wrap: UInt8 = 0; var base_direction: UInt8 = 0; var flags: UInt8 = 0
}
private struct ToggleTestTableCommand: TableCommandABI {
    var table_key_lo: UInt32 = 0; var table_key_hi: UInt32 = 0; var node: UInt32 = 0
    var op: UInt32 = 0; var payload_off: UInt32 = 0; var payload_len: UInt32 = 0
}
private struct ToggleTestOverlayItem: OverlayItemABI {
    var node_id: UInt32 = 0; var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0
    var flags: UInt16 = 0; var layer: UInt8 = 0; var _pad: UInt8 = 0
    var backdrop_color: UInt32 = 0; var anchor_node_id: UInt32 = 0
}
private struct ToggleTestSceneFact: SceneFactABI {
    var fact_id: UInt64; var stride: UInt32; var count: UInt32; var data: UnsafePointer<UInt8>!
}
private struct ToggleTestTableView: TableViewABI {
    var key_lo: UInt32; var key_hi: UInt32; var slot: UInt32; var words: UInt32
    var row_count: UInt32; var dirty_count: UInt32 = 0; var detached_count: UInt32 = 0
    var row_index_dir_len: UInt32; var row_index_page_count: UInt32
    var rows: UnsafePointer<UInt32>!; var owners: UnsafePointer<UInt32>!
    var dirty_owners: UnsafePointer<UInt32>! = nil; var detached_owners: UnsafePointer<UInt32>! = nil
    var row_index_dir: UnsafePointer<UInt32>!; var row_index_pages: UnsafePointer<UInt32>!
}
private struct ToggleTestSceneView: SceneViewABI {
    typealias Row = ToggleTestNodeRow; typealias Rect = ToggleTestLayoutRect; typealias Table = ToggleTestTableView
    typealias Scroll = ToggleTestScrollOffset; typealias ParagraphSpan = ToggleTestParagraphSpan
    typealias TextRun = ToggleTestTextRun; typealias TableCommand = ToggleTestTableCommand
    typealias OverlayItem = ToggleTestOverlayItem; typealias Fact = ToggleTestSceneFact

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

#if canImport(AppIntents)
@available(iOS 17.0, macOS 14.0, watchOS 10.0, tvOS 17.0, visionOS 1.0, *)
private struct MockToggleIntent: AppIntent {
    static let title: LocalizedStringResource = "Toggle Setting"

    @Parameter(title: "Target Value")
    var targetValue: Bool

    init() {
        self.targetValue = false
    }

    init(targetValue: Bool) {
        self.targetValue = targetValue
    }

    func perform() async throws -> some IntentResult {
        .result()
    }
}
#endif

final class NveToggleAppleTests: XCTestCase {
    func testDecodeToggleTableWordsAndPolarity() throws {
        let schema = Key64(0x7066_1E01)
        let textBytes = Array("Airplane ModeWi-Fi".utf8)
        let tint = Rgba(r: 52, g: 199, b: 89, a: 255)
        let slot: UInt32 = 6

        // Nodes: 1=defaults, 2=checked+disabled+tint, 3=unchecked+enabled+no tint, 4=unattached.
        var nodeRows = [ToggleTestNodeRow](repeating: ToggleTestNodeRow(), count: 5)
        for i in 1...4 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 3 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [ToggleTestLayoutRect](repeating: ToggleTestLayoutRect(), count: nodeRows.count)

        func encodeRow(checked: Bool, disabled: Bool, label: (UInt32, UInt32), tint: Rgba?) -> [UInt32] {
            let word0: UInt32 = (checked ? 1 : 0) | (disabled ? 2 : 0) | (tint != nil ? 4 : 0)
            return [word0, label.0, label.1, tint?.packed ?? 0]
        }

        var tableWords: [UInt32] = []
        tableWords.append(contentsOf: NveModuleTables.Toggle.defaults)
        tableWords.append(contentsOf: encodeRow(checked: true, disabled: true, label: (0, 13), tint: tint))
        tableWords.append(contentsOf: encodeRow(checked: false, disabled: false, label: (13, 5), tint: nil))

        let owners = (1...3).map { NodeId(index: UInt32($0), generation: 0).raw }
        let dir: [UInt32] = [0]
        var pages = [UInt32](repeating: 0, count: Int(nveRowIndexPageLen))
        for i in 1...3 { pages[i] = UInt32(i) }
        let facts = SceneFactsTable<ToggleTestSceneFact>(nodeCapacity: nodeRows.count) {
            ToggleTestSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        try nodeRows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try textBytes.withUnsafeBufferPointer { txp in
                    try tableWords.withUnsafeBufferPointer { twp in
                        try owners.withUnsafeBufferPointer { op in
                            try dir.withUnsafeBufferPointer { dp in
                                try pages.withUnsafeBufferPointer { pp in
                                    var tv = ToggleTestTableView(
                                        key_lo: NveModuleTables.Toggle.key.lo,
                                        key_hi: NveModuleTables.Toggle.key.hi,
                                        slot: slot,
                                        words: UInt32(NveModuleTables.Toggle.words),
                                        row_count: 3,
                                        row_index_dir_len: UInt32(dir.count),
                                        row_index_page_count: 1,
                                        rows: twp.baseAddress,
                                        owners: op.baseAddress,
                                        row_index_dir: dp.baseAddress,
                                        row_index_pages: pp.baseAddress
                                    )
                                    try withUnsafePointer(to: &tv) { tvp in
                                        let view = ToggleTestSceneView(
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

                                        let def = try XCTUnwrap(NveToggleModel.decode(reader: reader, node: 1))
                                        XCTAssertEqual(def, NveToggleModel())
                                        XCTAssertFalse(def.checked)
                                        XCTAssertTrue(def.toggledTargetValue)

                                        let on = try XCTUnwrap(NveToggleModel.decode(reader: reader, node: 2))
                                        XCTAssertTrue(on.checked)
                                        XCTAssertTrue(on.disabled)
                                        XCTAssertEqual(on.label, "Airplane Mode")
                                        XCTAssertEqual(on.tint, tint)
                                        XCTAssertFalse(on.toggledTargetValue)

                                        let off = try XCTUnwrap(NveToggleModel.decode(reader: reader, node: 3))
                                        XCTAssertFalse(off.checked)
                                        XCTAssertFalse(off.disabled)
                                        XCTAssertEqual(off.label, "Wi-Fi")
                                        XCTAssertNil(off.tint)
                                        XCTAssertTrue(off.toggledTargetValue)

                                        XCTAssertNil(NveToggleModel.decode(reader: reader, node: 4))

                                        let sendable: any Sendable = on
                                        XCTAssertNotNil(sendable)

                                        #if canImport(SwiftUI)
                                        let display = NveToggleDisplayView(model: off, tintOverride: .green) { _ in }
                                        XCTAssertEqual(display.model, off)

                                        #if canImport(AppIntents)
                                        if #available(iOS 17.0, macOS 14.0, watchOS 10.0, tvOS 17.0, visionOS 1.0, *) {
                                            let intentOn = MockToggleIntent(targetValue: on.toggledTargetValue)
                                            let widgetViewOn = NveToggleWidgetView(model: on, intent: intentOn)
                                            XCTAssertFalse(widgetViewOn.intent.targetValue)
                                            XCTAssertTrue(widgetViewOn.model.checked)

                                            let intentOff = MockToggleIntent(targetValue: off.toggledTargetValue)
                                            let widgetViewOff = NveToggleWidgetView(model: off, intent: intentOff, tintOverride: .accentColor)
                                            XCTAssertTrue(widgetViewOff.intent.targetValue)
                                            XCTAssertFalse(widgetViewOff.model.checked)
                                        }
                                        #endif
                                        #endif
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
        let shortWords = [UInt32](repeating: 0, count: NveModuleTables.Toggle.words - 1)
        shortWords.withUnsafeBufferPointer { swp in
            guard let shortTable = TableReader(
                key: NveModuleTables.Toggle.key,
                slot: 6,
                words: NveModuleTables.Toggle.words - 1,
                rowCount: 1,
                rows: swp
            ) else {
                XCTFail("failed to construct truncated TableReader")
                return
            }
            XCTAssertNil(NveToggleModel.decode(table: shortTable, row: 0) { _ in "" })
        }
    }

    #if canImport(SwiftUI)
    @MainActor
    func testImageRendererRendersLabeledAndEmptyLabelToggles() throws {
        let tint = Rgba(r: 52, g: 199, b: 89, a: 255)
        let labeled = NveToggleModel(checked: true, disabled: false, label: "Airplane Mode", tint: tint)
        let emptyLabel = NveToggleModel(checked: false, disabled: false, label: "", tint: tint)
        let disabled = NveToggleModel(checked: true, disabled: true, label: "Locked", tint: nil)

        let labeledRenderer = ImageRenderer(content: NveToggleDisplayView(model: labeled))
        labeledRenderer.scale = 1
        let labeledImg = try XCTUnwrap(labeledRenderer.cgImage)

        let emptyRenderer = ImageRenderer(content: NveToggleDisplayView(model: emptyLabel))
        emptyRenderer.scale = 1
        let emptyImg = try XCTUnwrap(emptyRenderer.cgImage)

        let explicitHiddenRenderer = ImageRenderer(content: Toggle(isOn: .constant(false)) { Text("") }.labelsHidden())
        explicitHiddenRenderer.scale = 1
        let explicitHiddenImg = try XCTUnwrap(explicitHiddenRenderer.cgImage)

        XCTAssertGreaterThan(labeledImg.width, emptyImg.width, "empty-label toggle must hide label chrome")
        XCTAssertEqual(emptyImg.width, explicitHiddenImg.width, "empty label must match .labelsHidden() width")
        XCTAssertGreaterThan(emptyImg.height, 0)

        let disabledRenderer = ImageRenderer(content: NveToggleDisplayView(model: disabled, tintOverride: .orange))
        disabledRenderer.scale = 1
        let disabledImg = try XCTUnwrap(disabledRenderer.cgImage)
        XCTAssertGreaterThan(disabledImg.width, 0)

        #if canImport(AppIntents)
        if #available(iOS 17.0, macOS 14.0, watchOS 10.0, tvOS 17.0, visionOS 1.0, *) {
            let widgetLabeled = ImageRenderer(
                content: NveToggleWidgetView(model: labeled, intent: MockToggleIntent(targetValue: false))
            )
            widgetLabeled.scale = 1
            let widgetLabeledImg = try XCTUnwrap(widgetLabeled.cgImage)

            let widgetEmpty = ImageRenderer(
                content: NveToggleWidgetView(model: emptyLabel, intent: MockToggleIntent(targetValue: true))
            )
            widgetEmpty.scale = 1
            let widgetEmptyImg = try XCTUnwrap(widgetEmpty.cgImage)

            XCTAssertGreaterThan(widgetLabeledImg.width, widgetEmptyImg.width, "empty-label widget toggle must hide label")
            XCTAssertGreaterThan(widgetEmptyImg.height, 0)
        }
        #endif
    }
    #endif
}
