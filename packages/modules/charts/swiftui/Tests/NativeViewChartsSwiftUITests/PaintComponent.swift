import CNvAbi
import CoreGraphics
import Foundation
import NativeViewChartsApple
@testable import NativeViewChartsSwiftUI
import NativeViewHost
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import SwiftUI
import XCTest

private func buildChartSpecBytes(
    kind: NvChartKind,
    flags: UInt32 = 0,
    yScale: NvAxisScale = .linear,
    opCount: UInt32,
    bodyBuilder: (inout [UInt32]) -> Void
) -> [UInt8] {
    var body: [UInt32] = [
        UInt32(kind.rawValue),
        flags,
        UInt32(yScale.rawValue),
        UInt32(NvAxisFormat.number.rawValue),
        UInt32(NvTreemapWeighting.sqrt.rawValue),
        Float(0).bitPattern,
        Float(100).bitPattern,
    ]
    bodyBuilder(&body)
    let bodyBytes = nvPackU32Words(body)
    var hasher = Xxh64Hasher(seed: 0)
    hasher.update(bodyBytes)
    let digest = hasher.digest()
    var words: [UInt32] = [
        opCount,
        UInt32(truncatingIfNeeded: digest),
        UInt32(truncatingIfNeeded: digest >> 32),
    ]
    words.append(contentsOf: body)
    return nvPackU32Words(words)
}

@MainActor
private func renderChart(
    _ spec: NvChartSpecModel,
    palette: NvChartPalette = .defaultDark,
    selected: NvChartSelection? = nil,
    width: CGFloat = 160,
    height: CGFloat = 100
) throws -> CGImage {
    let r = ImageRenderer(content: Canvas { ctx, sz in
        NvChartCanvasRenderer.draw(NvChartModel(spec: spec, palette: palette, selected: selected), in: CGRect(origin: .zero, size: sz), into: &ctx)
    }.frame(width: width, height: height))
    r.scale = 1
    return try XCTUnwrap(r.cgImage)
}

final class NvChartPaintComponentTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testChartPaintComponentCachesDecodedSpecAndInvalidatesOnDirtyResource() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 160, height: 100))
        let chart = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 160, height: 100))
        d.setChildren(root, [chart])

        let specBytes = buildChartSpecBytes(kind: .bar, flags: NvChartSpecModel.flagShowAxes | NvChartSpecModel.flagShowGrid, opCount: 3) { b in
            b.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0]); nvEncodeStrWords(&b, "CPU")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(80).bitPattern]); nvEncodeStrWords(&b, "A")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(40).bitPattern]); nvEncodeStrWords(&b, "B")
        }
        let palMagenta = nvPackU32Words([
            Rgba.pack(10, 12, 16), Rgba.pack(24, 24, 28), Rgba.pack(80, 80, 90, 80), Rgba.pack(120, 120, 130),
            Rgba.pack(240, 240, 245), Rgba.pack(160, 160, 170), Rgba.pack(56, 189, 248), Rgba.pack(245, 158, 11),
            Rgba.pack(230, 30, 210), Rgba.pack(52, 211, 153), Rgba.pack(251, 191, 36), Rgba.pack(167, 139, 250),
            Rgba.pack(251, 113, 133), Rgba.pack(148, 163, 184),
        ])
        let palGreen = nvPackU32Words([
            Rgba.pack(10, 12, 16), Rgba.pack(24, 24, 28), Rgba.pack(80, 80, 90, 80), Rgba.pack(120, 120, 130),
            Rgba.pack(240, 240, 245), Rgba.pack(160, 160, 170), Rgba.pack(56, 189, 248), Rgba.pack(245, 158, 11),
            Rgba.pack(20, 225, 80), Rgba.pack(52, 211, 153), Rgba.pack(251, 191, 36), Rgba.pack(167, 139, 250),
            Rgba.pack(251, 113, 133), Rgba.pack(148, 163, 184),
        ])
        d.resources[10] = (NvChartsTables.Chart.specResourceKind.value, specBytes)
        d.resources[11] = (NvChartsTables.Chart.paletteResourceKind.value, palMagenta)
        d.edit(NvChartsTables.Chart.key, words: NvChartsTables.Chart.words, sparse: true, defaults: NvChartsTables.Chart.defaults, chart, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.spec, 10)
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.palette, 11)
        }

        let painter = NvChartPaintComponent()
        let controller = try d.makeController(surfaceId: 501, components: NvSwiftUIComponentRegistry([painter]))
        controller.store.sync()

        let cg1 = try XCTUnwrap(nvRenderScene(controller.store, width: 160, height: 100))
        XCTAssertGreaterThan(nvCountPixels(cg1) { r, g, b, a in a > 200 && r > 180 && b > 160 && g < 70 }, 300)
        XCTAssertEqual(painter.specDecodeCountForTesting, 1)
        XCTAssertEqual(painter.paletteDecodeCountForTesting, 1)

        // Warm redraw hits cache with ZERO re-decodes!
        _ = try XCTUnwrap(nvRenderScene(controller.store, width: 160, height: 100))
        XCTAssertEqual(painter.specDecodeCountForTesting, 1)
        XCTAssertEqual(painter.paletteDecodeCountForTesting, 1)

        // In-place dirty palette update invalidates palette cache while keeping spec cached!
        d.resources[11] = (NvChartsTables.Chart.paletteResourceKind.value, palGreen)
        d.frameId += 1
        d.dirtyResources = [11]
        controller.store.sync()
        let cg2 = try XCTUnwrap(nvRenderScene(controller.store, width: 160, height: 100))
        XCTAssertGreaterThan(nvCountPixels(cg2) { r, g, b, a in a > 200 && g > 180 && r < 70 }, 300)
        XCTAssertEqual(painter.specDecodeCountForTesting, 1)
        XCTAssertEqual(painter.paletteDecodeCountForTesting, 2)
    }

    @MainActor
    func testAllSevenChartKindsLog10ReferenceLinesAndReservedLabels() throws {
        // 1. StackedBar
        let stackedBytes = buildChartSpecBytes(kind: .stackedBar, flags: NvChartSpecModel.flagShowAxes, opCount: 4) { b in
            b.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0]); nvEncodeStrWords(&b, "S0")
            b.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, 1, 1, 0]); nvEncodeStrWords(&b, "S1")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(40).bitPattern]); nvEncodeStrWords(&b, "Q1")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 1, Float(0).bitPattern, Float(50).bitPattern]); nvEncodeStrWords(&b, "Q1")
        }
        let stackedImg = try renderChart(try XCTUnwrap(NvChartSpecModel.decode(bytes: stackedBytes)))
        XCTAssertGreaterThan(nvCountPixels(stackedImg) { r, g, b, a in a > 200 && b > 180 && g > 120 }, 150, "StackedBar series0 cyan")
        XCTAssertGreaterThan(nvCountPixels(stackedImg) { r, g, b, a in a > 200 && g > 160 && b < 180 }, 150, "StackedBar series1 emerald")

        // 2. Line + ReferenceLine
        let lineBytes = buildChartSpecBytes(kind: .line, flags: NvChartSpecModel.flagShowAxes | NvChartSpecModel.flagShowGrid, opCount: 4) { b in
            b.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0]); nvEncodeStrWords(&b, "Lat")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(20).bitPattern]); nvEncodeStrWords(&b, "t0")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(90).bitPattern]); nvEncodeStrWords(&b, "t1")
            b.append(contentsOf: [NvChartSpecOpcode.referenceLine.rawValue, NvChartSpecModel.axisY, Float(50).bitPattern, 13, NvChartSpecModel.refLineFlagDashed]); nvEncodeStrWords(&b, "Budget")
        }
        let lineImg = try renderChart(try XCTUnwrap(NvChartSpecModel.decode(bytes: lineBytes)))
        XCTAssertGreaterThan(nvCountPixels(lineImg) { r, g, b, a in a > 200 && b > 180 && g > 120 }, 60, "Line stroke pixels")
        XCTAssertGreaterThan(nvCountPixels(lineImg) { r, g, b, a in a > 200 && r > 180 && g > 110 && b < 60 }, 30, "ReferenceLine amber pixels")

        // 3. Area
        let areaBytes = buildChartSpecBytes(kind: .area, flags: NvChartSpecModel.flagShowAxes, opCount: 3) { b in
            b.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, 0, 4, 0]); nvEncodeStrWords(&b, "Mem")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(70).bitPattern]); nvEncodeStrWords(&b, "t0")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(80).bitPattern]); nvEncodeStrWords(&b, "t1")
        }
        let areaImg = try renderChart(try XCTUnwrap(NvChartSpecModel.decode(bytes: areaBytes)))
        XCTAssertGreaterThan(nvCountPixels(areaImg) { r, g, b, a in a > 200 && r > 45 && r > g + 15 }, 300, "Area fill + stroke")

        // 4. Sparkline
        let sparkBytes = buildChartSpecBytes(kind: .sparkline, flags: 0, opCount: 3) { b in
            b.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, 0, 2, 0]); nvEncodeStrWords(&b, "")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(10).bitPattern]); nvEncodeStrWords(&b, "")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(90).bitPattern]); nvEncodeStrWords(&b, "")
        }
        let sparkImg = try renderChart(try XCTUnwrap(NvChartSpecModel.decode(bytes: sparkBytes)), width: 80, height: 32)
        XCTAssertGreaterThan(nvCountPixels(sparkImg) { r, g, b, a in a > 200 && r > 160 && g > 120 && b < 80 }, 40, "Sparkline amber stroke")

        // 5. Log10 bar with y <= 0 draws ZERO phantom bar pixels!
        let logZeroBytes = buildChartSpecBytes(kind: .bar, flags: 0, yScale: .log10, opCount: 3) { b in
            b.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, 0, 4, 0]); nvEncodeStrWords(&b, "Zero")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(0).bitPattern]); nvEncodeStrWords(&b, "A")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(-5).bitPattern]); nvEncodeStrWords(&b, "B")
        }
        let logZeroImg = try renderChart(try XCTUnwrap(NvChartSpecModel.decode(bytes: logZeroBytes)))
        XCTAssertEqual(nvCountPixels(logZeroImg) { r, g, b, a in a > 200 && r > 150 && g < 140 }, 0, "Log10 y<=0 must draw zero phantom bars")

        // 6. Horizontal bar with xLabels + xTitle + yTitle draws text in reserved margins
        let hbarBytes = buildChartSpecBytes(kind: .bar, flags: NvChartSpecModel.flagHorizontal | NvChartSpecModel.flagShowAxes, opCount: 5) { b in
            b.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisX, 0]); nvEncodeStrWords(&b, "Alpha")
            b.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisXTitle, 0]); nvEncodeStrWords(&b, "Latency")
            b.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisYTitle, 0]); nvEncodeStrWords(&b, "Stage")
            b.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0]); nvEncodeStrWords(&b, "ms")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(75).bitPattern]); nvEncodeStrWords(&b, "Alpha")
        }
        let hbarImg = try renderChart(try XCTUnwrap(NvChartSpecModel.decode(bytes: hbarBytes)), width: 220, height: 110)
        // Left margin (0..<86) contains yTitle + xLabels glyphs brighter than dark bg (9,9,11)
        let leftMarginGlyphs = nvCountPixels(hbarImg, in: CGRect(x: 0, y: 12, width: 84, height: 70)) { r, g, b, a in a > 200 && r > 40 && g > 40 && b > 40 }
        XCTAssertGreaterThan(leftMarginGlyphs, 25, "Horizontal bar must draw xLabels and yTitle in left margin")

        // 7. Treemap + Heatmap + Forged Hash
        let treemapBytes = buildChartSpecBytes(kind: .treemap, opCount: 2) { b in
            b.append(contentsOf: [NvChartSpecOpcode.treemapGroup.rawValue, 0, 1, 0]); nvEncodeStrWords(&b, "Core")
            b.append(contentsOf: [NvChartSpecOpcode.treemapTile.rawValue, 0, Float(100).bitPattern, 1, NvChartSpecModel.tileFlagHatched])
            nvEncodeStrWords(&b, "Engine"); nvEncodeStrWords(&b, "100KB")
        }
        let tmImg = try renderChart(try XCTUnwrap(NvChartSpecModel.decode(bytes: treemapBytes)), width: 120, height: 80)
        XCTAssertGreaterThan(nvCountPixels(tmImg) { r, g, b, a in a > 200 && g > 70 && g > r }, 200)

        let hmBytes = buildChartSpecBytes(kind: .heatmap, opCount: 3) { b in
            b.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisX, 0]); nvEncodeStrWords(&b, "Col0")
            b.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisY, 0]); nvEncodeStrWords(&b, "Row0")
            b.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, 0, 0, Float(99).bitPattern, 2, 0]); nvEncodeStrWords(&b, "99")
        }
        let hmImg = try renderChart(try XCTUnwrap(NvChartSpecModel.decode(bytes: hmBytes)), width: 140, height: 100)
        XCTAssertGreaterThan(nvCountPixels(hmImg) { r, g, b, a in a > 200 && r > 60 && g > 45 && b < 40 && r > b + 40 }, 200)
        let hmLeftLabels = nvCountPixels(hmImg, in: CGRect(x: 0, y: 10, width: 62, height: 70)) { r, g, b, a in a > 200 && r > 40 && g > 40 && b > 40 }
        XCTAssertGreaterThan(hmLeftLabels, 15, "Heatmap must draw yLabels in reserved left margin")

        // Forged hash fails cleanly with zero painted pixels
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 60, height: 40))
        let chart = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 60, height: 40))
        d.setChildren(root, [chart])
        var bad = treemapBytes; bad[4] ^= 0xFF
        d.resources[99] = (NvChartsTables.Chart.specResourceKind.value, bad)
        d.edit(NvChartsTables.Chart.key, words: NvChartsTables.Chart.words, sparse: true, defaults: NvChartsTables.Chart.defaults, chart, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.spec, 99)
        }
        let badCtrl = try d.makeController(surfaceId: 502, components: NvSwiftUIComponentRegistry([NvChartPaintComponent()]))
        badCtrl.store.sync()
        let badImg = try XCTUnwrap(nvRenderScene(badCtrl.store, width: 60, height: 40))
        XCTAssertEqual(nvCountPixels(badImg) { _, _, _, a in a > 0 }, 0)
    }

    @MainActor
    func testChartPaintComponentSelectionReadsWithoutInvalidatingCachedSpec() throws {
        let d = NvSwiftUISceneDouble.shared
        let width: CGFloat = 200
        let height: CGFloat = 120
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: width, height: height))
        let chart = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: width, height: height))
        d.setChildren(root, [chart])

        let treemapBytes = buildChartSpecBytes(kind: .treemap, opCount: 3) { b in
            b.append(contentsOf: [NvChartSpecOpcode.treemapGroup.rawValue, 0, 1, 0]); nvEncodeStrWords(&b, "Core")
            b.append(contentsOf: [NvChartSpecOpcode.treemapTile.rawValue, 0, Float(100).bitPattern, 1, 0])
            nvEncodeStrWords(&b, "store"); nvEncodeStrWords(&b, "L2")
            b.append(contentsOf: [NvChartSpecOpcode.treemapTile.rawValue, 0, Float(64).bitPattern, 2, 0])
            nvEncodeStrWords(&b, "abi"); nvEncodeStrWords(&b, "L2")
        }
        // Distinctive vivid magenta focus color (255, 20, 220) to verify focus border pixels unambiguously.
        let palWords: [UInt32] = [
            Rgba.pack(10, 12, 16), Rgba.pack(24, 24, 28), Rgba.pack(80, 80, 90, 80), Rgba.pack(120, 120, 130),
            Rgba.pack(240, 240, 245), Rgba.pack(160, 160, 170), Rgba.pack(255, 20, 220), Rgba.pack(245, 158, 11),
            Rgba.pack(56, 189, 248), Rgba.pack(52, 211, 153), Rgba.pack(251, 191, 36), Rgba.pack(167, 139, 250),
            Rgba.pack(251, 113, 133), Rgba.pack(148, 163, 184),
        ]
        let palBytes = nvPackU32Words(palWords)
        d.resources[20] = (NvChartsTables.Chart.specResourceKind.value, treemapBytes)
        d.resources[21] = (NvChartsTables.Chart.paletteResourceKind.value, palBytes)

        d.edit(NvChartsTables.Chart.key, words: NvChartsTables.Chart.words, sparse: true, defaults: NvChartsTables.Chart.defaults, chart, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.spec, 20)
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.palette, 21)
        }

        let isFocusPixel: (UInt8, UInt8, UInt8, UInt8) -> Bool = { r, g, b, a in
            a > 200 && r > 180 && b > 150 && g < 90
        }

        let painter = NvChartPaintComponent()
        let controller = try d.makeController(surfaceId: 503, components: NvSwiftUIComponentRegistry([painter]))
        controller.store.sync()

        // Frame 1: unselected -> zero focus stroke pixels, 1 spec decode, 1 palette decode.
        let cgNone = try XCTUnwrap(nvRenderScene(controller.store, width: width, height: height))
        XCTAssertEqual(nvCountPixels(cgNone, matching: isFocusPixel), 0, "Unselected treemap must draw zero focus border pixels")
        XCTAssertEqual(painter.specDecodeCountForTesting, 1)
        XCTAssertEqual(painter.paletteDecodeCountForTesting, 1)

        // Frame 2: select tile (0, 1) -> renders focus border WITHOUT re-decoding spec or palette!
        d.edit(NvChartsTables.Chart.key, words: NvChartsTables.Chart.words, sparse: true, defaults: NvChartsTables.Chart.defaults, chart, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.spec, 20)
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.palette, 21)
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.selectedGroup, 0)
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.selectedItem, 1)
        }
        d.frameId += 1
        controller.store.sync()
        let cgSel1 = try XCTUnwrap(nvRenderScene(controller.store, width: width, height: height))
        XCTAssertGreaterThan(nvCountPixels(cgSel1, matching: isFocusPixel), 60, "Selected treemap tile (0,1) must render focus stroke")
        XCTAssertEqual(painter.specDecodeCountForTesting, 1, "Selection change must NOT invalidate cached spec")
        XCTAssertEqual(painter.paletteDecodeCountForTesting, 1, "Selection change must NOT invalidate cached palette")

        // Frame 3: select tile (0, 0) -> focus stroke moves to tile (0, 0) with zero re-decodes.
        d.edit(NvChartsTables.Chart.key, words: NvChartsTables.Chart.words, sparse: true, defaults: NvChartsTables.Chart.defaults, chart, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.spec, 20)
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.palette, 21)
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.selectedGroup, 0)
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.selectedItem, 0)
        }
        d.frameId += 1
        controller.store.sync()
        let cgSel0 = try XCTUnwrap(nvRenderScene(controller.store, width: width, height: height))
        let spec = try XCTUnwrap(NvChartSpecModel.decode(bytes: treemapBytes))
        let frame = NvChartLayout.computeChartFrame(spec: spec, width: Double(width), height: Double(height))
        let layout = NvChartLayout.computeTreemap(spec: spec, refWidth: frame.plot.w, refHeight: frame.plot.h)
        let tile0 = try XCTUnwrap(layout.tiles.first { $0.groupIdx == 0 && $0.itemIdx == 0 })
        let tile0Rect = CGRect(
            x: frame.plot.x + tile0.rect.x * frame.plot.w - 3,
            y: frame.plot.y + tile0.rect.y * frame.plot.h - 3,
            width: tile0.rect.w * frame.plot.w + 6,
            height: tile0.rect.h * frame.plot.h + 6
        )
        XCTAssertGreaterThan(nvCountPixels(cgSel0, in: tile0Rect, matching: isFocusPixel), 60, "Focus stroke must move to tile (0,0)")
        XCTAssertEqual(painter.specDecodeCountForTesting, 1)
        XCTAssertEqual(painter.paletteDecodeCountForTesting, 1)

        // Frame 4: half-set selection (only selectedGroup set, selectedItem cleared) -> treated as unselected.
        d.edit(NvChartsTables.Chart.key, words: NvChartsTables.Chart.words, sparse: true, defaults: NvChartsTables.Chart.defaults, chart, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.spec, 20)
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.palette, 21)
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.selectedGroup, 0)
            $0[Int(NvChartsTables.Chart.selectedItem.word)] = 0
        }
        d.frameId += 1
        controller.store.sync()
        let cgHalf = try XCTUnwrap(nvRenderScene(controller.store, width: width, height: height))
        XCTAssertEqual(nvCountPixels(cgHalf, matching: isFocusPixel), 0, "Half-set selection must render zero focus border pixels")
        XCTAssertEqual(painter.specDecodeCountForTesting, 1)
        XCTAssertEqual(painter.paletteDecodeCountForTesting, 1)

        // Heatmap selection highlighting + pixel-exact alignment with NvChartLayout.hitTestChart.
        let hmBytes = buildChartSpecBytes(kind: .heatmap, opCount: 7) { b in
            b.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisX, 0]); nvEncodeStrWords(&b, "C0")
            b.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisX, 1]); nvEncodeStrWords(&b, "C1")
            b.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisY, 0]); nvEncodeStrWords(&b, "R0")
            b.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisY, 1]); nvEncodeStrWords(&b, "R1")
            b.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, 0, 0, Float(10).bitPattern, 1, 0]); nvEncodeStrWords(&b, "10")
            b.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, 0, 1, Float(20).bitPattern, 1, 0]); nvEncodeStrWords(&b, "20")
            b.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, 1, 0, Float(30).bitPattern, 1, 0]); nvEncodeStrWords(&b, "30")
        }
        let hmSpec = try XCTUnwrap(NvChartSpecModel.decode(bytes: hmBytes))
        let focusPal = try XCTUnwrap(NvChartPalette.decode(bytes: palBytes))
        let hmNone = try renderChart(hmSpec, palette: focusPal, selected: nil, width: 200, height: 120)
        XCTAssertEqual(nvCountPixels(hmNone, matching: isFocusPixel), 0)

        let hmSel = NvChartSelection(groupIdx: 0, itemIdx: 1)
        let hmSelected = try renderChart(hmSpec, palette: focusPal, selected: hmSel, width: 200, height: 120)
        let hmFrame = NvChartLayout.computeChartFrame(spec: hmSpec, width: 200, height: 120)
        let hmLayout = NvChartLayout.computeHeatmapLayout(spec: hmSpec, plot: hmFrame.plot)
        let cell01 = try XCTUnwrap(hmLayout.cells.first { $0.row == 0 && $0.col == 1 })
        let cell10 = try XCTUnwrap(hmLayout.cells.first { $0.row == 1 && $0.col == 0 })
        let cell01Rect = CGRect(x: cell01.x - 3, y: cell01.y - 3, width: cell01.w + 6, height: cell01.h + 6)
        let cell10Rect = CGRect(x: cell10.x, y: cell10.y, width: cell10.w, height: cell10.h)
        XCTAssertGreaterThan(nvCountPixels(hmSelected, in: cell01Rect, matching: isFocusPixel), 50, "Selected heatmap cell (0,1) must draw focus stroke")
        XCTAssertEqual(nvCountPixels(hmSelected, in: cell10Rect, matching: isFocusPixel), 0, "Unselected heatmap cell (1,0) must not draw focus stroke")
        XCTAssertEqual(
            NvChartLayout.hitTestChart(spec: hmSpec, width: 200, height: 120, x: cell01.x + cell01.w * 0.5, y: cell01.y + cell01.h * 0.5),
            hmSel
        )
    }

    @MainActor
    func testCanonical160x96CrossHostChartParityMatrix() throws {
        func blendOver(_ dst: Rgba, _ src: Rgba, _ alpha: Double) -> (UInt8, UInt8, UInt8, UInt8) {
            let a = Int((255.0 * alpha).rounded())
            let inv = 255 - a
            let mix = { (s: UInt8, d: UInt8) -> UInt8 in UInt8((Int(s) * a + Int(d) * inv + 127) / 255) }
            return (mix(src.r, dst.r), mix(src.g, dst.g), mix(src.b, dst.b), 255)
        }
        func rgba(_ c: Rgba) -> (UInt8, UInt8, UInt8, UInt8) { (c.r, c.g, c.b, c.a) }
        func checkProbes(_ name: String, _ img: CGImage, _ probes: [(String, Int, Int, (UInt8, UInt8, UInt8, UInt8))], tol: Int = 4) {
            let w = img.width
            let h = img.height
            var buf = [UInt8](repeating: 0, count: w * h * 4)
            let cs = CGColorSpace(name: CGColorSpace.sRGB)!
            let ctx = CGContext(data: &buf, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            ctx.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
            for (label, x, y, exp) in probes {
                let off = (y * w + x) * 4
                let a = Int(buf[off + 3])
                let un = { (c: UInt8) -> Int in a == 0 ? 0 : min(255, (Int(c) * 255 + a / 2) / a) }
                let got = (un(buf[off]), un(buf[off + 1]), un(buf[off + 2]), a)
                XCTAssertTrue(
                    abs(got.0 - Int(exp.0)) <= tol && abs(got.1 - Int(exp.1)) <= tol &&
                        abs(got.2 - Int(exp.2)) <= tol && abs(got.3 - Int(exp.3)) <= tol,
                    "\(name) probe '\(label)' at (\(x),\(y)): got \(got) expected \(exp) +/-\(tol)"
                )
            }
        }

        let pal = NvChartPalette.defaultDark
        let bg = rgba(pal.bg)
        let s0 = rgba(pal.series[0])
        let s1 = rgba(pal.series[1])
        let th = rgba(pal.threshold)
        let boundsFlags = NvChartSpecModel.flagHasYMin | NvChartSpecModel.flagHasYMax
        let palBytes = nvPackU32Words([
            pal.bg.packed, pal.surface.packed, pal.grid.packed, pal.axis.packed,
            pal.text.packed, pal.textMuted.packed, pal.focus.packed, pal.threshold.packed,
            pal.series[0].packed, pal.series[1].packed, pal.series[2].packed,
            pal.series[3].packed, pal.series[4].packed, pal.series[5].packed,
        ])

        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 160, height: 96))
        let chart = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 160, height: 96))
        d.setChildren(root, [chart])
        d.resources[11] = (NvChartsTables.Chart.paletteResourceKind.value, palBytes)
        d.edit(NvChartsTables.Chart.key, words: NvChartsTables.Chart.words, sparse: true, defaults: NvChartsTables.Chart.defaults, chart, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.spec, 10)
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.palette, 11)
        }
        let painter = NvChartPaintComponent()
        let controller = try d.makeController(surfaceId: 602, components: NvSwiftUIComponentRegistry([painter]))
        func renderViaScene(_ specBytes: [UInt8]) throws -> CGImage {
            d.resources[10] = (NvChartsTables.Chart.specResourceKind.value, specBytes)
            d.frameId += 1
            d.dirtyResources = [10]
            controller.store.sync()
            return try XCTUnwrap(nvRenderScene(controller.store, width: 160, height: 96))
        }

        let barBytes = buildChartSpecBytes(kind: .stackedBar, flags: NvChartSpecModel.flagShowGrid | boundsFlags, opCount: 7) { b in
            b.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0]); nvEncodeStrWords(&b, "")
            b.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, 1, 1, 0]); nvEncodeStrWords(&b, "")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(40).bitPattern]); nvEncodeStrWords(&b, "")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(20).bitPattern]); nvEncodeStrWords(&b, "")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 1, Float(0).bitPattern, Float(40).bitPattern]); nvEncodeStrWords(&b, "")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 1, Float(1).bitPattern, Float(60).bitPattern]); nvEncodeStrWords(&b, "")
            b.append(contentsOf: [NvChartSpecOpcode.referenceLine.rawValue, NvChartSpecModel.axisY, Float(90).bitPattern, 13, 0]); nvEncodeStrWords(&b, "")
        }
        let barImg = try renderViaScene(barBytes)
        checkProbes("stacked_bar_160x96", barImg, [
            ("corner_transparent", 0, 0, (0, 0, 0, 0)), ("top_bg_strip", 80, 4, bg), ("sky_above_bars", 43, 15, bg),
            ("cat0_series0", 43, 71, s0), ("cat0_series1", 43, 41, s1), ("cat1_series0", 110, 79, s0),
            ("cat1_series1", 110, 49, s1), ("inter_bar_bg", 77, 60, bg), ("threshold_line", 110, 19, th),
        ])

        let areaBytes = buildChartSpecBytes(kind: .area, flags: boundsFlags, opCount: 4) { b in
            b.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, 0, 0, NvChartSpecModel.seriesFlagAreaFill]); nvEncodeStrWords(&b, "")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(20).bitPattern]); nvEncodeStrWords(&b, "")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(80).bitPattern]); nvEncodeStrWords(&b, "")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(2).bitPattern, Float(80).bitPattern]); nvEncodeStrWords(&b, "")
        }
        let areaImg = try renderViaScene(areaBytes)
        checkProbes("area_160x96", areaImg, [
            ("corner_transparent", 0, 0, (0, 0, 0, 0)), ("top_bg_strip", 80, 4, bg), ("above_ramp_bg", 24, 20, bg),
            ("flat_top_stroke", 110, 26, s0), ("area_fill_interior", 110, 56, blendOver(pal.bg, pal.series[0], 0.16)),
            ("below_plot_bg", 110, 91, bg),
        ])

        let hmBytes = buildChartSpecBytes(kind: .heatmap, flags: 0, opCount: 4) { b in
            b.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, 0, 0, Float(1).bitPattern, 0, 0]); nvEncodeStrWords(&b, "")
            b.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, 0, 1, Float(2).bitPattern, 1, 0]); nvEncodeStrWords(&b, "")
            b.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, 1, 0, Float(3).bitPattern, 2, 0]); nvEncodeStrWords(&b, "")
            b.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, 1, 1, Float(4).bitPattern, 4, 0]); nvEncodeStrWords(&b, "")
        }
        let hmImg = try renderViaScene(hmBytes)
        checkProbes("heatmap_160x96", hmImg, [
            ("corner_transparent", 0, 0, (0, 0, 0, 0)), ("top_bg_strip", 80, 4, bg),
            ("cell_0_0_series0", 45, 29, blendOver(pal.bg, pal.series[0], 0.28)),
            ("cell_0_1_series1", 114, 29, blendOver(pal.bg, pal.series[1], 0.28)),
            ("cell_1_0_series2", 45, 66, blendOver(pal.bg, pal.series[2], 0.28)),
            ("cell_1_1_series4", 114, 66, blendOver(pal.bg, pal.series[4], 0.28)),
            ("center_gap_bg", 79, 47, bg),
        ])
        XCTAssertEqual(painter.specDecodeCountForTesting, 3)
        XCTAssertEqual(painter.paletteDecodeCountForTesting, 1)
    }
}
