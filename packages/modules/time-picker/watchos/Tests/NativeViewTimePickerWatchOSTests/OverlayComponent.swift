import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewWatchOS
import NativeViewWatchOSTestSupport
import NativeViewTimePickerApple
import SwiftUI
import XCTest
@testable import NativeViewTimePickerWatchOS

final class NvTimePickerOverlayComponentTests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testTimePickerOverlayDescriptorBoundsEventsDisabledMeasureAndFallback() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 240, height: 180))
        let tp24 = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 156, height: 36))
        let tpUnset = d.addNode(parent: root, rect: CGRect(x: 10, y: 54, width: 156, height: 36))
        let disParent = d.addNode(parent: root, rect: CGRect(x: 10, y: 98, width: 156, height: 36))
        let disChild = d.addNode(parent: disParent, rect: CGRect(x: 10, y: 98, width: 156, height: 36))
        d.setChildren(root, [tp24, tpUnset, disParent])
        d.setChildren(disParent, [disChild])

        let ph = d.intern("Select time")
        let lbl = d.intern("Meeting time")
        d.edit(NvTimePickerTables.TimePicker.key, words: NvTimePickerTables.TimePicker.words, sparse: true, defaults: NvTimePickerTables.TimePicker.defaults, tp24, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.value, 52_245)
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.min, 32_400)
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.max, 61_200)
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.stepSeconds, 15)
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.use24h, 1)
            NvSwiftUISceneDouble.putStr(&$0, NvTimePickerTables.TimePicker.label, lbl)
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.tint, Rgba.pack(30, 180, 90))
        }
        d.edit(NvTimePickerTables.TimePicker.key, words: NvTimePickerTables.TimePicker.words, sparse: true, defaults: NvTimePickerTables.TimePicker.defaults, tpUnset, primary: true) {
            NvSwiftUISceneDouble.putStr(&$0, NvTimePickerTables.TimePicker.placeholder, ph)
        }
        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, disParent) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Interaction.disabled, 1)
        }
        d.edit(NvTimePickerTables.TimePicker.key, words: NvTimePickerTables.TimePicker.words, sparse: true, defaults: NvTimePickerTables.TimePicker.defaults, disChild, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.value, 36_000)
        }

        let comp = NvTimePickerOverlayComponent()
        XCTAssertTrue(comp.paintsOwnChrome)
        XCTAssertTrue(comp.hasLeafMeasurer)
        XCTAssertTrue(comp.ownsNativePointer)

        var bare = NvLeafMeasureInput()
        bare.known_width = .nan
        bare.known_height = .nan
        bare.avail_width_kind = UInt8(nvAvailSpaceMaxContent)
        bare.avail_height_kind = UInt8(nvAvailSpaceMaxContent)
        let tm = NvLeafTextMeasurer { _, _, _, _ in .zero }
        let measured = try XCTUnwrap(comp.measureLeaf(bare, textMeasurer: tm))
        #if os(macOS)
        XCTAssertGreaterThanOrEqual(measured.width, 100)
        XCTAssertGreaterThanOrEqual(measured.height, 20)
        XCTAssertLessThan(measured.height, 36)
        #else
        XCTAssertGreaterThanOrEqual(measured.width, 156)
        XCTAssertGreaterThanOrEqual(measured.height, 36)
        #endif
        bare.flags = nvLeafMeasureHasVisualChildren
        XCTAssertNil(comp.measureLeaf(bare, textMeasurer: tm))

        let controller = try d.makeController(surfaceId: 701, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        controller.store.sync()

        let pickers = controller.store.timePickers()
        XCTAssertEqual(pickers.count, 3)
        XCTAssertEqual(pickers[0].id, tp24)
        XCTAssertEqual(pickers[0].model.displayText, "14:30:45")
        XCTAssertFalse(pickers[0].isDisabled)
        XCTAssertEqual(pickers[1].model.displayText, "Select time")
        XCTAssertTrue(pickers[2].isDisabled, "ancestor Interaction::disabled must propagate")

        let a11y = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11y[tp24]?.label, "Meeting time")
        XCTAssertEqual(a11y[tp24]?.value, "14:30:45")
        XCTAssertEqual(a11y[tpUnset]?.value, "Select time")

        // Clamped Change dispatch + disabled block.
        d.dispatchedBatches.removeAll()
        NvSwiftUITimePickerView(descriptor: pickers[0], controller: controller).dispatchTimeChange(80_000)
        NvSwiftUITimePickerView(descriptor: pickers[2], controller: controller).dispatchTimeChange(40_000)

        let emitted = d.dispatchedBatches.flatMap { $0 }.filter { $0.record.table == NvTimePickerTables.TimePicker.key }
        XCTAssertEqual(emitted.count, 1)
        if emitted.count == 1 {
            XCTAssertEqual(emitted[0].record.node, tp24.raw)
            XCTAssertEqual(emitted[0].record.tableWords, NvTableWords(
                table: NvTimePickerTables.TimePicker.key,
                event: NvTimePickerTables.TimePicker.Event.change.rawValue,
                p0: 61_200
            ))
        }

        // Passive fallback draws green tinted border & clock icon.
        let passive = try XCTUnwrap(nvRenderScene(controller.store, width: 240, height: 180))
        let greenPx = nvCountPixels(passive, in: CGRect(x: 10, y: 10, width: 156, height: 36)) { r, g, b, _ in
            g > 130 && r < 100 && b < 130
        }
        XCTAssertGreaterThan(greenPx, 30)

        // Mounted overlay skips canvas fallback cleanly.
        let canvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: [tp24])
        }.frame(width: 240, height: 180)
        let r = ImageRenderer(content: canvas)
        r.scale = 1
        let skipped = try XCTUnwrap(r.cgImage)
        XCTAssertEqual(nvCountPixels(skipped, in: CGRect(x: 10, y: 10, width: 156, height: 36)) { _, _, _, a in a > 0 }, 0)
    }

    @MainActor
    func testTimePickerDefersToVisualChildAndMirrorsRtlClockIcon() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 120))
        let deferTp = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 156, height: 36))
        let visChild = d.addNode(parent: deferTp, rect: CGRect(x: 10, y: 10, width: 156, height: 36))
        let rtlTp = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 156, height: 36))
        let noneChild = d.addNode(parent: rtlTp, rect: CGRect(x: 10, y: 60, width: 156, height: 36))
        d.setChildren(root, [deferTp, rtlTp])
        d.setChildren(deferTp, [visChild])
        d.setChildren(rtlTp, [noneChild])
        d.setDisplayNone(noneChild, true)
        d.setLayoutDirection(rtlTp, UInt8(nvLayoutDirRtl))

        for n in [deferTp, rtlTp] {
            d.edit(NvTimePickerTables.TimePicker.key, words: NvTimePickerTables.TimePicker.words, sparse: true, defaults: NvTimePickerTables.TimePicker.defaults, n, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.tint, Rgba.pack(220, 40, 40))
            }
        }
        let controller = try d.makeController(surfaceId: 702, components: NvSwiftUIComponentRegistry(overlays: [NvTimePickerOverlayComponent()]))
        controller.store.sync()

        let mounted = controller.store.timePickers()
        XCTAssertEqual(mounted.map(\.id), [rtlTp])
        XCTAssertTrue(mounted[0].isRtl)

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 220, height: 120))
        let leftIcon = nvCountPixels(cg, in: CGRect(x: 14, y: 66, width: 24, height: 24)) { r, g, b, _ in r > 160 && g < 100 && b < 100 }
        let rightInterior = nvCountPixels(cg, in: CGRect(x: 136, y: 66, width: 24, height: 24)) { r, g, b, _ in r > 160 && g < 100 && b < 100 }
        XCTAssertGreaterThan(leftIcon, 8, "RTL time picker must paint clock icon on the left")
        XCTAssertEqual(rightInterior, 0, "RTL time picker must not paint clock icon on the right")
    }
}
