import CNvAbi
import CoreGraphics
import Foundation
import NativeViewCanvasApple
import NativeViewCanvasSwiftUI
import NativeViewChartsApple
import NativeViewChartsSwiftUI
import NativeViewDateTextApple
import NativeViewDateTextSwiftUI
import NativeViewGaugeApple
import NativeViewGaugeSwiftUI
import NativeViewHost
import NativeViewImageApple
import NativeViewImageSwiftUI
import NativeViewMediaFit
import NativeViewProgressApple
import NativeViewProgressSwiftUI
import NativeViewStandardSwift
import NativeViewSvgApple
import NativeViewSvgSwiftUI
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import NativeViewTextInputApple
import NativeViewTextInputSwiftUI
import NativeViewToggleApple
import NativeViewToggleSwiftUI
import SwiftUI
import XCTest

final class NvStandardComponentsTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    func testStandardComponentsRegistersAllNineComponents() {
        let registry = NvStandardComponents.makeRegistry()
        XCTAssertEqual(registry.paintCount, 8)
        XCTAssertEqual(registry.overlayCount, 1)
        XCTAssertEqual(registry.count, 9)
        NvStandardComponents.register(on: registry)
        XCTAssertEqual(registry.paintCount, 8)
        XCTAssertEqual(registry.overlayCount, 1)
        XCTAssertEqual(registry.count, 9)
    }

    @MainActor
    func testStandardComponentsMountsAndPaintsTextInputEndToEnd() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 60))
        let input = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 200, height: 40))
        d.setChildren(root, [input])
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(255, 255, 255))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, input) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(255, 255, 255))
        }
        let val = d.intern("HELLO")
        let ph = d.intern("Email")
        d.edit(
            NvTextInputTables.TextInput.key, words: NvTextInputTables.TextInput.words,
            sparse: true, defaults: NvTextInputTables.TextInput.defaults, input, primary: true
        ) {
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.value, val)
            NvSwiftUISceneDouble.putStr(&$0, NvTextInputTables.TextInput.placeholder, ph)
            NvSwiftUISceneDouble.put(&$0, NvTextInputTables.TextInput.inputKind, NativeViewTextInputApple.NvInputKind.email.rawValue)
        }
        let controller = try d.makeController(surfaceId: 54, components: NvStandardComponents.makeRegistry())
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

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 220, height: 60))
        let darkGlyphs = nvCountPixels(cg, in: CGRect(x: 12, y: 12, width: 196, height: 36)) { r, g, b, _ in
            r < 150 && g < 150 && b < 150
        }
        XCTAssertGreaterThan(darkGlyphs, 20, "standard-swift text-input passive fallback renders text")
    }

    @MainActor
    func testSceneRendererCanvasTransparentClearPreservesVisualBackgroundAndParentScene() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 80, height: 80))
        let canvasNode = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 60, height: 60))
        d.setChildren(root, [canvasNode])
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(20, 200, 40))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, canvasNode) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(240, 220, 20))
        }
        d.edit(NvCanvasTables.Canvas.key, words: NvCanvasTables.Canvas.words, sparse: true, defaults: NvCanvasTables.Canvas.defaults, canvasNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvCanvasTables.Canvas.drawList, 19)
            NvSwiftUISceneDouble.put(&$0, NvCanvasTables.Canvas.generation, 1)
        }
        let blue = Rgba.pack(20, 60, 240)
        d.resources[19] = (
            NvDrawList.kind.value,
            nvPackU32Words([
                2,
                NvDrawListOpcode.clear.rawValue, Rgba.pack(0, 0, 0, 0),
                NvDrawListOpcode.fillRect.rawValue,
                Float(20).bitPattern, Float(20).bitPattern, Float(20).bitPattern, Float(20).bitPattern, blue,
            ])
        )

        let controller = try d.makeController(surfaceId: 51, components: NvStandardComponents.makeRegistry())
        controller.store.sync()
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 80, height: 80))

        let clearedBg = nvPixelAt(cg, x: 15, y: 15)
        XCTAssertEqual(clearedBg.3, 255)
        XCTAssertGreaterThan(clearedBg.0, 200)
        XCTAssertGreaterThan(clearedBg.1, 180)
        XCTAssertLessThan(clearedBg.2, 50)
        let rectPx = nvPixelAt(cg, x: 40, y: 40)
        XCTAssertGreaterThan(rectPx.2, 200)
        XCTAssertLessThan(rectPx.0, 50)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 4, y: 4).1, 180)
    }

    @MainActor
    func testStandardComponentsEndToEndSvgAndCanvasRenderingAndPostInitRegistration() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 100, height: 50))
        let canvasNode = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 50, height: 50))
        let svgNode = d.addNode(parent: root, rect: CGRect(x: 50, y: 0, width: 50, height: 50))
        d.setChildren(root, [canvasNode, svgNode])
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(0, 0, 0))
        }
        d.edit(NvCanvasTables.Canvas.key, words: NvCanvasTables.Canvas.words, sparse: true, defaults: NvCanvasTables.Canvas.defaults, canvasNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvCanvasTables.Canvas.drawList, 7)
            NvSwiftUISceneDouble.put(&$0, NvCanvasTables.Canvas.generation, 1)
        }
        d.edit(NvSvgTables.Svg.key, words: NvSvgTables.Svg.words, sparse: true, defaults: NvSvgTables.Svg.defaults, svgNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSvgTables.Svg.picture, 8)
            NvSwiftUISceneDouble.put(&$0, NvSvgTables.Svg.tint, Rgba.pack(220, 40, 200))
        }
        d.resources[7] = (
            NvDrawList.kind.value,
            nvPackU32Words([
                1, NvDrawListOpcode.fillRect.rawValue,
                Float(0).bitPattern, Float(0).bitPattern, Float(50).bitPattern, Float(50).bitPattern,
                Rgba.pack(230, 30, 30),
            ])
        )
        let svgBody: [UInt32] = [
            Float(0).bitPattern, Float(0).bitPattern, Float(24).bitPattern, Float(24).bitPattern,
            NvSvgPictureOpcode.moveTo.rawValue, Float(0).bitPattern, Float(0).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(24).bitPattern, Float(0).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(24).bitPattern, Float(24).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(0).bitPattern, Float(24).bitPattern,
            NvSvgPictureOpcode.close.rawValue,
            NvSvgPictureOpcode.paintPath.rawValue,
            NvSvgPictureRenderer.paintFill | NvSvgPictureRenderer.paintFillCurrentColor,
            Rgba.pack(0, 0, 0), 0, Float(0).bitPattern,
        ]
        var hasher = Xxh64Hasher(seed: 0)
        for w in svgBody { hasher.update(u32: w) }
        let digest = hasher.digest()
        d.resources[8] = (NvSvgPicture.kind.value, nvPackU32Words([6, UInt32(truncatingIfNeeded: digest), UInt32(truncatingIfNeeded: digest >> 32)] + svgBody))

        let controller = try d.makeController(surfaceId: 52)
        controller.store.sync()
        XCTAssertEqual(controller.store.componentRevision, 0)

        let before = try XCTUnwrap(nvRenderScene(controller.store, width: 100, height: 50))
        XCTAssertLessThan(nvPixelAt(before, x: 25, y: 25).0, 10)
        XCTAssertLessThan(nvPixelAt(before, x: 75, y: 25).0, 10)

        controller.registerStandardComponents()
        XCTAssertGreaterThan(controller.store.componentRevision, 0)

        let after = try XCTUnwrap(nvRenderScene(controller.store, width: 100, height: 50))
        XCTAssertGreaterThan(nvPixelAt(after, x: 25, y: 25).0, 200)
        let svgPx = nvPixelAt(after, x: 75, y: 25)
        XCTAssertGreaterThan(svgPx.0, 180)
        XCTAssertGreaterThan(svgPx.2, 160)
    }

    @MainActor
    func testStandardComponentsRendersAllEightVisualComponentsEndToEnd() throws {
        let d = NvSwiftUISceneDouble.shared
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

        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(0, 0, 0))
        }
        d.edit(NvCanvasTables.Canvas.key, words: NvCanvasTables.Canvas.words, sparse: true, defaults: NvCanvasTables.Canvas.defaults, canvasNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvCanvasTables.Canvas.drawList, 21)
            NvSwiftUISceneDouble.put(&$0, NvCanvasTables.Canvas.generation, 1)
        }
        d.resources[21] = (NvDrawList.kind.value, nvPackU32Words([
            1, NvDrawListOpcode.fillRect.rawValue,
            Float(0).bitPattern, Float(0).bitPattern, Float(60).bitPattern, Float(60).bitPattern,
            Rgba.pack(240, 20, 20),
        ]))
        d.edit(NvSvgTables.Svg.key, words: NvSvgTables.Svg.words, sparse: true, defaults: NvSvgTables.Svg.defaults, svgNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSvgTables.Svg.picture, 22)
            NvSwiftUISceneDouble.put(&$0, NvSvgTables.Svg.tint, Rgba.pack(20, 230, 40))
        }
        let svgBody: [UInt32] = [
            Float(0).bitPattern, Float(0).bitPattern, Float(10).bitPattern, Float(10).bitPattern,
            NvSvgPictureOpcode.moveTo.rawValue, Float(0).bitPattern, Float(0).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(10).bitPattern, Float(0).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(10).bitPattern, Float(10).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(0).bitPattern, Float(10).bitPattern,
            NvSvgPictureOpcode.close.rawValue,
            NvSvgPictureOpcode.paintPath.rawValue,
            NvSvgPictureRenderer.paintFill | NvSvgPictureRenderer.paintFillCurrentColor,
            Rgba.pack(0, 0, 0), 0, Float(0).bitPattern,
        ]
        var svgH = Xxh64Hasher(seed: 0); for w in svgBody { svgH.update(u32: w) }; let svgD = svgH.digest()
        d.resources[22] = (NvSvgPicture.kind.value, nvPackU32Words([6, UInt32(truncatingIfNeeded: svgD), UInt32(truncatingIfNeeded: svgD >> 32)] + svgBody))

        d.edit(NvToggleTables.Toggle.key, words: NvToggleTables.Toggle.words, sparse: true, defaults: NvToggleTables.Toggle.defaults, toggleNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.checked, 1)
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.tint, Rgba.pack(30, 120, 245))
        }
        d.edit(NvGaugeTables.Gauge.key, words: NvGaugeTables.Gauge.words, sparse: true, defaults: NvGaugeTables.Gauge.defaults, gaugeNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.value, Float(0.8).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.min, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.max, Float(1).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.style, NvGaugeTables.Values.GaugeStyle.linear.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.tint, Rgba.pack(240, 180, 20))
        }
        d.edit(NvProgressTables.Progress.key, words: NvProgressTables.Progress.words, sparse: true, defaults: NvProgressTables.Progress.defaults, progressNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.value, Float(0.75).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.total, Float(1).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvProgressTables.Progress.tint, Rgba.pack(20, 220, 220))
        }
        d.edit(NvTables.Typography.key, words: NvTables.Typography.words, sparse: true, defaults: NvTables.Typography.defaults, dateNode) {
            $0[0] |= NvTables.Typography.color.explicitMask | NvTables.Typography.fontSize.explicitMask
            NvSwiftUISceneDouble.put(&$0, NvTables.Typography.color, Rgba.pack(245, 245, 245))
            NvSwiftUISceneDouble.put(&$0, NvTables.Typography.fontSize, Float(16).bitPattern)
        }
        let fb = d.intern("12:34")
        d.edit(NvDateTextTables.DateText.key, words: NvDateTextTables.DateText.words, sparse: true, defaults: NvDateTextTables.DateText.defaults, dateNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvDateTextTables.DateText.mode, NvDateTextTables.Values.DateTextMode.timer.rawValue)
            NvSwiftUISceneDouble.putStr(&$0, NvDateTextTables.DateText.fallback, fb)
        }
        let chartBody: [UInt32] = [
            UInt32(NvChartKind.heatmap.rawValue), 0, 0, 0, 0, Float(0).bitPattern, Float(1).bitPattern,
            NvChartSpecOpcode.heatmapCell.rawValue, 0, 0, Float(1).bitPattern, 2, 0, 0,
        ]
        var chH = Xxh64Hasher(seed: 0); chH.update(nvPackU32Words(chartBody)); let chD = chH.digest()
        d.resources[23] = (NvChartsTables.Chart.specResourceKind.value, nvPackU32Words([1, UInt32(truncatingIfNeeded: chD), UInt32(truncatingIfNeeded: chD >> 32)] + chartBody))
        d.edit(NvChartsTables.Chart.key, words: NvChartsTables.Chart.words, sparse: true, defaults: NvChartsTables.Chart.defaults, chartNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvChartsTables.Chart.spec, 23)
        }
        let magentaUri = "data:image/rgba;width=2;height=2;base64,\(Data([220, 20, 210, 255, 220, 20, 210, 255, 220, 20, 210, 255, 220, 20, 210, 255]).base64EncodedString())"
        d.resources[24] = (NvImageSource.kind.value, NvImageSource.url(magentaUri).encode())
        d.edit(NvImageTables.Image.key, words: NvImageTables.Image.words, sparse: true, defaults: NvImageTables.Image.defaults, imageNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvImageTables.Image.src, 24)
            NvSwiftUISceneDouble.put(&$0, NvImageTables.Image.fit, NativeViewMediaFit.NvImageFit.fill.rawValue)
        }

        let controller = try d.makeController(surfaceId: 53, components: NvStandardComponents.makeRegistry())
        controller.store.sync()
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 480, height: 60))

        XCTAssertGreaterThan(nvPixelAt(cg, x: 30, y: 30).0, 200)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 90, y: 30).1, 200)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 136, y: 30).2, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 195, y: 30).0, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 195, y: 30).1, 140)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 260, y: 30).1, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 260, y: 30).2, 180)
        let whiteGlyphs = nvCountPixels(cg, in: CGRect(x: 300, y: 10, width: 60, height: 40)) { r, g, b, _ in
            r > 120 && g > 120 && b > 120
        }
        XCTAssertGreaterThan(whiteGlyphs, 15)
        let chPx = nvPixelAt(cg, x: 390, y: 30)
        XCTAssertGreaterThan(chPx.0, 150)
        XCTAssertGreaterThan(chPx.1, 110)
        let imgPx = nvPixelAt(cg, x: 450, y: 30)
        XCTAssertGreaterThan(imgPx.0, 180)
        XCTAssertLessThan(imgPx.1, 60)
        XCTAssertGreaterThan(imgPx.2, 170)
    }
}
