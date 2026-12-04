import CNveAbi
import CoreGraphics
import Foundation
import NveCanvasApple
import NveCanvasSwiftUI
import NveChartsApple
import NveChartsSwiftUI
import NveDateTextApple
import NveDateTextSwiftUI
import NveGaugeApple
import NveGaugeSwiftUI
import NveHost
import NveImageApple
import NveImageSwiftUI
import NveMediaFit
import NveProgressApple
import NveProgressSwiftUI
import NveStandardSwift
import NveSvgApple
import NveSvgSwiftUI
import NveSwiftUI
import NveSwiftUITestSupport
import NveTextInputApple
import NveTextInputSwiftUI
import NveToggleApple
import NveToggleSwiftUI
import SwiftUI
import XCTest

final class NveStandardComponentsTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NveSwiftUISceneDouble.shared.reset()
    }

    func testStandardComponentsRegistersAllNineComponents() {
        let registry = NveStandardComponents.makeRegistry()
        XCTAssertEqual(registry.paintCount, 8)
        XCTAssertEqual(registry.overlayCount, 1)
        XCTAssertEqual(registry.count, 9)
        NveStandardComponents.register(on: registry)
        XCTAssertEqual(registry.paintCount, 8)
        XCTAssertEqual(registry.overlayCount, 1)
        XCTAssertEqual(registry.count, 9)
    }

    @MainActor
    func testStandardComponentsMountsAndPaintsTextInputEndToEnd() throws {
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 60))
        let input = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 200, height: 40))
        d.setChildren(root, [input])
        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, root) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(255, 255, 255))
        }
        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, input) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(255, 255, 255))
        }
        let val = d.intern("HELLO")
        let ph = d.intern("Email")
        d.edit(
            NveTextInputTables.TextInput.key, words: NveTextInputTables.TextInput.words,
            sparse: true, defaults: NveTextInputTables.TextInput.defaults, input, primary: true
        ) {
            NveSwiftUISceneDouble.putStr(&$0, NveTextInputTables.TextInput.value, val)
            NveSwiftUISceneDouble.putStr(&$0, NveTextInputTables.TextInput.placeholder, ph)
            NveSwiftUISceneDouble.put(&$0, NveTextInputTables.TextInput.inputKind, NveTextInputApple.NveInputKind.email.rawValue)
        }
        let controller = try d.makeController(surfaceId: 54, components: NveStandardComponents.makeRegistry())
        controller.store.sync()

        let inputs = controller.store.textInputs()
        XCTAssertEqual(inputs.count, 1)
        XCTAssertEqual(inputs[0].props.value, "HELLO")
        XCTAssertEqual(inputs[0].props.placeholder, "Email")
        XCTAssertEqual(inputs[0].props.inputKind, .email)
        XCTAssertEqual(controller.store.textInputValue(for: input), "HELLO")

        let a11y = controller.store.accessibilityElements()
        XCTAssertEqual(a11y.first?.role, .textField)
        XCTAssertEqual(a11y.first?.value, "HELLO")

        let cg = try XCTUnwrap(nveRenderScene(controller.store, width: 220, height: 60))
        let darkGlyphs = nveCountPixels(cg, in: CGRect(x: 12, y: 12, width: 196, height: 36)) { r, g, b, _ in
            r < 150 && g < 150 && b < 150
        }
        XCTAssertGreaterThan(darkGlyphs, 20, "standard-swift text-input passive fallback renders text")
    }

    @MainActor
    func testSceneRendererCanvasTransparentClearPreservesVisualBackgroundAndParentScene() throws {
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 80, height: 80))
        let canvasNode = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 60, height: 60))
        d.setChildren(root, [canvasNode])
        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, root) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(20, 200, 40))
        }
        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, canvasNode) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(240, 220, 20))
        }
        d.edit(NveCanvasTables.Canvas.key, words: NveCanvasTables.Canvas.words, sparse: true, defaults: NveCanvasTables.Canvas.defaults, canvasNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveCanvasTables.Canvas.drawList, 19)
            NveSwiftUISceneDouble.put(&$0, NveCanvasTables.Canvas.generation, 1)
        }
        let blue = Rgba.pack(20, 60, 240)
        d.resources[19] = (
            NveDrawList.kind.value,
            nvePackU32Words([
                2,
                NveDrawListOpcode.clear.rawValue, Rgba.pack(0, 0, 0, 0),
                NveDrawListOpcode.fillRect.rawValue,
                Float(20).bitPattern, Float(20).bitPattern, Float(20).bitPattern, Float(20).bitPattern, blue,
            ])
        )

        let controller = try d.makeController(surfaceId: 51, components: NveStandardComponents.makeRegistry())
        controller.store.sync()
        let cg = try XCTUnwrap(nveRenderScene(controller.store, width: 80, height: 80))

        let clearedBg = nvePixelAt(cg, x: 15, y: 15)
        XCTAssertEqual(clearedBg.3, 255)
        XCTAssertGreaterThan(clearedBg.0, 200)
        XCTAssertGreaterThan(clearedBg.1, 180)
        XCTAssertLessThan(clearedBg.2, 50)
        let rectPx = nvePixelAt(cg, x: 40, y: 40)
        XCTAssertGreaterThan(rectPx.2, 200)
        XCTAssertLessThan(rectPx.0, 50)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 4, y: 4).1, 180)
    }

    @MainActor
    func testStandardComponentsEndToEndSvgAndCanvasRenderingAndPostInitRegistration() throws {
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 100, height: 50))
        let canvasNode = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 50, height: 50))
        let svgNode = d.addNode(parent: root, rect: CGRect(x: 50, y: 0, width: 50, height: 50))
        d.setChildren(root, [canvasNode, svgNode])
        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, root) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(0, 0, 0))
        }
        d.edit(NveCanvasTables.Canvas.key, words: NveCanvasTables.Canvas.words, sparse: true, defaults: NveCanvasTables.Canvas.defaults, canvasNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveCanvasTables.Canvas.drawList, 7)
            NveSwiftUISceneDouble.put(&$0, NveCanvasTables.Canvas.generation, 1)
        }
        d.edit(NveSvgTables.Svg.key, words: NveSvgTables.Svg.words, sparse: true, defaults: NveSvgTables.Svg.defaults, svgNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveSvgTables.Svg.picture, 8)
            NveSwiftUISceneDouble.put(&$0, NveSvgTables.Svg.tint, Rgba.pack(220, 40, 200))
        }
        d.resources[7] = (
            NveDrawList.kind.value,
            nvePackU32Words([
                1, NveDrawListOpcode.fillRect.rawValue,
                Float(0).bitPattern, Float(0).bitPattern, Float(50).bitPattern, Float(50).bitPattern,
                Rgba.pack(230, 30, 30),
            ])
        )
        let svgBody: [UInt32] = [
            Float(0).bitPattern, Float(0).bitPattern, Float(24).bitPattern, Float(24).bitPattern,
            NveSvgPictureOpcode.moveTo.rawValue, Float(0).bitPattern, Float(0).bitPattern,
            NveSvgPictureOpcode.lineTo.rawValue, Float(24).bitPattern, Float(0).bitPattern,
            NveSvgPictureOpcode.lineTo.rawValue, Float(24).bitPattern, Float(24).bitPattern,
            NveSvgPictureOpcode.lineTo.rawValue, Float(0).bitPattern, Float(24).bitPattern,
            NveSvgPictureOpcode.close.rawValue,
            NveSvgPictureOpcode.paintPath.rawValue,
            NveSvgPictureRenderer.paintFill | NveSvgPictureRenderer.paintFillCurrentColor,
            Rgba.pack(0, 0, 0), 0, Float(0).bitPattern,
        ]
        var hasher = Xxh64Hasher(seed: 0)
        for w in svgBody { hasher.update(u32: w) }
        let digest = hasher.digest()
        d.resources[8] = (NveSvgPicture.kind.value, nvePackU32Words([6, UInt32(truncatingIfNeeded: digest), UInt32(truncatingIfNeeded: digest >> 32)] + svgBody))

        let controller = try d.makeController(surfaceId: 52)
        controller.store.sync()
        XCTAssertEqual(controller.store.componentRevision, 0)

        let before = try XCTUnwrap(nveRenderScene(controller.store, width: 100, height: 50))
        XCTAssertLessThan(nvePixelAt(before, x: 25, y: 25).0, 10)
        XCTAssertLessThan(nvePixelAt(before, x: 75, y: 25).0, 10)

        controller.registerStandardComponents()
        XCTAssertGreaterThan(controller.store.componentRevision, 0)

        let after = try XCTUnwrap(nveRenderScene(controller.store, width: 100, height: 50))
        XCTAssertGreaterThan(nvePixelAt(after, x: 25, y: 25).0, 200)
        let svgPx = nvePixelAt(after, x: 75, y: 25)
        XCTAssertGreaterThan(svgPx.0, 180)
        XCTAssertGreaterThan(svgPx.2, 160)
    }

    @MainActor
    func testStandardComponentsRendersAllEightVisualComponentsEndToEnd() throws {
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 480, height: 60))
        let canvasNode = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 60, height: 60))
        let svgNode = d.addNode(parent: root, rect: CGRect(x: 60, y: 0, width: 60, height: 60))
        let toggleNode = d.addNode(parent: root, rect: CGRect(x: 120, y: 14, width: 60, height: 32))
        let gaugeNode = d.addNode(parent: root, rect: CGRect(x: 180, y: 24, width: 60, height: 12))
        let progressNode = d.addNode(parent: root, rect: CGRect(x: 240, y: 24, width: 60, height: 12))
        let dateNode = d.addNode(parent: root, rect: CGRect(x: 300, y: 10, width: 60, height: 40))
        let chartNode = d.addNode(parent: root, rect: CGRect(x: 360, y: 0, width: 60, height: 60))
        let imageNode = d.addNode(parent: root, rect: CGRect(x: 420, y: 0, width: 60, height: 60))
        d.setChildren(root, [canvasNode, svgNode, toggleNode, gaugeNode, progressNode, dateNode, chartNode, imageNode])

        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, root) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(0, 0, 0))
        }
        d.edit(NveCanvasTables.Canvas.key, words: NveCanvasTables.Canvas.words, sparse: true, defaults: NveCanvasTables.Canvas.defaults, canvasNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveCanvasTables.Canvas.drawList, 21)
            NveSwiftUISceneDouble.put(&$0, NveCanvasTables.Canvas.generation, 1)
        }
        d.resources[21] = (NveDrawList.kind.value, nvePackU32Words([
            1, NveDrawListOpcode.fillRect.rawValue,
            Float(0).bitPattern, Float(0).bitPattern, Float(60).bitPattern, Float(60).bitPattern,
            Rgba.pack(240, 20, 20),
        ]))
        d.edit(NveSvgTables.Svg.key, words: NveSvgTables.Svg.words, sparse: true, defaults: NveSvgTables.Svg.defaults, svgNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveSvgTables.Svg.picture, 22)
            NveSwiftUISceneDouble.put(&$0, NveSvgTables.Svg.tint, Rgba.pack(20, 230, 40))
        }
        let svgBody: [UInt32] = [
            Float(0).bitPattern, Float(0).bitPattern, Float(10).bitPattern, Float(10).bitPattern,
            NveSvgPictureOpcode.moveTo.rawValue, Float(0).bitPattern, Float(0).bitPattern,
            NveSvgPictureOpcode.lineTo.rawValue, Float(10).bitPattern, Float(0).bitPattern,
            NveSvgPictureOpcode.lineTo.rawValue, Float(10).bitPattern, Float(10).bitPattern,
            NveSvgPictureOpcode.lineTo.rawValue, Float(0).bitPattern, Float(10).bitPattern,
            NveSvgPictureOpcode.close.rawValue,
            NveSvgPictureOpcode.paintPath.rawValue,
            NveSvgPictureRenderer.paintFill | NveSvgPictureRenderer.paintFillCurrentColor,
            Rgba.pack(0, 0, 0), 0, Float(0).bitPattern,
        ]
        var svgH = Xxh64Hasher(seed: 0); for w in svgBody { svgH.update(u32: w) }; let svgD = svgH.digest()
        d.resources[22] = (NveSvgPicture.kind.value, nvePackU32Words([6, UInt32(truncatingIfNeeded: svgD), UInt32(truncatingIfNeeded: svgD >> 32)] + svgBody))

        d.edit(NveToggleTables.Toggle.key, words: NveToggleTables.Toggle.words, sparse: true, defaults: NveToggleTables.Toggle.defaults, toggleNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveToggleTables.Toggle.checked, 1)
            NveSwiftUISceneDouble.put(&$0, NveToggleTables.Toggle.tint, Rgba.pack(30, 120, 245))
        }
        d.edit(NveGaugeTables.Gauge.key, words: NveGaugeTables.Gauge.words, sparse: true, defaults: NveGaugeTables.Gauge.defaults, gaugeNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.value, Float(0.8).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.min, Float(0).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.max, Float(1).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.style, NveGaugeTables.Values.GaugeStyle.linear.rawValue)
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.tint, Rgba.pack(240, 180, 20))
        }
        d.edit(NveProgressTables.Progress.key, words: NveProgressTables.Progress.words, sparse: true, defaults: NveProgressTables.Progress.defaults, progressNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.value, Float(0.75).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.total, Float(1).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveProgressTables.Progress.tint, Rgba.pack(20, 220, 220))
        }
        d.edit(NveTables.Typography.key, words: NveTables.Typography.words, sparse: true, defaults: NveTables.Typography.defaults, dateNode) {
            $0[0] |= NveTables.Typography.color.explicitMask | NveTables.Typography.fontSize.explicitMask
            NveSwiftUISceneDouble.put(&$0, NveTables.Typography.color, Rgba.pack(245, 245, 245))
            NveSwiftUISceneDouble.put(&$0, NveTables.Typography.fontSize, Float(16).bitPattern)
        }
        let fb = d.intern("12:34")
        d.edit(NveDateTextTables.DateText.key, words: NveDateTextTables.DateText.words, sparse: true, defaults: NveDateTextTables.DateText.defaults, dateNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveDateTextTables.DateText.mode, NveDateTextTables.Values.DateTextMode.timer.rawValue)
            NveSwiftUISceneDouble.putStr(&$0, NveDateTextTables.DateText.fallback, fb)
        }
        let chartBody: [UInt32] = [
            UInt32(NveChartKind.heatmap.rawValue), 0, 0, 0, 0, Float(0).bitPattern, Float(1).bitPattern,
            NveChartSpecOpcode.heatmapCell.rawValue, 0, 0, Float(1).bitPattern, 2, 0, 0,
        ]
        var chH = Xxh64Hasher(seed: 0); chH.update(nvePackU32Words(chartBody)); let chD = chH.digest()
        d.resources[23] = (NveChartsTables.Chart.specResourceKind.value, nvePackU32Words([1, UInt32(truncatingIfNeeded: chD), UInt32(truncatingIfNeeded: chD >> 32)] + chartBody))
        d.edit(NveChartsTables.Chart.key, words: NveChartsTables.Chart.words, sparse: true, defaults: NveChartsTables.Chart.defaults, chartNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveChartsTables.Chart.spec, 23)
        }
        let magentaUri = "data:image/rgba;width=2;height=2;base64,\(Data([220, 20, 210, 255, 220, 20, 210, 255, 220, 20, 210, 255, 220, 20, 210, 255]).base64EncodedString())"
        d.resources[24] = (NveImageSource.kind.value, NveImageSource.url(magentaUri).encode())
        d.edit(NveImageTables.Image.key, words: NveImageTables.Image.words, sparse: true, defaults: NveImageTables.Image.defaults, imageNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.src, 24)
            NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.fit, NveMediaFit.NveImageFit.fill.rawValue)
        }

        let controller = try d.makeController(surfaceId: 53, components: NveStandardComponents.makeRegistry())
        controller.store.sync()
        let cg = try XCTUnwrap(nveRenderScene(controller.store, width: 480, height: 60))

        XCTAssertGreaterThan(nvePixelAt(cg, x: 30, y: 30).0, 200)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 90, y: 30).1, 200)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 136, y: 30).2, 180)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 195, y: 30).0, 180)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 195, y: 30).1, 140)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 260, y: 30).1, 180)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 260, y: 30).2, 180)
        let whiteGlyphs = nveCountPixels(cg, in: CGRect(x: 300, y: 10, width: 60, height: 40)) { r, g, b, _ in
            r > 120 && g > 120 && b > 120
        }
        XCTAssertGreaterThan(whiteGlyphs, 15)
        let chPx = nvePixelAt(cg, x: 390, y: 30)
        XCTAssertGreaterThan(chPx.0, 150)
        XCTAssertGreaterThan(chPx.1, 110)
        let imgPx = nvePixelAt(cg, x: 450, y: 30)
        XCTAssertGreaterThan(imgPx.0, 180)
        XCTAssertLessThan(imgPx.1, 60)
        XCTAssertGreaterThan(imgPx.2, 170)
    }
}
