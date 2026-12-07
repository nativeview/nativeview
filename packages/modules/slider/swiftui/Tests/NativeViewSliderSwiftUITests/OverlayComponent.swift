import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSliderApple
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import SwiftUI
import XCTest
@testable import NativeViewSliderSwiftUI

final class NvSliderOverlayComponentTests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testSliderOverlayDescriptorEventsFallbackChromeSkipAndVertical() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 140))
        let horiz = d.addNode(parent: root, rect: CGRect(x: 10, y: 20, width: 160, height: 28))
        let vert = d.addNode(parent: root, rect: CGRect(x: 180, y: 10, width: 28, height: 120))
        d.setChildren(root, [horiz, vert])

        let lblVol = d.intern("Volume")
        let lblGain = d.intern("Gain")
        d.edit(NvSliderTables.Slider.key, words: NvSliderTables.Slider.words, sparse: true, defaults: NvSliderTables.Slider.defaults, horiz, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.value, Float(50).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.min, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.max, Float(100).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.step, Float(5).bitPattern)
            NvSwiftUISceneDouble.putStr(&$0, NvSliderTables.Slider.label, lblVol)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.tint, Rgba.pack(30, 200, 90))
        }
        d.edit(NvSliderTables.Slider.key, words: NvSliderTables.Slider.words, sparse: true, defaults: NvSliderTables.Slider.defaults, vert, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.value, Float(75).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.vertical, 1)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.disabled, 1)
            NvSwiftUISceneDouble.putStr(&$0, NvSliderTables.Slider.label, lblGain)
        }

        let comp = NvSliderOverlayComponent()
        XCTAssertTrue(comp.paintsOwnChrome)
        let controller = try d.makeController(surfaceId: 301, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        controller.store.sync()

        let sliders = controller.store.sliders()
        XCTAssertEqual(sliders.count, 2)
        XCTAssertEqual(sliders[0].id, horiz)
        XCTAssertEqual(sliders[0].model.value, 50)
        XCTAssertEqual(sliders[0].model.step, 5)
        XCTAssertFalse(sliders[0].isDisabled)
        XCTAssertEqual(sliders[1].id, vert)
        XCTAssertTrue(sliders[1].model.vertical)
        XCTAssertTrue(sliders[1].isDisabled)

        let a11y = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11y[horiz]?.label, "Volume")
        XCTAssertEqual(a11y[horiz]?.value, "50")

        // Passive fallback draws green active fill on left half and white thumb at midpoint.
        let passive = try XCTUnwrap(nvRenderScene(controller.store, width: 220, height: 140))
        let fillPx = nvPixelAt(passive, x: 40, y: 34)
        XCTAssertGreaterThan(fillPx.1, 140)
        let thumbPx = nvPixelAt(passive, x: 90, y: 34)
        XCTAssertGreaterThan(thumbPx.0, 200)
        XCTAssertGreaterThan(thumbPx.1, 200)
        XCTAssertGreaterThan(thumbPx.2, 200)

        // Dispatch Change + Commit on enabled slider; disabled slider is blocked.
        d.dispatchedBatches.removeAll()
        let hView = NvSwiftUISliderView(descriptor: sliders[0], controller: controller)
        let vView = NvSwiftUISliderView(descriptor: sliders[1], controller: controller)
        hView.dispatchSliderEvent(.change, rawValue: 63.1)
        hView.dispatchSliderEvent(.commit, rawValue: 63.1)
        vView.dispatchSliderEvent(.change, rawValue: 20.0)

        let emitted = d.dispatchedBatches.flatMap { $0 }.filter { $0.kind == .tableEvent }
        XCTAssertEqual(emitted.count, 2)
        if emitted.count == 2 {
            XCTAssertEqual(emitted[0].nodeId, horiz.raw)
            XCTAssertEqual(emitted[0].payload, .tableWords(
                table: NvSliderTables.Slider.key,
                event: NvSliderTables.Slider.Event.change.rawValue,
                p0: Float(65.0).bitPattern
            ))
            XCTAssertEqual(emitted[1].nodeId, horiz.raw)
            XCTAssertEqual(emitted[1].payload, .tableWords(
                table: NvSliderTables.Slider.key,
                event: NvSliderTables.Slider.Event.commit.rawValue,
                p0: Float(65.0).bitPattern
            ))
        }

        // Mounted overlay skips canvas fallback cleanly.
        let canvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: [horiz])
        }.frame(width: 220, height: 140)
        let r = ImageRenderer(content: canvas)
        r.scale = 1
        let skipped = try XCTUnwrap(r.cgImage)
        XCTAssertEqual(nvCountPixels(skipped, in: CGRect(x: 10, y: 20, width: 160, height: 28)) { _, _, _, a in a > 0 }, 0)

        // Render SwiftUI overlay views (both horizontal and vertical) cleanly.
        for desc in sliders {
            let vr = ImageRenderer(content: NvSwiftUISliderView(descriptor: desc, controller: controller))
            vr.scale = 1
            let img = try XCTUnwrap(vr.cgImage)
            XCTAssertGreaterThan(img.width, 0)
            XCTAssertGreaterThan(img.height, 0)
        }
    }

    @MainActor
    func testSliderDefersToVisualChildButMountsWithDisplayNoneChild() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 200, height: 80))
        let deferSlider = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 160, height: 28))
        let visChild = d.addNode(parent: deferSlider, rect: CGRect(x: 0, y: 0, width: 160, height: 28))
        let noneSlider = d.addNode(parent: root, rect: CGRect(x: 0, y: 40, width: 160, height: 28))
        let noneChild = d.addNode(parent: noneSlider, rect: CGRect(x: 0, y: 40, width: 160, height: 28))
        d.setChildren(root, [deferSlider, noneSlider])
        d.setChildren(deferSlider, [visChild])
        d.setChildren(noneSlider, [noneChild])
        d.setDisplayNone(noneChild, true)

        for n in [deferSlider, noneSlider] {
            d.edit(NvSliderTables.Slider.key, words: NvSliderTables.Slider.words, sparse: true, defaults: NvSliderTables.Slider.defaults, n, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.value, Float(50).bitPattern)
            }
        }
        let controller = try d.makeController(surfaceId: 302, components: NvSwiftUIComponentRegistry(overlays: [NvSliderOverlayComponent()]))
        controller.store.sync()

        XCTAssertEqual(controller.store.sliders().map(\.id), [noneSlider])
    }
}
