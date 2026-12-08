import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSegmentedControlApple
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import SwiftUI
import XCTest
@testable import NativeViewSegmentedControlSwiftUI

final class NvSegmentedControlOverlayComponentTests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testSegmentedOverlayDescriptorEventsSnapbackDisabledAndFallbackPaint() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 260, height: 180))
        let seg = d.addNode(parent: root, rect: CGRect(x: 10, y: 12, width: 220, height: 32))
        let unsel = d.addNode(parent: root, rect: CGRect(x: 10, y: 56, width: 220, height: 32))
        let disParent = d.addNode(parent: root, rect: CGRect(x: 10, y: 100, width: 220, height: 32))
        let disChild = d.addNode(parent: disParent, rect: CGRect(x: 10, y: 100, width: 220, height: 32))
        d.setChildren(root, [seg, unsel, disParent])
        d.setChildren(disParent, [disChild])

        let options = [
            NvSegmentOption(value: "day", label: "Day"),
            NvSegmentOption(value: "week", label: "Week", disabled: true),
            NvSegmentOption(value: "month", label: "Month"),
        ]
        let optBytes = try XCTUnwrap(NvSegmentedOptionsCodec.encode(options))
        d.resources[15] = (NvSegmentedOptionsCodec.resourceKind.value, optBytes)

        let lbl = d.intern("Range")
        d.edit(NvSegmentedControlTables.SegmentedControl.key, words: NvSegmentedControlTables.SegmentedControl.words, sparse: true, defaults: NvSegmentedControlTables.SegmentedControl.defaults, seg, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.options, 15)
            NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.selectedIndex, UInt32(bitPattern: 0))
            NvSwiftUISceneDouble.putStr(&$0, NvSegmentedControlTables.SegmentedControl.label, lbl)
            NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.tint, Rgba.pack(30, 180, 90))
        }
        d.edit(NvSegmentedControlTables.SegmentedControl.key, words: NvSegmentedControlTables.SegmentedControl.words, sparse: true, defaults: NvSegmentedControlTables.SegmentedControl.defaults, unsel, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.options, 15)
            NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.selectedIndex, UInt32(bitPattern: -1))
        }
        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, disParent) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Interaction.disabled, 1)
        }
        d.edit(NvSegmentedControlTables.SegmentedControl.key, words: NvSegmentedControlTables.SegmentedControl.words, sparse: true, defaults: NvSegmentedControlTables.SegmentedControl.defaults, disChild, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.options, 15)
            NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.selectedIndex, UInt32(bitPattern: 0))
        }

        let comp = NvSegmentedControlOverlayComponent()
        XCTAssertTrue(comp.paintsOwnChrome)
        let controller = try d.makeController(surfaceId: 601, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        controller.store.sync()

        let controls = controller.store.segmentedControls()
        XCTAssertEqual(controls.count, 3)
        XCTAssertEqual(controls[0].id, seg)
        XCTAssertEqual(controls[0].model.options, options)
        XCTAssertEqual(controls[0].model.displayText, "Day")
        XCTAssertFalse(controls[0].isDisabled)
        XCTAssertEqual(controls[1].id, unsel)
        XCTAssertNil(controls[1].model.validSelectedIndex)
        XCTAssertEqual(controls[2].id, disChild)
        XCTAssertTrue(controls[2].isDisabled, "ancestor Interaction::disabled must propagate to child segmented control")

        let a11y = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11y[seg]?.label, "Range")
        XCTAssertEqual(a11y[seg]?.value, "Day")

        // Dispatch selects valid index, blocks already-selected, disabled segment, and ancestor-disabled node.
        d.dispatchedBatches.removeAll()
        let view0 = NvSwiftUISegmentedControlView(descriptor: controls[0], controller: controller)
        view0.dispatchSelection(0) // already-selected -> suppressed
        view0.dispatchSelection(1) // disabled segment -> blocked
        view0.dispatchSelection(2) // valid segment -> dispatched
        NvSwiftUISegmentedControlView(descriptor: controls[2], controller: controller).dispatchSelection(2)

        let emitted = d.dispatchedBatches.flatMap { $0 }.filter { $0.kind == .tableEvent }
        XCTAssertEqual(emitted.count, 1)
        if emitted.count == 1 {
            XCTAssertEqual(emitted[0].nodeId, seg.raw)
            XCTAssertEqual(emitted[0].payload, .tableWords(
                table: NvSegmentedControlTables.SegmentedControl.key,
                event: NvSegmentedControlTables.SegmentedControl.Event.change.rawValue,
                p0: 2
            ))
        }

        // In-place `nv.res.segmented_options` mutation updates descriptor cleanly.
        let updated = [
            NvSegmentOption(value: "list", label: "List"),
            NvSegmentOption(value: "grid", label: "Grid"),
        ]
        d.resources[15] = (NvSegmentedOptionsCodec.resourceKind.value, try XCTUnwrap(NvSegmentedOptionsCodec.encode(updated)))
        d.dirtyResources = [15]
        d.frameId += 1
        controller.store.sync()
        XCTAssertEqual(controller.store.segmentedControls()[0].model.options, updated)
        XCTAssertEqual(controller.store.segmentedControls()[0].model.displayText, "List")
        d.dirtyResources = []

        // Passive fallback draws green active pill on segment 0.
        let passive = try XCTUnwrap(nvRenderScene(controller.store, width: 260, height: 150))
        let greenPill = nvCountPixels(passive, in: CGRect(x: 12, y: 14, width: 100, height: 28)) { r, g, b, _ in
            g > 130 && r < 100 && b < 130
        }
        XCTAssertGreaterThan(greenPill, 200)

        // Mounted overlay skips canvas fallback cleanly.
        let canvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: [seg])
        }.frame(width: 260, height: 150)
        let r = ImageRenderer(content: canvas)
        r.scale = 1
        let skipped = try XCTUnwrap(r.cgImage)
        XCTAssertEqual(nvCountPixels(skipped, in: CGRect(x: 10, y: 12, width: 220, height: 32)) { _, _, _, a in a > 0 }, 0)

        // Render SwiftUI overlay views cleanly.
        for desc in controls {
            let vr = ImageRenderer(content: NvSwiftUISegmentedControlView(descriptor: desc, controller: controller))
            vr.scale = 1
            let img = try XCTUnwrap(vr.cgImage)
            XCTAssertGreaterThan(img.width, 0)
            XCTAssertGreaterThan(img.height, 0)
        }
    }

    @MainActor
    func testSegmentedDefersToVisualChildAndMirrorsRtlPill() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 240, height: 120))
        let deferSeg = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 200, height: 32))
        let visChild = d.addNode(parent: deferSeg, rect: CGRect(x: 10, y: 10, width: 200, height: 32))
        let rtlSeg = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 200, height: 32))
        let noneChild = d.addNode(parent: rtlSeg, rect: CGRect(x: 10, y: 60, width: 200, height: 32))
        d.setChildren(root, [deferSeg, rtlSeg])
        d.setChildren(deferSeg, [visChild])
        d.setChildren(rtlSeg, [noneChild])
        d.setDisplayNone(noneChild, true)
        d.setLayoutDirection(rtlSeg, UInt8(nvLayoutDirRtl))

        let optBytes = try XCTUnwrap(NvSegmentedOptionsCodec.encode([
            NvSegmentOption(value: "first", label: "First"),
            NvSegmentOption(value: "second", label: "Second"),
        ]))
        d.resources[16] = (NvSegmentedOptionsCodec.resourceKind.value, optBytes)

        for n in [deferSeg, rtlSeg] {
            d.edit(NvSegmentedControlTables.SegmentedControl.key, words: NvSegmentedControlTables.SegmentedControl.words, sparse: true, defaults: NvSegmentedControlTables.SegmentedControl.defaults, n, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.options, 16)
                NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.selectedIndex, UInt32(bitPattern: 0))
                NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.tint, Rgba.pack(220, 40, 40))
            }
        }
        let controller = try d.makeController(surfaceId: 602, components: NvSwiftUIComponentRegistry(overlays: [NvSegmentedControlOverlayComponent()]))
        controller.store.sync()

        let mounted = controller.store.segmentedControls()
        XCTAssertEqual(mounted.map(\.id), [rtlSeg])
        XCTAssertTrue(mounted[0].isRtl)

        // In RTL, logical index 0 paints on the RIGHT half of the segmented control.
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 240, height: 120))
        let rightRed = nvCountPixels(cg, in: CGRect(x: 120, y: 64, width: 80, height: 24)) { r, g, b, _ in r > 170 && g < 100 && b < 100 }
        let leftRed = nvCountPixels(cg, in: CGRect(x: 16, y: 64, width: 80, height: 24)) { r, g, b, _ in r > 170 && g < 100 && b < 100 }
        XCTAssertGreaterThan(rightRed, 200, "RTL index 0 pill must paint on the right")
        XCTAssertEqual(leftRed, 0, "RTL index 0 pill must not paint on the left")

        // Dark-mode canvas fallback paints dark track color rather than light track.
        let darkCanvas = Canvas { ctx, _ in
            NvSegmentedControlOverlayComponent.draw(
                NvSegmentedControlModel(
                    options: [NvSegmentOption(value: "a", label: "A"), NvSegmentOption(value: "b", label: "B")],
                    selectedIndex: -1
                ),
                in: CGRect(x: 0, y: 0, width: 160, height: 32),
                isDark: true,
                into: &ctx
            )
        }.frame(width: 160, height: 32)
        let darkR = ImageRenderer(content: darkCanvas)
        darkR.scale = 1
        let darkImg = try XCTUnwrap(darkR.cgImage)
        let darkTrackPx = nvPixelAt(darkImg, x: 40, y: 16)
        XCTAssertLessThan(darkTrackPx.0, 80, "dark mode track should be dark")
    }
}
