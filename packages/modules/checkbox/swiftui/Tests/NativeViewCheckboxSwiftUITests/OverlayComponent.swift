import CNvAbi
import CoreGraphics
import Foundation
import NativeViewCheckboxApple
import NativeViewHost
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import SwiftUI
import XCTest
@testable import NativeViewCheckboxSwiftUI

final class NvCheckboxOverlayComponentTests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testCheckboxOverlayDescriptorTriStateFallbackChromeSkipAndA11y() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 160, height: 60))
        let checked = d.addNode(parent: root, rect: CGRect(x: 8, y: 16, width: 24, height: 24))
        let mixed = d.addNode(parent: root, rect: CGRect(x: 48, y: 16, width: 24, height: 24))
        let unchecked = d.addNode(parent: root, rect: CGRect(x: 88, y: 16, width: 24, height: 24))
        d.setChildren(root, [checked, mixed, unchecked])

        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, checked) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.opacity, Float(0.8).bitPattern)
        }
        let lblChecked = d.intern("Accept terms")
        let lblMixed = d.intern("Select all")
        d.edit(NvCheckboxTables.Checkbox.key, words: NvCheckboxTables.Checkbox.words, sparse: true, defaults: NvCheckboxTables.Checkbox.defaults, checked, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvCheckboxTables.Checkbox.state, NvCheckboxState.checked.rawValue)
            NvSwiftUISceneDouble.putStr(&$0, NvCheckboxTables.Checkbox.label, lblChecked)
            NvSwiftUISceneDouble.put(&$0, NvCheckboxTables.Checkbox.tint, Rgba.pack(30, 190, 90))
        }
        d.edit(NvCheckboxTables.Checkbox.key, words: NvCheckboxTables.Checkbox.words, sparse: true, defaults: NvCheckboxTables.Checkbox.defaults, mixed, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvCheckboxTables.Checkbox.state, NvCheckboxState.indeterminate.rawValue)
            NvSwiftUISceneDouble.putStr(&$0, NvCheckboxTables.Checkbox.label, lblMixed)
            NvSwiftUISceneDouble.put(&$0, NvCheckboxTables.Checkbox.tint, Rgba.pack(30, 100, 240))
        }
        d.edit(NvCheckboxTables.Checkbox.key, words: NvCheckboxTables.Checkbox.words, sparse: true, defaults: NvCheckboxTables.Checkbox.defaults, unchecked, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvCheckboxTables.Checkbox.state, NvCheckboxState.unchecked.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvCheckboxTables.Checkbox.disabled, 1)
        }

        let comp = NvCheckboxOverlayComponent()
        XCTAssertTrue(comp.paintsOwnChrome)
        let controller = try d.makeController(surfaceId: 201, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        controller.store.sync()

        let boxes = controller.store.checkboxes()
        XCTAssertEqual(boxes.count, 3)
        XCTAssertEqual(boxes[0].model.state, .checked)
        XCTAssertEqual(boxes[0].model.label, "Accept terms")
        XCTAssertEqual(boxes[0].opacity, 0.8, accuracy: 1e-4)
        XCTAssertEqual(boxes[1].model.state, .indeterminate)
        XCTAssertEqual(boxes[2].model.state, .unchecked)
        XCTAssertTrue(boxes[2].isDisabled)

        let a11y = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11y[checked]?.label, "Accept terms")
        XCTAssertEqual(a11y[checked]?.value, "1")
        XCTAssertEqual(a11y[mixed]?.value, "mixed")
        XCTAssertEqual(a11y[unchecked]?.value, "0")

        // Passive fallback paints green fill on checked, blue fill + white dash on mixed, border on unchecked.
        let passive = try XCTUnwrap(nvRenderScene(controller.store, width: 160, height: 60))
        let greenPx = nvPixelAt(passive, x: 11, y: 19)
        XCTAssertGreaterThan(greenPx.1, 120)
        let dashCenter = nvPixelAt(passive, x: 60, y: 28)
        XCTAssertGreaterThan(dashCenter.0, 200)
        XCTAssertGreaterThan(dashCenter.1, 200)
        XCTAssertGreaterThan(dashCenter.2, 200)

        // Mounted overlay skips canvas fallback cleanly.
        let canvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: [checked])
        }.frame(width: 160, height: 60)
        let r = ImageRenderer(content: canvas)
        r.scale = 1
        let skipped = try XCTUnwrap(r.cgImage)
        XCTAssertEqual(nvCountPixels(skipped, in: CGRect(x: 8, y: 16, width: 24, height: 24)) { _, _, _, a in a > 0 }, 0)

        // Dispatch press through enabled checkbox; disabled checkbox is blocked.
        d.dispatchedBatches.removeAll()
        NvSwiftUICheckboxView(descriptor: boxes[0], controller: controller).activateIfEnabled()
        NvSwiftUICheckboxView(descriptor: boxes[2], controller: controller).activateIfEnabled()
        let presses = d.dispatchedBatches.flatMap { $0 }.filter { $0.kind == .press }
        XCTAssertEqual(presses.count, 1)
        XCTAssertEqual(presses[0].nodeId, checked.raw)

        // Render SwiftUI overlay views across all three states without crashing.
        for desc in boxes {
            let vr = ImageRenderer(content: NvSwiftUICheckboxView(descriptor: desc, controller: controller))
            vr.scale = 1
            let img = try XCTUnwrap(vr.cgImage)
            XCTAssertGreaterThan(img.width, 0)
            XCTAssertGreaterThan(img.height, 0)
        }
    }

    @MainActor
    func testCheckboxDefersToVisualChildButMountsWithDisplayNoneChild() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 100, height: 40))
        let deferBox = d.addNode(parent: root, rect: CGRect(x: 4, y: 8, width: 24, height: 24))
        let visChild = d.addNode(parent: deferBox, rect: CGRect(x: 4, y: 8, width: 24, height: 24))
        let noneBox = d.addNode(parent: root, rect: CGRect(x: 48, y: 8, width: 24, height: 24))
        let noneChild = d.addNode(parent: noneBox, rect: CGRect(x: 48, y: 8, width: 24, height: 24))
        d.setChildren(root, [deferBox, noneBox])
        d.setChildren(deferBox, [visChild])
        d.setChildren(noneBox, [noneChild])
        d.setDisplayNone(noneChild, true)

        for n in [deferBox, noneBox] {
            d.edit(NvCheckboxTables.Checkbox.key, words: NvCheckboxTables.Checkbox.words, sparse: true, defaults: NvCheckboxTables.Checkbox.defaults, n, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvCheckboxTables.Checkbox.state, NvCheckboxState.checked.rawValue)
            }
        }
        let controller = try d.makeController(surfaceId: 202, components: NvSwiftUIComponentRegistry(overlays: [NvCheckboxOverlayComponent()]))
        controller.store.sync()

        XCTAssertEqual(controller.store.checkboxes().map(\.id), [noneBox])
    }
}
