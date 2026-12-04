import Foundation
import NveHost
import XCTest
@testable import NveChartsApple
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
    kind: NveChartKind,
    flags: UInt32 = 0,
    weighting: NveTreemapWeighting = .sqrt,
    opCount: UInt32,
    opWords: [UInt32]
) -> [UInt8] {
    var body: [UInt32] = [
        UInt32(kind.rawValue),
        flags,
        UInt32(NveAxisScale.linear.rawValue),
        UInt32(NveAxisFormat.auto.rawValue),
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
    private var values: [NveChartSelection] = []

    func record(_ sel: NveChartSelection) {
        lock.lock()
        values.append(sel)
        lock.unlock()
    }

    var recorded: [NveChartSelection] {
        lock.lock()
        defer { lock.unlock() }
        return values
    }
}

final class NveChartSelectionTests: XCTestCase {
    private func makeTreemapSpec() throws -> NveChartSpecModel {
        var ops: [UInt32] = []
        var count: UInt32 = 0
        ops.append(contentsOf: [NveChartSpecOpcode.treemapGroup.rawValue, 0, 0, 0])
        appendStrWordsS("Core", to: &ops); count += 1
        ops.append(contentsOf: [NveChartSpecOpcode.treemapTile.rawValue, 0, Float(80).bitPattern, 0, 0])
        appendStrWordsS("abi", to: &ops); appendStrWordsS("L2", to: &ops); count += 1
        ops.append(contentsOf: [NveChartSpecOpcode.treemapTile.rawValue, 0, Float(40).bitPattern, 1, NveChartSpecModel.tileFlagHatched])
        appendStrWordsS("store", to: &ops); appendStrWordsS("L2", to: &ops); count += 1
        ops.append(contentsOf: [NveChartSpecOpcode.treemapGroup.rawValue, 1, 2, 0])
        appendStrWordsS("Modules", to: &ops); count += 1
        ops.append(contentsOf: [NveChartSpecOpcode.treemapTile.rawValue, 1, Float(60).bitPattern, 2, 0])
        appendStrWordsS("charts", to: &ops); appendStrWordsS("L3", to: &ops); count += 1
        return try XCTUnwrap(NveChartSpecModel.decode(bytes: encodeSpecS(kind: .treemap, weighting: .sqrt, opCount: count, opWords: ops)))
    }

    private func makeHeatmapSpec() throws -> NveChartSpecModel {
        var ops: [UInt32] = []
        var count: UInt32 = 0
        for (i, lbl) in ["Web", "Skia", "Apple"].enumerated() {
            ops.append(contentsOf: [NveChartSpecOpcode.axisLabel.rawValue, NveChartSpecModel.axisX, UInt32(i)])
            appendStrWordsS(lbl, to: &ops); count += 1
        }
        for (i, lbl) in ["Charts", "Gauge"].enumerated() {
            ops.append(contentsOf: [NveChartSpecOpcode.axisLabel.rawValue, NveChartSpecModel.axisY, UInt32(i)])
            appendStrWordsS(lbl, to: &ops); count += 1
        }
        let cells: [(UInt32, UInt32, Float, UInt32, String)] = [
            (0, 0, 2, 1, "L2"),
            (0, 1, 3, 0, "L3"),
            (0, 2, 2, 1, "L2"),
            (1, 0, 1, 2, "L1"),
        ]
        for (r, c, v, slot, lbl) in cells {
            ops.append(contentsOf: [NveChartSpecOpcode.heatmapCell.rawValue, r, c, v.bitPattern, slot, 0])
            appendStrWordsS(lbl, to: &ops); count += 1
        }
        return try XCTUnwrap(NveChartSpecModel.decode(bytes: encodeSpecS(kind: .heatmap, opCount: count, opWords: ops)))
    }

    func testChartSelectionSemanticsAndTableDecodeEdgeCases() throws {
        let a = NveChartSelection(groupIdx: 0, itemIdx: 1)
        let b = NveChartSelection(groupIdx: 0, itemIdx: 1)
        let c = NveChartSelection(groupIdx: 1, itemIdx: 0)
        XCTAssertEqual(a, b)
        XCTAssertNotEqual(a, c)
        XCTAssertEqual(Set([a, b, c]).count, 2)
        let sendableCheck: any Sendable = a
        XCTAssertNotNil(sendableCheck)

        // Default model has nil selection; explicit selection participates in Hashable/Equatable.
        let spec = try makeTreemapSpec()
        let mNil = NveChartModel(spec: spec)
        let mSel = NveChartModel(spec: spec, selected: a)
        XCTAssertNil(mNil.selected)
        XCTAssertEqual(mSel.selected, a)
        XCTAssertNotEqual(mNil, mSel)

        // Direct TableReader decode: both absent, half-set, zero (0, 0), and max (65535, 65535).
        func decodeSelection(groupWord: UInt32, itemWord: UInt32) -> NveChartSelection? {
            let words: [UInt32] = [0, 1, 0, 0, 0, 0, 0, groupWord, itemWord]
            let owners: [UInt32] = [1]
            let dir: [UInt32] = [0]
            var pages = [UInt32](repeating: 0, count: Int(nveRowIndexPageLen))
            pages[1] = 1
            return words.withUnsafeBufferPointer { wp in
                owners.withUnsafeBufferPointer { op in
                    dir.withUnsafeBufferPointer { dp in
                        pages.withUnsafeBufferPointer { pp in
                            guard let table = TableReader(
                                key: NveChartsTables.Chart.key,
                                slot: 0,
                                words: NveChartsTables.Chart.words,
                                rowCount: 1,
                                rows: wp,
                                owners: op,
                                rowIndexDir: dp,
                                rowIndexPages: pp
                            ) else {
                                XCTFail("Failed to build TableReader")
                                return nil
                            }
                            return NveChartSelection.decode(table: table, row: 0)
                        }
                    }
                }
            }
        }
        XCTAssertNil(decodeSelection(groupWord: 0, itemWord: 0))
        XCTAssertNil(decodeSelection(groupWord: (1 << 1) | 1, itemWord: 0))
        XCTAssertNil(decodeSelection(groupWord: 0, itemWord: (1 << 1) | 1))
        XCTAssertEqual(decodeSelection(groupWord: 1, itemWord: 1), NveChartSelection(groupIdx: 0, itemIdx: 0))
        XCTAssertEqual(
            decodeSelection(groupWord: (UInt32(UInt16.max) << 1) | 1, itemWord: (UInt32(UInt16.max) << 1) | 1),
            NveChartSelection(groupIdx: UInt16.max, itemIdx: UInt16.max)
        )
    }

    func testHitTestChartTreemapHeatmapBoundsAndNaN() throws {
        // 1. Treemap: every tile center hits its exact (groupIdx, itemIdx).
        let tm = try makeTreemapSpec()
        let tmFrame = NveChartLayout.computeChartFrame(spec: tm, width: 640, height: 360)
        let tmLayout = NveChartLayout.computeTreemap(spec: tm, refWidth: tmFrame.plot.w, refHeight: tmFrame.plot.h)
        XCTAssertEqual(tmLayout.tiles.count, 3)
        for tile in tmLayout.tiles {
            let tx = tmFrame.plot.x + tile.rect.x * tmFrame.plot.w
            let ty = tmFrame.plot.y + tile.rect.y * tmFrame.plot.h
            let tw = tile.rect.w * tmFrame.plot.w
            let th = tile.rect.h * tmFrame.plot.h
            let hit = NveChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: tx + tw * 0.5, y: ty + th * 0.5)
            XCTAssertEqual(hit, NveChartSelection(groupIdx: UInt16(tile.groupIdx), itemIdx: UInt16(tile.itemIdx)))
        }
        // Margins, out-of-bounds, NaN, and infinity return nil.
        XCTAssertNil(NveChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: 1, y: 1))
        XCTAssertNil(NveChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: -5, y: 100))
        XCTAssertNil(NveChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: 700, y: 100))
        XCTAssertNil(NveChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: 100, y: 400))
        XCTAssertNil(NveChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: .nan, y: 50))
        XCTAssertNil(NveChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: 50, y: .nan))
        XCTAssertNil(NveChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: .infinity, y: 50))
        XCTAssertNil(NveChartLayout.hitTestChart(spec: tm, width: 640, height: 360, x: 50, y: -.infinity))

        // Invalid/tiny width & height fall back to 640x320 matching Rust compute_chart_frame.
        let fallbackFrame = NveChartLayout.computeChartFrame(spec: tm, width: 0, height: .nan)
        XCTAssertEqual(fallbackFrame.width, 640)
        XCTAssertEqual(fallbackFrame.height, 320)
        let fbLayout = NveChartLayout.computeTreemap(spec: tm, refWidth: fallbackFrame.plot.w, refHeight: fallbackFrame.plot.h)
        let firstTile = try XCTUnwrap(fbLayout.tiles.first)
        let fbHit = NveChartLayout.hitTestChart(
            spec: tm,
            width: 0,
            height: .nan,
            x: fallbackFrame.plot.x + (firstTile.rect.x + firstTile.rect.w * 0.5) * fallbackFrame.plot.w,
            y: fallbackFrame.plot.y + (firstTile.rect.y + firstTile.rect.h * 0.5) * fallbackFrame.plot.h
        )
        XCTAssertEqual(fbHit, NveChartSelection(groupIdx: UInt16(firstTile.groupIdx), itemIdx: UInt16(firstTile.itemIdx)))

        // 2. Heatmap: every populated cell center hits (row, col); empty slot & margins return nil.
        let hm = try makeHeatmapSpec()
        let hmFrame = NveChartLayout.computeChartFrame(spec: hm, width: 400, height: 200)
        let hmLayout = NveChartLayout.computeHeatmapLayout(spec: hm, plot: hmFrame.plot)
        XCTAssertEqual(hmLayout.rows, 2)
        XCTAssertEqual(hmLayout.cols, 3)
        for cell in hmLayout.cells {
            let hit = NveChartLayout.hitTestChart(
                spec: hm,
                width: 400,
                height: 200,
                x: cell.x + cell.w * 0.5,
                y: cell.y + cell.h * 0.5
            )
            XCTAssertEqual(hit, NveChartSelection(groupIdx: UInt16(cell.row), itemIdx: UInt16(cell.col)))
        }
        // Empty cell (row 1, col 1) returns nil.
        let emptyX = hmFrame.plot.x + 1.0 * (hmLayout.cellW + hmLayout.gap) + hmLayout.cellW * 0.5
        let emptyY = hmFrame.plot.y + 1.0 * (hmLayout.cellH + hmLayout.gap) + hmLayout.cellH * 0.5
        XCTAssertNil(NveChartLayout.hitTestChart(spec: hm, width: 400, height: 200, x: emptyX, y: emptyY))
        // Left label margin, gap between cells, out-of-bounds, and NaN return nil.
        XCTAssertNil(NveChartLayout.hitTestChart(spec: hm, width: 400, height: 200, x: 10, y: hmFrame.plot.y + 10))
        XCTAssertNil(NveChartLayout.hitTestChart(spec: hm, width: 400, height: 200, x: hmFrame.plot.x + hmLayout.cellW + 1.0, y: hmFrame.plot.y + 10))
        XCTAssertNil(NveChartLayout.hitTestChart(spec: hm, width: 400, height: 200, x: 500, y: 100))
        XCTAssertNil(NveChartLayout.hitTestChart(spec: hm, width: 400, height: 200, x: .nan, y: 50))

        // 3. Non-selectable chart kinds always return nil.
        for kind in [NveChartKind.bar, .stackedBar, .line, .area, .sparkline] {
            var ops: [UInt32] = [NveChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0]
            appendStrWordsS("S", to: &ops)
            ops.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 0, 0, Float(10).bitPattern, 0])
            let spec = try XCTUnwrap(NveChartSpecModel.decode(bytes: encodeSpecS(kind: kind, opCount: 2, opWords: ops)))
            XCTAssertNil(NveChartLayout.hitTestChart(spec: spec, width: 320, height: 180, x: 160, y: 90))
        }
    }

    #if canImport(SwiftUI) && canImport(Charts)
    @MainActor
    func testChartViewWithSelectionAndOnSelect() throws {
        let tm = try makeTreemapSpec()
        let hm = try makeHeatmapSpec()
        let sel = NveChartSelection(groupIdx: 0, itemIdx: 1)
        let recorder = SelectionRecorder()

        let tmUnselected = NveChartModel(spec: tm, title: "Treemap")
        let tmSelected = NveChartModel(spec: tm, title: "Treemap", selected: sel)
        let hmSelected = NveChartModel(spec: hm, title: "Heatmap", selected: sel)

        let vStatic = NveChartView(model: tmUnselected)
        let vSelected = NveChartView(model: tmSelected)
        let vInteractive = NveChartView(model: tmSelected) { s in recorder.record(s) }
        let vInteractive2 = NveChartView(model: tmSelected) { s in recorder.record(s) }
        let vHeatmapInteractive = NveChartView(model: hmSelected) { s in recorder.record(s) }

        XCTAssertNotEqual(vStatic, vSelected)
        XCTAssertNotEqual(vSelected, vInteractive)
        XCTAssertEqual(vInteractive, vInteractive2)
        XCTAssertNil(vStatic.onSelect)
        XCTAssertNotNil(vInteractive.onSelect)

        // Evaluate view bodies and verify callback invocation.
        _ = vSelected.body
        _ = vInteractive.body
        _ = vHeatmapInteractive.body
        vInteractive.onSelect?(sel)
        vHeatmapInteractive.onSelect?(NveChartSelection(groupIdx: 1, itemIdx: 0))
        XCTAssertEqual(recorder.recorded, [sel, NveChartSelection(groupIdx: 1, itemIdx: 0)])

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
