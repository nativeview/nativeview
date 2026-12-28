import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewChartsApple
#if canImport(SwiftUI) && canImport(Charts)
import SwiftUI
#endif

private func appendStrWordsS(_ text: String, to out: inout [UInt32]) {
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

private func encodeSpecS(
    kind: NvChartKind,
    flags: UInt32 = 0,
    weighting: NvTreemapWeighting = .sqrt,
    opCount: UInt32,
    opWords: [UInt32]
) -> [UInt8] {
    var body: [UInt32] = [
        UInt32(kind.rawValue),
        flags,
        UInt32(NvAxisScale.linear.rawValue),
        UInt32(NvAxisFormat.auto.rawValue),
        UInt32(weighting.rawValue),
        0,
        0,
    ]
    body.append(contentsOf: opWords)
    var hasher = Xxh64Hasher(seed: 0)
    for w in body { hasher.update(u32: w) }
    let digest = hasher.digest()
    var words: [UInt32] = [
        opCount,
        UInt32(truncatingIfNeeded: digest),
        UInt32(truncatingIfNeeded: digest >> 32),
    ]
    words.append(contentsOf: body)
    var out: [UInt8] = []
    out.reserveCapacity(words.count * 4)
    for w in words {
        let le = w.littleEndian
        withUnsafeBytes(of: le) { out.append(contentsOf: $0) }
    }
    return out
}

private final class SelectionRecorder: @unchecked Sendable {
    private let lock = NSLock()
    private var values: [NvChartSelection] = []

    func record(_ sel: NvChartSelection) {
        lock.lock()
        values.append(sel)
        lock.unlock()
    }

    var recorded: [NvChartSelection] {
        lock.lock()
        defer { lock.unlock() }
        return values
    }
}

final class NvChartSelectionTests: XCTestCase {
    private func makeTreemapSpec() throws -> NvChartSpecModel {
        var ops: [UInt32] = []
        var count: UInt32 = 0
        ops.append(contentsOf: [NvChartSpecOpcode.treemapGroup.rawValue, 0, 0, 0])
        appendStrWordsS("Core", to: &ops); count += 1
        ops.append(contentsOf: [NvChartSpecOpcode.treemapTile.rawValue, 0, Float(80).bitPattern, 0, 0])
        appendStrWordsS("abi", to: &ops); appendStrWordsS("L2", to: &ops); count += 1
        ops.append(contentsOf: [NvChartSpecOpcode.treemapTile.rawValue, 0, Float(40).bitPattern, 1, NvChartSpecModel.tileFlagHatched])
        appendStrWordsS("store", to: &ops); appendStrWordsS("L2", to: &ops); count += 1
        ops.append(contentsOf: [NvChartSpecOpcode.treemapGroup.rawValue, 1, 2, 0])
        appendStrWordsS("Modules", to: &ops); count += 1
        ops.append(contentsOf: [NvChartSpecOpcode.treemapTile.rawValue, 1, Float(60).bitPattern, 2, 0])
        appendStrWordsS("charts", to: &ops); appendStrWordsS("L3", to: &ops); count += 1
        return try XCTUnwrap(NvChartSpecModel.decode(bytes: encodeSpecS(kind: .treemap, weighting: .sqrt, opCount: count, opWords: ops)))
    }

    private func makeHeatmapSpec() throws -> NvChartSpecModel {
        var ops: [UInt32] = []
        var count: UInt32 = 0
        for (i, lbl) in ["Web", "Skia", "Apple"].enumerated() {
            ops.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisX, UInt32(i)])
            appendStrWordsS(lbl, to: &ops); count += 1
        }
        for (i, lbl) in ["Charts", "Gauge"].enumerated() {
            ops.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisY, UInt32(i)])
            appendStrWordsS(lbl, to: &ops); count += 1
        }
        let cells: [(UInt32, UInt32, Float, UInt32, String)] = [
            (0, 0, 2, 1, "L2"),
            (0, 1, 3, 0, "L3"),
            (0, 2, 2, 1, "L2"),
            (1, 0, 1, 2, "L1"),
        ]
        for (r, c, v, slot, lbl) in cells {
            ops.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, r, c, v.bitPattern, slot, 0])
            appendStrWordsS(lbl, to: &ops); count += 1
        }
        return try XCTUnwrap(NvChartSpecModel.decode(bytes: encodeSpecS(kind: .heatmap, opCount: count, opWords: ops)))
    }

    func testChartSelectionSemanticsAndTableDecodeEdgeCases() throws {
        let a = NvChartSelection(groupIdx: 0, itemIdx: 1)
        let b = NvChartSelection(groupIdx: 0, itemIdx: 1)
        let c = NvChartSelection(groupIdx: 1, itemIdx: 0)
        XCTAssertEqual(a, b)
        XCTAssertNotEqual(a, c)
        XCTAssertEqual(Set([a, b, c]).count, 2)
        let sendableCheck: any Sendable = a
        XCTAssertNotNil(sendableCheck)

        // Default model has nil selection; explicit selection participates in Hashable/Equatable.
        let spec = try makeTreemapSpec()
        let mNil = NvChartModel(spec: spec)
        let mSel = NvChartModel(spec: spec, selected: a)
        XCTAssertNil(mNil.selected)
        XCTAssertEqual(mSel.selected, a)
        XCTAssertNotEqual(mNil, mSel)

        // Direct TableReader decode: both absent, half-set, zero (0, 0), and max (65535, 65535).
        func decodeSelection(groupWord: UInt32, itemWord: UInt32) -> NvChartSelection? {
            var words = [UInt32](repeating: 0, count: Int(NvChartsTables.Chart.words))
            words[Int(NvChartsTables.Chart.spec.word)] = 1
            words[Int(NvChartsTables.Chart.selectedGroup.word)] = groupWord
            words[Int(NvChartsTables.Chart.selectedItem.word)] = itemWord
            let owners: [UInt32] = [1]
            let dir: [UInt32] = [0]
            var pages = [UInt32](repeating: 0, count: Int(nvRowIndexPageLen))
            pages[1] = 1
            return words.withUnsafeBufferPointer { wp in
                owners.withUnsafeBufferPointer { op in
                    dir.withUnsafeBufferPointer { dp in
                        pages.withUnsafeBufferPointer { pp in
                            guard let table = TableReader(
                                key: NvChartsTables.Chart.key,
                                slot: 0,
                                words: NvChartsTables.Chart.words,
                                rowCount: 1,
                                rows: wp,
                                owners: op,
                                rowIndexDir: dp,
                                rowIndexPages: pp
                            ) else {
                                XCTFail("Failed to build TableReader")
                                return nil
                            }
                            return NvChartSelection.decode(table: table, row: 0)
                        }
                    }
                }
            }
        }
        XCTAssertNil(decodeSelection(groupWord: 0, itemWord: 0))
        XCTAssertNil(decodeSelection(groupWord: (1 << 1) | 1, itemWord: 0))
        XCTAssertNil(decodeSelection(groupWord: 0, itemWord: (1 << 1) | 1))
        XCTAssertEqual(decodeSelection(groupWord: 1, itemWord: 1), NvChartSelection(groupIdx: 0, itemIdx: 0))
        XCTAssertEqual(
            decodeSelection(groupWord: (UInt32(UInt16.max) << 1) | 1, itemWord: (UInt32(UInt16.max) << 1) | 1),
            NvChartSelection(groupIdx: UInt16.max, itemIdx: UInt16.max)
        )
    }

    func testHitTestChartTreemapHeatmapBoundsAndNaN() throws {
        // 1. Treemap: every tile center hits its exact (groupIdx, itemIdx).
        let tm = try makeTreemapSpec()
        let tmFrame = NvChartLayout.computeChartFrame(spec: tm, width: 640, height: 360)
        let tmLayout = NvChartLayout.computeTreemap(spec: tm, refWidth: tmFrame.plot.w, refHeight: tmFrame.plot.h)
        XCTAssertEqual(tmLayout.tiles.count, 3)
        for tile in tmLayout.tiles {
            let tx = tmFrame.plot.x + tile.rect.x * tmFrame.plot.w
            let ty = tmFrame.plot.y + tile.rect.y * tmFrame.plot.h
            let tw = tile.rect.w * tmFrame.plot.w
            let th = tile.rect.h * tmFrame.plot.h
            let hit = NvChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: tx + tw * 0.5, y: ty + th * 0.5)
            XCTAssertEqual(hit, NvChartSelection(groupIdx: UInt16(tile.groupIdx), itemIdx: UInt16(tile.itemIdx)))
        }
        // Margins, out-of-bounds, NaN, and infinity return nil.
        XCTAssertNil(NvChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: 1, y: 1))
        XCTAssertNil(NvChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: -5, y: 100))
        XCTAssertNil(NvChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: 700, y: 100))
        XCTAssertNil(NvChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: 100, y: 400))
        XCTAssertNil(NvChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: .nan, y: 50))
        XCTAssertNil(NvChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: 50, y: .nan))
        XCTAssertNil(NvChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: .infinity, y: 50))
        XCTAssertNil(NvChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: 50, y: -.infinity))

        // Degenerate / non-finite chart bounds return nil (parity across Rust/C++/Swift/Java/Dart).
        XCTAssertNil(NvChartLayout.hitTestChart(spec: tm, width: 0, height: 360, x: 50, y: 50))
        XCTAssertNil(NvChartLayout.hitTestChart(spec: tm, width: 1.0, height: 360, x: 0.5, y: 50))
        XCTAssertNil(NvChartLayout.hitTestChart(spec: tm, width: 640, height: .nan, x: 50, y: 50))
        XCTAssertNil(NvChartLayout.hitTestChart(spec: tm, width: -10, height: 360, x: 50, y: 50))

        // 2. Heatmap: every populated cell center hits (row, col); empty slot & margins return nil.
        let hm = try makeHeatmapSpec()
        let hmFrame = NvChartLayout.computeChartFrame(spec: hm, width: 400, height: 200)
        let hmLayout = NvChartLayout.computeHeatmapLayout(spec: hm, plot: hmFrame.plot)
        XCTAssertEqual(hmLayout.rows, 2)
        XCTAssertEqual(hmLayout.cols, 3)
        for cell in hmLayout.cells {
            let hit = NvChartLayout.hitTestChart(
                spec: hm,
                width: 400,
                height: 200,
                x: cell.x + cell.w * 0.5,
                y: cell.y + cell.h * 0.5
            )
            XCTAssertEqual(hit, NvChartSelection(groupIdx: UInt16(cell.row), itemIdx: UInt16(cell.col)))
        }
        // Empty cell (row 1, col 1) returns nil.
        let emptyX = hmFrame.plot.x + 1.0 * (hmLayout.cellW + hmLayout.gap) + hmLayout.cellW * 0.5
        let emptyY = hmFrame.plot.y + 1.0 * (hmLayout.cellH + hmLayout.gap) + hmLayout.cellH * 0.5
        XCTAssertNil(NvChartLayout.hitTestChart(spec: hm, width: 400, height: 200, x: emptyX, y: emptyY))
        // Left label margin, gap between cells, out-of-bounds, and NaN return nil.
        XCTAssertNil(NvChartLayout.hitTestChart(spec: hm, width: 400, height: 200, x: 10, y: hmFrame.plot.y + 10))
        XCTAssertNil(NvChartLayout.hitTestChart(spec: hm, width: 400, height: 200, x: hmFrame.plot.x + hmLayout.cellW + 1.0, y: hmFrame.plot.y + 10))
        XCTAssertNil(NvChartLayout.hitTestChart(spec: hm, width: 400, height: 200, x: 500, y: 100))
        XCTAssertNil(NvChartLayout.hitTestChart(spec: hm, width: 400, height: 200, x: .nan, y: 50))

        // 3. Populated Cartesian chart kinds resolve interior hits and miss out-of-bounds.
        for kind in [NvChartKind.bar, .stackedBar, .line, .area, .sparkline] {
            var ops: [UInt32] = [NvChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0]
            appendStrWordsS("S", to: &ops)
            ops.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, 0, Float(10).bitPattern, 0])
            let spec = try XCTUnwrap(NvChartSpecModel.decode(bytes: encodeSpecS(kind: kind, opCount: 2, opWords: ops)))
            XCTAssertEqual(NvChartLayout.hitTestChart(spec: spec, width: 320, height: 180, x: 160, y: 90), NvChartSelection(groupIdx: 0, itemIdx: 0))
            XCTAssertNil(NvChartLayout.hitTestChart(spec: spec, width: 320, height: 180, x: -5, y: -5))
        }

        // 4. Ragged grouped bar series preserve lane alignment for trailing series.
        var ragOps: [UInt32] = [NvChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0]
        appendStrWordsS("Short", to: &ragOps)
        ragOps.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, 0, Float(40).bitPattern, 0])
        ragOps.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, 1, 1, 0])
        appendStrWordsS("Long", to: &ragOps)
        ragOps.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 1, 0, Float(40).bitPattern, 0])
        ragOps.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 1, Float(1).bitPattern, Float(80).bitPattern, 0])
        let ragSpec = try XCTUnwrap(NvChartSpecModel.decode(bytes: encodeSpecS(kind: .bar, opCount: 5, opWords: ragOps)))
        let ragFrame = NvChartLayout.computeChartFrame(spec: ragSpec, width: 320, height: 180)
        // Category 1 right half (lane 1) must hit series 1 even though series 0 has no point at index 1.
        let cat1RightX = ragFrame.plot.x + ragFrame.plot.w * 0.85
        XCTAssertEqual(NvChartLayout.hitTestChart(spec: ragSpec, width: 320, height: 180, x: cat1RightX, y: ragFrame.plot.y + ragFrame.plot.h * 0.5), NvChartSelection(groupIdx: 1, itemIdx: 1))
    }

    #if canImport(SwiftUI) && canImport(Charts)
    @MainActor
    func testChartViewWithSelectionAndOnSelect() throws {
        let tm = try makeTreemapSpec()
        let hm = try makeHeatmapSpec()
        let sel = NvChartSelection(groupIdx: 0, itemIdx: 1)
        let recorder = SelectionRecorder()

        let tmUnselected = NvChartModel(spec: tm, title: "Treemap")
        let tmSelected = NvChartModel(spec: tm, title: "Treemap", selected: sel)
        let hmSelected = NvChartModel(spec: hm, title: "Heatmap", selected: sel)

        let vStatic = NvChartView(model: tmUnselected)
        let vSelected = NvChartView(model: tmSelected)
        let vInteractive = NvChartView(model: tmSelected) { s in recorder.record(s) }
        let vInteractive2 = NvChartView(model: tmSelected) { s in recorder.record(s) }
        let vHeatmapInteractive = NvChartView(model: hmSelected) { s in recorder.record(s) }

        XCTAssertNotEqual(vStatic, vSelected)
        XCTAssertNotEqual(vSelected, vInteractive)
        XCTAssertNotEqual(vInteractive, vInteractive2)
        XCTAssertNil(vStatic.onSelect)
        XCTAssertNotNil(vInteractive.onSelect)

        // Evaluate view bodies and verify callback invocation.
        _ = vSelected.body
        _ = vInteractive.body
        _ = vHeatmapInteractive.body
        vInteractive.onSelect?(sel)
        vHeatmapInteractive.onSelect?(NvChartSelection(groupIdx: 1, itemIdx: 0))
        XCTAssertEqual(recorder.recorded, [sel, NvChartSelection(groupIdx: 1, itemIdx: 0)])

        // Render both interactive views via ImageRenderer to verify Swift Charts layout & overlay drawing.
        let tmRenderer = ImageRenderer(content: vInteractive.frame(width: 240, height: 140))
        tmRenderer.scale = 1
        XCTAssertNotNil(tmRenderer.cgImage)

        let hmRenderer = ImageRenderer(content: vHeatmapInteractive.frame(width: 240, height: 140))
        hmRenderer.scale = 1
        XCTAssertNotNil(hmRenderer.cgImage)
    }
    #endif
}
