import Foundation
import NativeViewHost
import NativeViewHostTestSupport
import XCTest
@testable import NativeViewSliderApple
#if canImport(SwiftUI)
import SwiftUI
#endif

final class NativeViewSliderAppleTests: XCTestCase {
    func testDecodeSliderTableWordsRangeMathAndPolicy() throws {
        let schema = Key64(0x511D_E001)
        let textBytes = Array("Gain".utf8)
        let tint = Rgba(r: 37, g: 99, b: 235, a: 255)
        let slot: UInt32 = 8

        var nodeRows = [StubNodeRow](repeating: StubNodeRow(), count: 4)
        for i in 1...3 {
            nodeRows[i].flags = nodeRowFlagLive
            if i <= 2 { nodeRows[i].table_set.0 = UInt32(1) << slot }
        }
        let rects = [StubLayoutRect](repeating: StubLayoutRect(), count: nodeRows.count)

        var customRow = NvSliderTables.Slider.defaults
        customRow[Int(NvSliderTables.Slider.value.word)] = Float(42.5).bitPattern
        customRow[Int(NvSliderTables.Slider.min.word)] = Float(10.0).bitPattern
        customRow[Int(NvSliderTables.Slider.max.word)] = Float(90.0).bitPattern
        customRow[Int(NvSliderTables.Slider.step.word)] = Float(2.5).bitPattern
        customRow[Int(NvSliderTables.Slider.disabled.word)] = 1
        customRow[Int(NvSliderTables.Slider.vertical.word)] = 1
        customRow[Int(NvSliderTables.Slider.label.word)] = 0
        customRow[Int(NvSliderTables.Slider.label.word) + 1] = 4
        customRow[Int(NvSliderTables.Slider.tint.word)] = 1
        customRow[Int(NvSliderTables.Slider.tint.valWord)] = tint.packed

        var tableWords: [UInt32] = []
        tableWords.append(contentsOf: NvSliderTables.Slider.defaults)
        tableWords.append(contentsOf: customRow)

        let owners = (1...2).map { NodeId(index: UInt32($0), generation: 0).raw }
        let dir: [UInt32] = [0]
        var pages = [UInt32](repeating: 0, count: Int(nvRowIndexPageLen))
        for i in 1...2 { pages[i] = UInt32(i) }
        let facts = SceneFactsTable<StubSceneFact>(nodeCapacity: nodeRows.count) {
            StubSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        try nodeRows.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try textBytes.withUnsafeBufferPointer { txp in
                    try tableWords.withUnsafeBufferPointer { twp in
                        try owners.withUnsafeBufferPointer { op in
                            try dir.withUnsafeBufferPointer { dp in
                                try pages.withUnsafeBufferPointer { pp in
                                    var tv = StubTableView(
                                        key_lo: NvSliderTables.Slider.key.lo,
                                        key_hi: NvSliderTables.Slider.key.hi,
                                        slot: slot,
                                        words: UInt32(NvSliderTables.Slider.words),
                                        row_count: 2,
                                        row_index_dir_len: UInt32(dir.count),
                                        row_index_page_count: 1,
                                        rows: twp.baseAddress,
                                        owners: op.baseAddress,
                                        row_index_dir: dp.baseAddress,
                                        row_index_pages: pp.baseAddress
                                    )
                                    try withUnsafePointer(to: &tv) { tvp in
                                        let view = StubSceneView(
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

                                        let def = try XCTUnwrap(NvSliderModel.decode(reader: reader, node: 1))
                                        XCTAssertEqual(def, NvSliderModel())
                                        XCTAssertEqual(def.min, 0)
                                        XCTAssertEqual(def.max, 100)

                                        let custom = try XCTUnwrap(NvSliderModel.decode(reader: reader, node: 2))
                                        XCTAssertEqual(custom.value, 42.5)
                                        XCTAssertEqual(custom.min, 10.0)
                                        XCTAssertEqual(custom.max, 90.0)
                                        XCTAssertEqual(custom.step, 2.5)
                                        XCTAssertTrue(custom.disabled)
                                        XCTAssertTrue(custom.vertical)
                                        XCTAssertEqual(custom.label, "Gain")
                                        XCTAssertEqual(custom.tint, tint)
                                        XCTAssertEqual(custom.quantize(43.9), 45.0)
                                        XCTAssertEqual(custom.fraction, (42.5 - 10.0) / 80.0, accuracy: 1e-5)

                                        XCTAssertNil(NvSliderModel.decode(reader: reader, node: 3))
                                        XCTAssertEqual(NvSliderPolicy.sliderDefaultLengthPx, 160)
                                        XCTAssertEqual(NvSliderTables.Slider.Event.change.rawValue, 0)
                                        XCTAssertEqual(NvSliderTables.Slider.Event.commit.rawValue, 1)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    func testSliderMathHandlesEdgeCases() {
        XCTAssertEqual(NvSliderModel.quantize(value: 23.0, min: 0, max: 100, step: 5), 25.0)
        XCTAssertEqual(NvSliderModel.quantize(value: 10.0, min: 0, max: 10, step: 3), 10.0)
        XCTAssertEqual(NvSliderModel.quantize(value: 9.6, min: 0, max: 10, step: 3), 10.0)
        XCTAssertEqual(NvSliderModel.quantize(value: 9.4, min: 0, max: 10, step: 3), 9.0)
        XCTAssertEqual(NvSliderModel.quantize(value: 23.0, min: 100, max: 0, step: 5), 25.0)
        XCTAssertEqual(NvSliderModel.quantize(value: .nan, min: 10, max: 50, step: 5), 10.0)
        XCTAssertEqual(NvSliderModel.fraction(value: 50, min: 0, max: 100), 0.5, accuracy: 1e-6)
        XCTAssertEqual(NvSliderModel.fraction(value: 50, min: 10, max: 10), 0.0)

        XCTAssertEqual(NvSliderModel.defaultLengthPx, 160)
        XCTAssertEqual(NvSliderModel.thicknessPx, 28)
        XCTAssertEqual(NvSliderModel.railThicknessPx, 4)
        XCTAssertEqual(NvSliderModel.thumbDiameterPx, 20)
        XCTAssertEqual(NvSliderModel.defaultFillColor, Rgba(r: 0x25, g: 0x63, b: 0xEB, a: 0xFF))
        XCTAssertEqual(NvSliderModel.defaultTrackColor, Rgba(r: 0xE2, g: 0xE8, b: 0xF0, a: 0xFF))
        XCTAssertEqual(NvSliderModel.defaultThumbColor, Rgba(r: 0xFF, g: 0xFF, b: 0xFF, a: 0xFF))
        XCTAssertEqual(NvSliderModel.defaultThumbBorderColor, Rgba(r: 0x94, g: 0xA3, b: 0xB8, a: 0xFF))
        XCTAssertEqual(NvSliderModel.defaultDisabledColor, Rgba(r: 0x94, g: 0xA3, b: 0xB8, a: 0x80))

        let customTint = Rgba(r: 16, g: 185, b: 129, a: 255)
        let enabledDefault = NvSliderModel(value: 50, disabled: false)
        let enabledTinted = NvSliderModel(value: 50, disabled: false, tint: customTint)
        let disabledTinted = NvSliderModel(value: 50, disabled: true, tint: customTint)
        XCTAssertEqual(enabledDefault.effectiveFillColor(), NvSliderModel.defaultFillColor)
        XCTAssertEqual(enabledTinted.effectiveFillColor(), customTint)
        XCTAssertEqual(disabledTinted.effectiveFillColor(), NvSliderModel.defaultDisabledColor)
        XCTAssertEqual(enabledTinted.effectiveFillColor(disabled: true), NvSliderModel.defaultDisabledColor)
        XCTAssertEqual(enabledDefault.effectiveThumbBorderColor(), NvSliderModel.defaultThumbBorderColor)
        XCTAssertEqual(disabledTinted.effectiveThumbBorderColor(), NvSliderModel.defaultDisabledColor)
    }

    #if canImport(SwiftUI)
    @MainActor
    func testDisplayViewCommitsLatestValueReachesMaxOnNonDividingStepAndClearsStale() {
        final class Log: @unchecked Sendable { var changes: [Float] = []; var commits: [Float] = [] }
        let log = Log()
        let view = NvSliderDisplayView(
            model: NvSliderModel(value: 0, min: 0, max: 10, step: 3),
            onChange: { log.changes.append($0) },
            onCommit: { log.commits.append($0) }
        )
        let binding = view.makeValueBinding()
        binding.wrappedValue = 10.0
        view.handleEditingChanged(false)
        XCTAssertEqual(log.changes, [10.0], "non-dividing step=3 on [0,10] must reach max=10")
        XCTAssertEqual(log.commits, [10.0], "onCommit must receive latest interacted quantized value")

        // Next commit without drag must NOT replay stale 10.0; falls back to model.quantizedValue (0.0).
        view.handleEditingChanged(false)
        XCTAssertEqual(log.commits, [10.0, 0.0])
    }

    @MainActor
    func testDisplayViewRendersCleanly() throws {
        let renderer = ImageRenderer(content: NvSliderDisplayView(model: NvSliderModel(value: 40, min: 0, max: 100, step: 5)).frame(width: 160, height: 28))
        renderer.scale = 1
        let img = try XCTUnwrap(renderer.cgImage)
        XCTAssertGreaterThan(img.width, 0)
        XCTAssertGreaterThan(img.height, 0)

        let fluidRenderer = ImageRenderer(
            content: NvSliderDisplayView(
                model: NvSliderModel(
                    value: 25,
                    min: -50,
                    max: 50,
                    style: .fluid,
                    neutralValue: 0,
                    tickCount: 5,
                    snapToTicks: true
                ),
                onStretch: { _ in }
            ).frame(width: 160, height: 28)
        )
        fluidRenderer.scale = 1
        let fluidImg = try XCTUnwrap(fluidRenderer.cgImage)
        XCTAssertGreaterThan(fluidImg.width, 0)
        XCTAssertGreaterThan(fluidImg.height, 0)
    }
    #endif

    func testFluidNeutralTicksAndRubberBandStretchMath() throws {
        XCTAssertEqual(NvSliderTables.Slider.Event.stretch.rawValue, 2)
        XCTAssertEqual(NvSliderModel.fluidRestThicknessPx, 7)
        XCTAssertEqual(NvSliderModel.fluidExpandedThicknessPx, 14)
        XCTAssertEqual(NvSliderModel.fluidStretchLimitPx, 17)
        XCTAssertEqual(NvSliderModel.fluidIconNudgePx, 8)
        XCTAssertEqual(NvSliderModel.tickDiameterPx, 4)
        XCTAssertEqual(NvSliderModel.maxRenderedTicks, 128)

        let ticked = NvSliderModel(value: 38, min: 0, max: 100, step: 1, style: .fluid, neutralValue: 50, tickCount: 5, snapToTicks: true)
        XCTAssertTrue(ticked.isFluid)
        XCTAssertEqual(ticked.quantizedValue, 50)
        XCTAssertEqual(ticked.quantize(12), 0)
        XCTAssertEqual(ticked.quantize(13), 25)
        XCTAssertEqual(ticked.quantize(88), 100)
        XCTAssertEqual(ticked.neutralFraction ?? -1, 0.5, accuracy: 1e-6)
        XCTAssertEqual(ticked.fillSpan.start, 0.38, accuracy: 1e-5)
        XCTAssertEqual(ticked.fillSpan.end, 0.5, accuracy: 1e-5)

        let aboveNeutral = NvSliderModel(value: 75, min: 0, max: 100, neutralValue: 50)
        XCTAssertEqual(aboveNeutral.fillSpan.start, 0.5, accuracy: 1e-5)
        XCTAssertEqual(aboveNeutral.fillSpan.end, 0.75, accuracy: 1e-5)

        let unsnapped = NvSliderModel(value: 38, min: 0, max: 100, step: 5, tickCount: 5, snapToTicks: false)
        XCTAssertEqual(unsnapped.quantizedValue, 40)

        XCTAssertEqual(NvSliderModel.rubberBandStretch(overscrollPx: 0), 0)
        let pos = NvSliderModel.rubberBandStretch(overscrollPx: 20)
        let neg = NvSliderModel.rubberBandStretch(overscrollPx: -20)
        XCTAssertGreaterThan(pos, 0)
        XCTAssertLessThan(pos, Float(NvSliderModel.fluidStretchLimitPx))
        XCTAssertEqual(neg, -pos, accuracy: 1e-6)
        XCTAssertLessThan(NvSliderModel.rubberBandStretch(overscrollPx: 10000), Float(NvSliderModel.fluidStretchLimitPx))
    }
}
