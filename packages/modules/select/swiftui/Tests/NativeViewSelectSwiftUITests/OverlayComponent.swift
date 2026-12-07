import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSelectApple
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import SwiftUI
import XCTest
@testable import NativeViewSelectSwiftUI

final class NvSelectOverlayComponentTests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testSelectOverlayDescriptorEventsSnapbackDisabledAndFallbackPaint() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 240, height: 180))
        let sel = d.addNode(parent: root, rect: CGRect(x: 10, y: 12, width: 180, height: 36))
        let unsel = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 180, height: 36))
        let disParent = d.addNode(parent: root, rect: CGRect(x: 10, y: 108, width: 180, height: 36))
        let disChild = d.addNode(parent: disParent, rect: CGRect(x: 10, y: 108, width: 180, height: 36))
        d.setChildren(root, [sel, unsel, disParent])
        d.setChildren(disParent, [disChild])

        let options = [
            NvSelectOption(value: "us", label: "United States"),
            NvSelectOption(value: "de", label: "Germany", disabled: true),
            NvSelectOption(value: "jp", label: "Japan"),
        ]
        let optBytes = try XCTUnwrap(NvSelectOptionsCodec.encode(options))
        d.resources[11] = (NvSelectOptionsCodec.resourceKind.value, optBytes)

        let ph = d.intern("Choose country")
        let lbl = d.intern("Country")
        d.edit(NvSelectTables.Select.key, words: NvSelectTables.Select.words, sparse: true, defaults: NvSelectTables.Select.defaults, sel, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.options, 11)
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.selectedIndex, UInt32(bitPattern: 0))
            NvSwiftUISceneDouble.putStr(&$0, NvSelectTables.Select.placeholder, ph)
            NvSwiftUISceneDouble.putStr(&$0, NvSelectTables.Select.label, lbl)
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.tint, Rgba.pack(30, 180, 90))
        }
        d.edit(NvSelectTables.Select.key, words: NvSelectTables.Select.words, sparse: true, defaults: NvSelectTables.Select.defaults, unsel, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.options, 11)
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.selectedIndex, UInt32(bitPattern: -1))
            NvSwiftUISceneDouble.putStr(&$0, NvSelectTables.Select.placeholder, ph)
        }
        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, disParent) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Interaction.disabled, 1)
        }
        d.edit(NvSelectTables.Select.key, words: NvSelectTables.Select.words, sparse: true, defaults: NvSelectTables.Select.defaults, disChild, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.options, 11)
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.selectedIndex, UInt32(bitPattern: -1))
            NvSwiftUISceneDouble.putStr(&$0, NvSelectTables.Select.placeholder, ph)
        }

        let comp = NvSelectOverlayComponent()
        XCTAssertTrue(comp.paintsOwnChrome)
        let controller = try d.makeController(surfaceId: 401, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        controller.store.sync()

        let selects = controller.store.selects()
        XCTAssertEqual(selects.count, 3)
        XCTAssertEqual(selects[0].id, sel)
        XCTAssertEqual(selects[0].model.options, options)
        XCTAssertEqual(selects[0].model.displayText, "United States")
        XCTAssertFalse(selects[0].isDisabled)
        XCTAssertEqual(selects[1].id, unsel)
        XCTAssertEqual(selects[1].model.displayText, "Choose country")
        XCTAssertEqual(selects[2].id, disChild)
        XCTAssertTrue(selects[2].isDisabled, "ancestor Interaction::disabled must propagate to child select")

        let a11y = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11y[sel]?.label, "Country")
        XCTAssertEqual(a11y[sel]?.value, "United States")
        XCTAssertEqual(a11y[unsel]?.value, "Choose country")

        // Binding setter dispatches valid index, blocks disabled option, blocks ancestor-disabled node, and snaps back.
        d.dispatchedBatches.removeAll()
        let view0 = NvSwiftUISelectView(descriptor: selects[0], controller: controller)
        let b0 = view0.makeSelectionBinding()
        XCTAssertEqual(b0.wrappedValue, 0)
        b0.wrappedValue = 1 // disabled option -> blocked
        b0.wrappedValue = 2 // valid option -> dispatched
        XCTAssertEqual(b0.wrappedValue, 0, "controlled binding getter snaps back to scene selectedIndex")
        NvSwiftUISelectView(descriptor: selects[2], controller: controller).makeSelectionBinding().wrappedValue = 2

        let emitted = d.dispatchedBatches.flatMap { $0 }.filter { $0.kind == .tableEvent }
        XCTAssertEqual(emitted.count, 1)
        if emitted.count == 1 {
            XCTAssertEqual(emitted[0].nodeId, sel.raw)
            XCTAssertEqual(emitted[0].payload, .tableWords(
                table: NvSelectTables.Select.key,
                event: NvSelectTables.Select.Event.change.rawValue,
                p0: 2
            ))
        }

        // Passive fallback draws white fill + green tinted border/chevron.
        let passive = try XCTUnwrap(nvRenderScene(controller.store, width: 240, height: 140))
        let greenBorder = nvCountPixels(passive, in: CGRect(x: 10, y: 12, width: 180, height: 36)) { r, g, b, _ in
            g > 130 && r < 100 && b < 130
        }
        XCTAssertGreaterThan(greenBorder, 40)

        // Mounted overlay skips canvas fallback cleanly.
        let canvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: [sel])
        }.frame(width: 240, height: 140)
        let r = ImageRenderer(content: canvas)
        r.scale = 1
        let skipped = try XCTUnwrap(r.cgImage)
        XCTAssertEqual(nvCountPixels(skipped, in: CGRect(x: 10, y: 12, width: 180, height: 36)) { _, _, _, a in a > 0 }, 0)

        // Render SwiftUI overlay views cleanly.
        for desc in selects {
            let vr = ImageRenderer(content: NvSwiftUISelectView(descriptor: desc, controller: controller))
            vr.scale = 1
            let img = try XCTUnwrap(vr.cgImage)
            XCTAssertGreaterThan(img.width, 0)
            XCTAssertGreaterThan(img.height, 0)
        }
    }

    @MainActor
    func testSelectDefersToVisualChildAndHonorsExplicitZeroRadiusAndRtlChevron() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 120))
        let deferSel = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 180, height: 36))
        let visChild = d.addNode(parent: deferSel, rect: CGRect(x: 10, y: 10, width: 180, height: 36))
        let rtlSel = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 180, height: 36))
        let noneChild = d.addNode(parent: rtlSel, rect: CGRect(x: 10, y: 60, width: 180, height: 36))
        d.setChildren(root, [deferSel, rtlSel])
        d.setChildren(deferSel, [visChild])
        d.setChildren(rtlSel, [noneChild])
        d.setDisplayNone(noneChild, true)
        d.setLayoutDirection(rtlSel, UInt8(nvLayoutDirRtl))

        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, rtlSel) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(0).bitPattern)
        }
        for n in [deferSel, rtlSel] {
            d.edit(NvSelectTables.Select.key, words: NvSelectTables.Select.words, sparse: true, defaults: NvSelectTables.Select.defaults, n, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.tint, Rgba.pack(220, 40, 40))
            }
        }
        let controller = try d.makeController(surfaceId: 402, components: NvSwiftUIComponentRegistry(overlays: [NvSelectOverlayComponent()]))
        controller.store.sync()

        let mounted = controller.store.selects()
        XCTAssertEqual(mounted.map(\.id), [rtlSel])
        XCTAssertTrue(mounted[0].isRtl)
        XCTAssertTrue(mounted[0].explicitZeroRadius)

        // RTL mirrors red chevron to the left side of the trigger box.
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 220, height: 120))
        let leftChevron = nvCountPixels(cg, in: CGRect(x: 14, y: 70, width: 24, height: 16)) { r, g, b, _ in r > 160 && g < 100 && b < 100 }
        let rightInterior = nvCountPixels(cg, in: CGRect(x: 160, y: 70, width: 24, height: 16)) { r, g, b, _ in r > 160 && g < 100 && b < 100 }
        XCTAssertGreaterThan(leftChevron, 4, "RTL select must paint chevron on the left")
        XCTAssertEqual(rightInterior, 0, "RTL select must not paint chevron on the right")
    }
}
