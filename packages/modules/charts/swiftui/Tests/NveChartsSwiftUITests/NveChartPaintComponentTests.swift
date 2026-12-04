import CNveAbi
import CoreGraphics
import Foundation
import NveChartsApple
@testable import NveChartsSwiftUI
import NveHost
import NveSwiftUI
import NveSwiftUITestSupport
import SwiftUI
import XCTest

private func buildChartSpecBytes(
    kind: NveChartKind,
    flags: UInt32 = 0,
    yScale: NveAxisScale = .linear,
    opCount: UInt32,
    bodyBuilder: (inout [UInt32]) -> Void
) -> [UInt8] {
    var body: [UInt32] = [
        UInt32(kind.rawValue),
        flags,
        UInt32(yScale.rawValue),
        UInt32(NveAxisFormat.number.rawValue),
        UInt32(NveTreemapWeighting.sqrt.rawValue),
        Float(0).bitPattern,
        Float(100).bitPattern,
    ]
    bodyBuilder(&body)
    let bodyBytes = nvePackU32Words(body)
    var hasher = Xxh64Hasher(seed: 0)
    hasher.update(bodyBytes)
    let digest = hasher.digest()
    var words: [UInt32] = [
        opCount,
        UInt32(truncatingIfNeeded: digest),
        UInt32(truncatingIfNeeded: digest >> 32),
    ]
    words.append(contentsOf: body)
    return nvePackU32Words(words)
}

@MainActor
private func renderChart(
    _ spec: NveChartSpecModel,
    palette: NveChartPalette = .defaultDark,
    selected: NveChartSelection? = nil,
    width: CGFloat = 160,
    height: CGFloat = 100
) throws -> CGImage {
    let r = ImageRenderer(content: Canvas { ctx, sz in
        NveChartCanvasRenderer.draw(NveChartModel(spec: spec, palette: palette, selected: selected), in: CGRect(origin: .zero, size: sz), into: &ctx)
    }.frame(width: width, height: height))
    r.scale = 1
    return try XCTUnwrap(r.cgImage)
}

final class NveChartPaintComponentTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NveSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testChartPaintComponentCachesDecodedSpecAndInvalidatesOnDirtyResource() throws {
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 160, height: 100))
        let chart = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 160, height: 100))
        d.setChildren(root, [chart])

        let specBytes = buildChartSpecBytes(kind: .bar, flags: NveChartSpecModel.flagShowAxes | NveChartSpecModel.flagShowGrid, opCount: 3) { b in
            b.append(contentsOf: [NveChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0]); nveEncodeStrWords(&b, "CPU")
            b.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(80).bitPattern]); nveEncodeStrWords(&b, "A")
            b.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(40).bitPattern]); nveEncodeStrWords(&b, "B")
        }
        let palMagenta = nvePackU32Words([
            Rgba.pack(10, 12, 16), Rgba.pack(24, 24, 28), Rgba.pack(80, 80, 90, 80), Rgba.pack(120, 120, 130),
            Rgba.pack(240, 240, 245), Rgba.pack(160, 160, 170), Rgba.pack(56, 189, 248), Rgba.pack(245, 158, 11),
            Rgba.pack(230, 30, 210), Rgba.pack(52, 211, 153), Rgba.pack(251, 191, 36), Rgba.pack(167, 139, 250),
            Rgba.pack(251, 113, 133), Rgba.pack(148, 163, 184),
        ])
        let palGreen = nvePackU32Words([
            Rgba.pack(10, 12, 16), Rgba.pack(24, 24, 28), Rgba.pack(80, 80, 90, 80), Rgba.pack(120, 120, 130),
            Rgba.pack(240, 240, 245), Rgba.pack(160, 160, 170), Rgba.pack(56, 189, 248), Rgba.pack(245, 158, 11),
            Rgba.pack(20, 225, 80), Rgba.pack(52, 211, 153), Rgba.pack(251, 191, 36), Rgba.pack(167, 139, 250),
            Rgba.pack(251, 113, 133), Rgba.pack(148, 163, 184),
        ])
        d.resources[10] = (NveChartsTables.Chart.specResourceKind.value, specBytes)
        d.resources[11] = (NveChartsTables.Chart.paletteResourceKind.value, palMagenta)
        d.edit(NveChartsTables.Chart.key, words: NveChartsTables.Chart.words, sparse: true, defaults: NveChartsTables.Chart.defaults, chart, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.spec, 10)
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.palette, 11)
        }

        let painter = NveChartPaintComponent()
        let controller = try d.makeController(surfaceId: 501, components: NveSwiftUIComponentRegistry([painter]))
        controller.store.sync()

        let cg1 = try XCTUnwrap(nveRenderScene(controller.store, width: 160, height: 100))
        XCTAssertGreaterThan(nveCountPixels(cg1) { r, g, b, a in a > 200 && r > 180 && b > 160 && g < 70 }, 300)
        XCTAssertEqual(painter.specDecodeCountForTesting, 1)
        XCTAssertEqual(painter.paletteDecodeCountForTesting, 1)

        // Warm redraw hits cache with ZERO re-decodes!
        _ = try XCTUnwrap(nveRenderScene(controller.store, width: 160, height: 100))
        XCTAssertEqual(painter.specDecodeCountForTesting, 1)
        XCTAssertEqual(painter.paletteDecodeCountForTesting, 1)

        // In-place dirty palette update invalidates palette cache while keeping spec cached!
        d.resources[11] = (NveChartsTables.Chart.paletteResourceKind.value, palGreen)
        d.frameId += 1
        d.dirtyResources = [11]
        controller.store.sync()
        let cg2 = try XCTUnwrap(nveRenderScene(controller.store, width: 160, height: 100))
        XCTAssertGreaterThan(nveCountPixels(cg2) { r, g, b, a in a > 200 && g > 180 && r < 70 }, 300)
        XCTAssertEqual(painter.specDecodeCountForTesting, 1)
        XCTAssertEqual(painter.paletteDecodeCountForTesting, 2)
    }

    @MainActor
    func testAllSevenChartKindsLog10ReferenceLinesAndReservedLabels() throws {
        // 1. StackedBar
        let stackedBytes = buildChartSpecBytes(kind: .stackedBar, flags: NveChartSpecModel.flagShowAxes, opCount: 4) { b in
            b.append(contentsOf: [NveChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0]); nveEncodeStrWords(&b, "S0")
            b.append(contentsOf: [NveChartSpecOpcode.seriesMeta.rawValue, 1, 1, 0]); nveEncodeStrWords(&b, "S1")
            b.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(40).bitPattern]); nveEncodeStrWords(&b, "Q1")
            b.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 1, Float(0).bitPattern, Float(50).bitPattern]); nveEncodeStrWords(&b, "Q1")
        }
        let stackedImg = try renderChart(try XCTUnwrap(NveChartSpecModel.decode(bytes: stackedBytes)))
        XCTAssertGreaterThan(nveCountPixels(stackedImg) { r, g, b, a in a > 200 && b > 180 && g > 120 }, 150, "StackedBar series0 cyan")
        XCTAssertGreaterThan(nveCountPixels(stackedImg) { r, g, b, a in a > 200 && g > 160 && b < 180 }, 150, "StackedBar series1 emerald")

        // 2. Line + ReferenceLine
        let lineBytes = buildChartSpecBytes(kind: .line, flags: NveChartSpecModel.flagShowAxes | NveChartSpecModel.flagShowGrid, opCount: 4) { b in
            b.append(contentsOf: [NveChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0]); nveEncodeStrWords(&b, "Lat")
            b.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(20).bitPattern]); nveEncodeStrWords(&b, "t0")
            b.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(90).bitPattern]); nveEncodeStrWords(&b, "t1")
            b.append(contentsOf: [NveChartSpecOpcode.referenceLine.rawValue, NveChartSpecModel.axisY, Float(50).bitPattern, 13, NveChartSpecModel.refLineFlagDashed]); nveEncodeStrWords(&b, "Budget")
        }
        let lineImg = try renderChart(try XCTUnwrap(NveChartSpecModel.decode(bytes: lineBytes)))
        XCTAssertGreaterThan(nveCountPixels(lineImg) { r, g, b, a in a > 200 && b > 180 && g > 120 }, 60, "Line stroke pixels")
        XCTAssertGreaterThan(nveCountPixels(lineImg) { r, g, b, a in a > 200 && r > 180 && g > 110 && b < 60 }, 30, "ReferenceLine amber pixels")

        // 3. Area
        let areaBytes = buildChartSpecBytes(kind: .area, flags: NveChartSpecModel.flagShowAxes, opCount: 3) { b in
            b.append(contentsOf: [NveChartSpecOpcode.seriesMeta.rawValue, 0, 4, 0]); nveEncodeStrWords(&b, "Mem")
            b.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(70).bitPattern]); nveEncodeStrWords(&b, "t0")
            b.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(80).bitPattern]); nveEncodeStrWords(&b, "t1")
        }
        let areaImg = try renderChart(try XCTUnwrap(NveChartSpecModel.decode(bytes: areaBytes)))
        XCTAssertGreaterThan(nveCountPixels(areaImg) { r, g, b, a in a > 200 && r > 45 && r > g + 15 }, 300, "Area fill + stroke")

        // 4. Sparkline
        let sparkBytes = buildChartSpecBytes(kind: .sparkline, flags: 0, opCount: 3) { b in
            b.append(contentsOf: [NveChartSpecOpcode.seriesMeta.rawValue, 0, 2, 0]); nveEncodeStrWords(&b, "")
            b.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(10).bitPattern]); nveEncodeStrWords(&b, "")
            b.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(90).bitPattern]); nveEncodeStrWords(&b, "")
        }
        let sparkImg = try renderChart(try XCTUnwrap(NveChartSpecModel.decode(bytes: sparkBytes)), width: 80, height: 32)
        XCTAssertGreaterThan(nveCountPixels(sparkImg) { r, g, b, a in a > 200 && r > 160 && g > 120 && b < 80 }, 40, "Sparkline amber stroke")

        // 5. Log10 bar with y <= 0 draws ZERO phantom bar pixels!
        let logZeroBytes = buildChartSpecBytes(kind: .bar, flags: 0, yScale: .log10, opCount: 3) { b in
            b.append(contentsOf: [NveChartSpecOpcode.seriesMeta.rawValue, 0, 4, 0]); nveEncodeStrWords(&b, "Zero")
            b.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(0).bitPattern]); nveEncodeStrWords(&b, "A")
            b.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(-5).bitPattern]); nveEncodeStrWords(&b, "B")
        }
        let logZeroImg = try renderChart(try XCTUnwrap(NveChartSpecModel.decode(bytes: logZeroBytes)))
        XCTAssertEqual(nveCountPixels(logZeroImg) { r, g, b, a in a > 200 && r > 150 && g < 140 }, 0, "Log10 y<=0 must draw zero phantom bars")

        // 6. Horizontal bar with xLabels + xTitle + yTitle draws text in reserved margins
        let hbarBytes = buildChartSpecBytes(kind: .bar, flags: NveChartSpecModel.flagHorizontal | NveChartSpecModel.flagShowAxes, opCount: 5) { b in
            b.append(contentsOf: [NveChartSpecOpcode.axisLabel.rawValue, NveChartSpecModel.axisX, 0]); nveEncodeStrWords(&b, "Alpha")
            b.append(contentsOf: [NveChartSpecOpcode.axisLabel.rawValue, NveChartSpecModel.axisXTitle, 0]); nveEncodeStrWords(&b, "Latency")
            b.append(contentsOf: [NveChartSpecOpcode.axisLabel.rawValue, NveChartSpecModel.axisYTitle, 0]); nveEncodeStrWords(&b, "Stage")
            b.append(contentsOf: [NveChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0]); nveEncodeStrWords(&b, "ms")
            b.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(75).bitPattern]); nveEncodeStrWords(&b, "Alpha")
        }
        let hbarImg = try renderChart(try XCTUnwrap(NveChartSpecModel.decode(bytes: hbarBytes)), width: 220, height: 110)
        // Left margin (0..<86) contains yTitle + xLabels glyphs brighter than dark bg (9,9,11)
        let leftMarginGlyphs = nveCountPixels(hbarImg, in: CGRect(x: 0, y: 12, width: 84, height: 70)) { r, g, b, a in a > 200 && r > 40 && g > 40 && b > 40 }
        XCTAssertGreaterThan(leftMarginGlyphs, 25, "Horizontal bar must draw xLabels and yTitle in left margin")

        // 7. Treemap + Heatmap + Forged Hash
        let treemapBytes = buildChartSpecBytes(kind: .treemap, opCount: 2) { b in
            b.append(contentsOf: [NveChartSpecOpcode.treemapGroup.rawValue, 0, 1, 0]); nveEncodeStrWords(&b, "Core")
            b.append(contentsOf: [NveChartSpecOpcode.treemapTile.rawValue, 0, Float(100).bitPattern, 1, NveChartSpecModel.tileFlagHatched])
            nveEncodeStrWords(&b, "Engine"); nveEncodeStrWords(&b, "100KB")
        }
        let tmImg = try renderChart(try XCTUnwrap(NveChartSpecModel.decode(bytes: treemapBytes)), width: 120, height: 80)
        XCTAssertGreaterThan(nveCountPixels(tmImg) { r, g, b, a in a > 200 && g > 70 && g > r }, 200)

        let hmBytes = buildChartSpecBytes(kind: .heatmap, opCount: 3) { b in
            b.append(contentsOf: [NveChartSpecOpcode.axisLabel.rawValue, NveChartSpecModel.axisX, 0]); nveEncodeStrWords(&b, "Col0")
            b.append(contentsOf: [NveChartSpecOpcode.axisLabel.rawValue, NveChartSpecModel.axisY, 0]); nveEncodeStrWords(&b, "Row0")
            b.append(contentsOf: [NveChartSpecOpcode.heatmapCell.rawValue, 0, 0, Float(99).bitPattern, 2, 0]); nveEncodeStrWords(&b, "99")
        }
        let hmImg = try renderChart(try XCTUnwrap(NveChartSpecModel.decode(bytes: hmBytes)), width: 140, height: 100)
        XCTAssertGreaterThan(nveCountPixels(hmImg) { r, g, b, a in a > 200 && r > 150 && g > 110 && b < 80 }, 200)
        let hmLeftLabels = nveCountPixels(hmImg, in: CGRect(x: 0, y: 10, width: 62, height: 70)) { r, g, b, a in a > 200 && r > 40 && g > 40 && b > 40 }
        XCTAssertGreaterThan(hmLeftLabels, 15, "Heatmap must draw yLabels in reserved left margin")

        // Forged hash fails cleanly with zero painted pixels
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 60, height: 40))
        let chart = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 60, height: 40))
        d.setChildren(root, [chart])
        var bad = treemapBytes; bad[4] ^= 0xFF
        d.resources[99] = (NveChartsTables.Chart.specResourceKind.value, bad)
        d.edit(NveChartsTables.Chart.key, words: NveChartsTables.Chart.words, sparse: true, defaults: NveChartsTables.Chart.defaults, chart, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.spec, 99)
        }
        let badCtrl = try d.makeController(surfaceId: 502, components: NveSwiftUIComponentRegistry([NveChartPaintComponent()]))
        badCtrl.store.sync()
        let badImg = try XCTUnwrap(nveRenderScene(badCtrl.store, width: 60, height: 40))
        XCTAssertEqual(nveCountPixels(badImg) { _, _, _, a in a > 0 }, 0)
    }

    @MainActor
    func testChartPaintComponentSelectionReadsWithoutInvalidatingCachedSpec() throws {
        let d = NveSwiftUISceneDouble.shared
        let width: CGFloat = 200
        let height: CGFloat = 120
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: width, height: height))
        let chart = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: width, height: height))
        d.setChildren(root, [chart])

        let treemapBytes = buildChartSpecBytes(kind: .treemap, opCount: 3) { b in
            b.append(contentsOf: [NveChartSpecOpcode.treemapGroup.rawValue, 0, 1, 0]); nveEncodeStrWords(&b, "Core")
            b.append(contentsOf: [NveChartSpecOpcode.treemapTile.rawValue, 0, Float(100).bitPattern, 1, 0])
            nveEncodeStrWords(&b, "store"); nveEncodeStrWords(&b, "L2")
            b.append(contentsOf: [NveChartSpecOpcode.treemapTile.rawValue, 0, Float(64).bitPattern, 2, 0])
            nveEncodeStrWords(&b, "abi"); nveEncodeStrWords(&b, "L2")
        }
        // Distinctive vivid magenta focus color (255, 20, 220) to verify focus border pixels unambiguously.
        let palWords: [UInt32] = [
            Rgba.pack(10, 12, 16), Rgba.pack(24, 24, 28), Rgba.pack(80, 80, 90, 80), Rgba.pack(120, 120, 130),
            Rgba.pack(240, 240, 245), Rgba.pack(160, 160, 170), Rgba.pack(255, 20, 220), Rgba.pack(245, 158, 11),
            Rgba.pack(56, 189, 248), Rgba.pack(52, 211, 153), Rgba.pack(251, 191, 36), Rgba.pack(167, 139, 250),
            Rgba.pack(251, 113, 133), Rgba.pack(148, 163, 184),
        ]
        let palBytes = nvePackU32Words(palWords)
        d.resources[20] = (NveChartsTables.Chart.specResourceKind.value, treemapBytes)
        d.resources[21] = (NveChartsTables.Chart.paletteResourceKind.value, palBytes)

        d.edit(NveChartsTables.Chart.key, words: NveChartsTables.Chart.words, sparse: true, defaults: NveChartsTables.Chart.defaults, chart, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.spec, 20)
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.palette, 21)
        }

        let isFocusPixel: (UInt8, UInt8, UInt8, UInt8) -> Bool = { r, g, b, a in
            a > 200 && r > 180 && b > 150 && g < 90
        }

        let painter = NveChartPaintComponent()
        let controller = try d.makeController(surfaceId: 503, components: NveSwiftUIComponentRegistry([painter]))
        controller.store.sync()

        // Frame 1: unselected -> zero focus stroke pixels, 1 spec decode, 1 palette decode.
        let cgNone = try XCTUnwrap(nveRenderScene(controller.store, width: width, height: height))
        XCTAssertEqual(nveCountPixels(cgNone, matching: isFocusPixel), 0, "Unselected treemap must draw zero focus border pixels")
        XCTAssertEqual(painter.specDecodeCountForTesting, 1)
        XCTAssertEqual(painter.paletteDecodeCountForTesting, 1)

        // Frame 2: select tile (0, 1) -> renders focus border WITHOUT re-decoding spec or palette!
        d.edit(NveChartsTables.Chart.key, words: NveChartsTables.Chart.words, sparse: true, defaults: NveChartsTables.Chart.defaults, chart, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.spec, 20)
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.palette, 21)
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.selectedGroup, 0)
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.selectedItem, 1)
        }
        d.frameId += 1
        controller.store.sync()
        let cgSel1 = try XCTUnwrap(nveRenderScene(controller.store, width: width, height: height))
        XCTAssertGreaterThan(nveCountPixels(cgSel1, matching: isFocusPixel), 60, "Selected treemap tile (0,1) must render focus stroke")
        XCTAssertEqual(painter.specDecodeCountForTesting, 1, "Selection change must NOT invalidate cached spec")
        XCTAssertEqual(painter.paletteDecodeCountForTesting, 1, "Selection change must NOT invalidate cached palette")

        // Frame 3: select tile (0, 0) -> focus stroke moves to tile (0, 0) with zero re-decodes.
        d.edit(NveChartsTables.Chart.key, words: NveChartsTables.Chart.words, sparse: true, defaults: NveChartsTables.Chart.defaults, chart, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.spec, 20)
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.palette, 21)
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.selectedGroup, 0)
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.selectedItem, 0)
        }
        d.frameId += 1
        controller.store.sync()
        let cgSel0 = try XCTUnwrap(nveRenderScene(controller.store, width: width, height: height))
        let spec = try XCTUnwrap(NveChartSpecModel.decode(bytes: treemapBytes))
        let frame = NveChartLayout.computeChartFrame(spec: spec, width: Double(width), height: Double(height))
        let layout = NveChartLayout.computeTreemap(spec: spec, refWidth: frame.plot.w, refHeight: frame.plot.h)
        let tile0 = try XCTUnwrap(layout.tiles.first { $0.groupIdx == 0 && $0.itemIdx == 0 })
        let tile0Rect = CGRect(
            x: frame.plot.x + tile0.rect.x * frame.plot.w - 3,
            y: frame.plot.y + tile0.rect.y * frame.plot.h - 3,
            width: tile0.rect.w * frame.plot.w + 6,
            height: tile0.rect.h * frame.plot.h + 6
        )
        XCTAssertGreaterThan(nveCountPixels(cgSel0, in: tile0Rect, matching: isFocusPixel), 60, "Focus stroke must move to tile (0,0)")
        XCTAssertEqual(painter.specDecodeCountForTesting, 1)
        XCTAssertEqual(painter.paletteDecodeCountForTesting, 1)

        // Frame 4: half-set selection (only selectedGroup set, selectedItem cleared) -> treated as unselected.
        d.edit(NveChartsTables.Chart.key, words: NveChartsTables.Chart.words, sparse: true, defaults: NveChartsTables.Chart.defaults, chart, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.spec, 20)
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.palette, 21)
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.selectedGroup, 0)
            $0[Int(NveChartsTables.Chart.selectedItem.word)] = 0
        }
        d.frameId += 1
        controller.store.sync()
        let cgHalf = try XCTUnwrap(nveRenderScene(controller.store, width: width, height: height))
        XCTAssertEqual(nveCountPixels(cgHalf, matching: isFocusPixel), 0, "Half-set selection must render zero focus border pixels")
        XCTAssertEqual(painter.specDecodeCountForTesting, 1)
        XCTAssertEqual(painter.paletteDecodeCountForTesting, 1)

        // Heatmap selection highlighting + pixel-exact alignment with NveChartLayout.hitTestChart.
        let hmBytes = buildChartSpecBytes(kind: .heatmap, opCount: 7) { b in
            b.append(contentsOf: [NveChartSpecOpcode.axisLabel.rawValue, NveChartSpecModel.axisX, 0]); nveEncodeStrWords(&b, "C0")
            b.append(contentsOf: [NveChartSpecOpcode.axisLabel.rawValue, NveChartSpecModel.axisX, 1]); nveEncodeStrWords(&b, "C1")
            b.append(contentsOf: [NveChartSpecOpcode.axisLabel.rawValue, NveChartSpecModel.axisY, 0]); nveEncodeStrWords(&b, "R0")
            b.append(contentsOf: [NveChartSpecOpcode.axisLabel.rawValue, NveChartSpecModel.axisY, 1]); nveEncodeStrWords(&b, "R1")
            b.append(contentsOf: [NveChartSpecOpcode.heatmapCell.rawValue, 0, 0, Float(10).bitPattern, 1, 0]); nveEncodeStrWords(&b, "10")
            b.append(contentsOf: [NveChartSpecOpcode.heatmapCell.rawValue, 0, 1, Float(20).bitPattern, 1, 0]); nveEncodeStrWords(&b, "20")
            b.append(contentsOf: [NveChartSpecOpcode.heatmapCell.rawValue, 1, 0, Float(30).bitPattern, 1, 0]); nveEncodeStrWords(&b, "30")
        }
        let hmSpec = try XCTUnwrap(NveChartSpecModel.decode(bytes: hmBytes))
        let focusPal = try XCTUnwrap(NveChartPalette.decode(bytes: palBytes))
        let hmNone = try renderChart(hmSpec, palette: focusPal, selected: nil, width: 200, height: 120)
        XCTAssertEqual(nveCountPixels(hmNone, matching: isFocusPixel), 0)

        let hmSel = NveChartSelection(groupIdx: 0, itemIdx: 1)
        let hmSelected = try renderChart(hmSpec, palette: focusPal, selected: hmSel, width: 200, height: 120)
        let hmFrame = NveChartLayout.computeChartFrame(spec: hmSpec, width: 200, height: 120)
        let hmLayout = NveChartLayout.computeHeatmapLayout(spec: hmSpec, plot: hmFrame.plot)
        let cell01 = try XCTUnwrap(hmLayout.cells.first { $0.row == 0 && $0.col == 1 })
        let cell10 = try XCTUnwrap(hmLayout.cells.first { $0.row == 1 && $0.col == 0 })
        let cell01Rect = CGRect(x: cell01.x - 3, y: cell01.y - 3, width: cell01.w + 6, height: cell01.h + 6)
        let cell10Rect = CGRect(x: cell10.x, y: cell10.y, width: cell10.w, height: cell10.h)
        XCTAssertGreaterThan(nveCountPixels(hmSelected, in: cell01Rect, matching: isFocusPixel), 50, "Selected heatmap cell (0,1) must draw focus stroke")
        XCTAssertEqual(nveCountPixels(hmSelected, in: cell10Rect, matching: isFocusPixel), 0, "Unselected heatmap cell (1,0) must not draw focus stroke")
        XCTAssertEqual(
            NveChartLayout.hitTestChart(spec: hmSpec, width: 200, height: 120, x: cell01.x + cell01.w * 0.5, y: cell01.y + cell01.h * 0.5),
            hmSel
        )
    }
}
