import CNvAbi
import CoreGraphics
import Foundation
import NativeViewDatePickerApple
import NativeViewHost
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import SwiftUI
import XCTest
@testable import NativeViewDatePickerSwiftUI

final class NvDatePickerOverlayComponentTests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testDatePickerOverlayDescriptorBoundsEventsSnapbackDisabledAndFallback() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 240, height: 180))
        let both = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 160, height: 36))
        let minOnly = d.addNode(parent: root, rect: CGRect(x: 10, y: 52, width: 160, height: 36))
        let maxOnly = d.addNode(parent: root, rect: CGRect(x: 10, y: 94, width: 160, height: 36))
        let disParent = d.addNode(parent: root, rect: CGRect(x: 10, y: 136, width: 160, height: 36))
        let disChild = d.addNode(parent: disParent, rect: CGRect(x: 10, y: 136, width: 160, height: 36))
        d.setChildren(root, [both, minOnly, maxOnly, disParent])
        d.setChildren(disParent, [disChild])

        let ph = d.intern("Select date")
        let lbl = d.intern("Start date")
        d.edit(NvDatePickerTables.DatePicker.key, words: NvDatePickerTables.DatePicker.words, sparse: true, defaults: NvDatePickerTables.DatePicker.defaults, both, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.value, UInt32(bitPattern: 20260615))
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.min, UInt32(bitPattern: 20260601))
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.max, UInt32(bitPattern: 20260630))
            NvSwiftUISceneDouble.putStr(&$0, NvDatePickerTables.DatePicker.label, lbl)
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.tint, Rgba.pack(30, 180, 90))
        }
        d.edit(NvDatePickerTables.DatePicker.key, words: NvDatePickerTables.DatePicker.words, sparse: true, defaults: NvDatePickerTables.DatePicker.defaults, minOnly, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.min, UInt32(bitPattern: 20260101))
            NvSwiftUISceneDouble.putStr(&$0, NvDatePickerTables.DatePicker.placeholder, ph)
        }
        d.edit(NvDatePickerTables.DatePicker.key, words: NvDatePickerTables.DatePicker.words, sparse: true, defaults: NvDatePickerTables.DatePicker.defaults, maxOnly, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.max, UInt32(bitPattern: 20261231))
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.value, UInt32(bitPattern: 20260704))
        }
        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, disParent) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Interaction.disabled, 1)
        }
        d.edit(NvDatePickerTables.DatePicker.key, words: NvDatePickerTables.DatePicker.words, sparse: true, defaults: NvDatePickerTables.DatePicker.defaults, disChild, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.value, UInt32(bitPattern: 20261207))
        }

        let comp = NvDatePickerOverlayComponent()
        XCTAssertTrue(comp.paintsOwnChrome)
        let controller = try d.makeController(surfaceId: 501, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        controller.store.sync()

        let pickers = controller.store.datePickers()
        XCTAssertEqual(pickers.count, 4)
        XCTAssertEqual(pickers[0].id, both)
        XCTAssertEqual(pickers[0].model.displayText, "2026-06-15")
        XCTAssertNotNil(pickers[0].model.minDate)
        XCTAssertNotNil(pickers[0].model.maxDate)
        XCTAssertEqual(pickers[1].model.displayText, "Select date")
        XCTAssertNotNil(pickers[1].model.minDate)
        XCTAssertNil(pickers[1].model.maxDate)
        XCTAssertNil(pickers[2].model.minDate)
        XCTAssertNotNil(pickers[2].model.maxDate)
        XCTAssertTrue(pickers[3].isDisabled, "ancestor Interaction::disabled must propagate to child date picker")

        let a11y = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11y[both]?.label, "Start date")
        XCTAssertEqual(a11y[both]?.value, "2026-06-15")
        XCTAssertEqual(a11y[minOnly]?.value, "Select date")

        // Dispatch clamps out-of-range dates, emits exact YYYYMMDD in p0, and blocks disabled nodes (zero @State warnings).
        d.dispatchedBatches.removeAll()
        let v0 = NvSwiftUIDatePickerView(descriptor: pickers[0], controller: controller)
        XCTAssertEqual(NvDatePickerModel.packed(from: pickers[0].model.displayDate()), 20260615)
        v0.dispatchDateChange(try XCTUnwrap(NvDatePickerModel.date(fromPacked: 20260901)))
        NvSwiftUIDatePickerView(descriptor: pickers[3], controller: controller).dispatchDateChange(
            try XCTUnwrap(NvDatePickerModel.date(fromPacked: 20260505))
        )

        let emitted = d.dispatchedBatches.flatMap { $0 }.filter { $0.kind == .tableEvent }
        XCTAssertEqual(emitted.count, 1)
        if emitted.count == 1 {
            XCTAssertEqual(emitted[0].nodeId, both.raw)
            XCTAssertEqual(emitted[0].payload, .tableWords(
                table: NvDatePickerTables.DatePicker.key,
                event: NvDatePickerTables.DatePicker.Event.change.rawValue,
                p0: 20260630
            ))
        }

        // Passive fallback draws green tinted border & calendar glyph.
        let passive = try XCTUnwrap(nvRenderScene(controller.store, width: 240, height: 180))
        let greenPx = nvCountPixels(passive, in: CGRect(x: 10, y: 10, width: 160, height: 36)) { r, g, b, _ in
            g > 130 && r < 100 && b < 130
        }
        XCTAssertGreaterThan(greenPx, 40)

        // Mounted overlay skips canvas fallback cleanly.
        let canvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: [both])
        }.frame(width: 240, height: 180)
        let r = ImageRenderer(content: canvas)
        r.scale = 1
        let skipped = try XCTUnwrap(r.cgImage)
        XCTAssertEqual(nvCountPixels(skipped, in: CGRect(x: 10, y: 10, width: 160, height: 36)) { _, _, _, a in a > 0 }, 0)

        // Render all 4 bound cases (min...max, min..., ...max, unbounded) cleanly.
        for desc in pickers {
            let vr = ImageRenderer(content: NvSwiftUIDatePickerView(descriptor: desc, controller: controller))
            vr.scale = 1
            let img = try XCTUnwrap(vr.cgImage)
            XCTAssertGreaterThan(img.width, 0)
            XCTAssertGreaterThan(img.height, 0)
        }
    }

    @MainActor
    func testDatePickerDefersToVisualChildAndHonorsExplicitZeroRadiusAndRtlIcon() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 120))
        let deferDp = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 160, height: 36))
        let visChild = d.addNode(parent: deferDp, rect: CGRect(x: 10, y: 10, width: 160, height: 36))
        let rtlDp = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 160, height: 36))
        let noneChild = d.addNode(parent: rtlDp, rect: CGRect(x: 10, y: 60, width: 160, height: 36))
        d.setChildren(root, [deferDp, rtlDp])
        d.setChildren(deferDp, [visChild])
        d.setChildren(rtlDp, [noneChild])
        d.setDisplayNone(noneChild, true)
        d.setLayoutDirection(rtlDp, UInt8(nvLayoutDirRtl))

        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, rtlDp) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(0).bitPattern)
        }
        for n in [deferDp, rtlDp] {
            d.edit(NvDatePickerTables.DatePicker.key, words: NvDatePickerTables.DatePicker.words, sparse: true, defaults: NvDatePickerTables.DatePicker.defaults, n, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.tint, Rgba.pack(220, 40, 40))
            }
        }
        let controller = try d.makeController(surfaceId: 502, components: NvSwiftUIComponentRegistry(overlays: [NvDatePickerOverlayComponent()]))
        controller.store.sync()

        let mounted = controller.store.datePickers()
        XCTAssertEqual(mounted.map(\.id), [rtlDp])
        XCTAssertTrue(mounted[0].isRtl)
        XCTAssertEqual(controller.store.withTables { $0.hasExplicitZeroBorderRadius(rtlDp.index) }, true)

        // RTL mirrors red calendar glyph to the left side of the trigger box.
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 220, height: 120))
        let leftIcon = nvCountPixels(cg, in: CGRect(x: 14, y: 66, width: 24, height: 24)) { r, g, b, _ in r > 160 && g < 100 && b < 100 }
        let rightInterior = nvCountPixels(cg, in: CGRect(x: 140, y: 66, width: 24, height: 24)) { r, g, b, _ in r > 160 && g < 100 && b < 100 }
        XCTAssertGreaterThan(leftIcon, 8, "RTL date picker must paint calendar icon on the left")
        XCTAssertEqual(rightInterior, 0, "RTL date picker must not paint calendar icon on the right")

        // 1582 Julian–Gregorian gap bounds render cleanly without ClosedRange crash, and Visual::background_fill paints.
        d.resources[42] = (NvBackgroundFillView.resourceKind.value, nvPackU32Words([0, Rgba.pack(20, 40, 230)]))
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, rtlDp) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.outlineOffset, Float(2).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.backgroundFill, 42)
        }
        d.edit(NvDatePickerTables.DatePicker.key, words: NvDatePickerTables.DatePicker.words, sparse: true, defaults: NvDatePickerTables.DatePicker.defaults, rtlDp, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.value, UInt32(bitPattern: 15821015))
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.min, UInt32(bitPattern: 15821010))
            NvSwiftUISceneDouble.put(&$0, NvDatePickerTables.DatePicker.max, UInt32(bitPattern: 15821015))
        }
        d.frameId += 1
        controller.store.sync()
        XCTAssertEqual(controller.store.withTables { $0.hasExplicitZeroBorderRadius(rtlDp.index) }, false)
        let gapDesc = try XCTUnwrap(controller.store.datePickers().first)
        XCTAssertNotNil(gapDesc.resolvedBackground)
        let vr = ImageRenderer(content: NvSwiftUIDatePickerView(descriptor: gapDesc, controller: controller))
        vr.scale = 1
        XCTAssertNotNil(vr.cgImage)
        let filled = try XCTUnwrap(nvRenderScene(controller.store, width: 220, height: 120))
        let blueInterior = nvPixelAt(filled, x: 90, y: 78)
        XCTAssertGreaterThan(blueInterior.2, 180, "Visual::background_fill must paint blue trigger background")
    }

    @MainActor
    func testDatePickerMeasureLeafAndLightDarkFallbackColors() throws {
        let comp = NvDatePickerOverlayComponent()
        var bare = NvLeafMeasureInput()
        bare.known_width = .nan
        bare.known_height = .nan
        bare.avail_width_kind = UInt8(nvAvailSpaceMaxContent)
        bare.avail_height_kind = UInt8(nvAvailSpaceMaxContent)
        let tm = NvLeafTextMeasurer { _, _, _, _ in .zero }
        let measured = try XCTUnwrap(comp.measureLeaf(bare, textMeasurer: tm))
        XCTAssertGreaterThanOrEqual(measured.width, CGFloat(NvDatePickerModel.defaultWidthPx))
        XCTAssertGreaterThanOrEqual(measured.height, CGFloat(NvDatePickerModel.defaultHeightPx))

        var minInput = bare
        minInput.avail_width_kind = UInt8(nvAvailSpaceMinContent)
        let minMeasured = try XCTUnwrap(comp.measureLeaf(minInput, textMeasurer: tm))
        XCTAssertEqual(minMeasured.width, CGFloat(NvDatePickerModel.minWidthPx))

        let model = NvDatePickerModel(value: 0, placeholder: "Pick date")
        let lightRenderer = ImageRenderer(content: Canvas { ctx, sz in
            NvDatePickerOverlayComponent.draw(model, in: CGRect(origin: .zero, size: sz), isDark: false, into: &ctx)
        }.frame(width: 160, height: 36))
        lightRenderer.scale = 1
        let darkRenderer = ImageRenderer(content: Canvas { ctx, sz in
            NvDatePickerOverlayComponent.draw(model, in: CGRect(origin: .zero, size: sz), isDark: true, into: &ctx)
        }.frame(width: 160, height: 36))
        darkRenderer.scale = 1

        let lightImg = try XCTUnwrap(lightRenderer.cgImage)
        let darkImg = try XCTUnwrap(darkRenderer.cgImage)
        // Interior background pixel away from text and icon.
        let lightBg = nvPixelAt(lightImg, x: 110, y: 18)
        let darkBg = nvPixelAt(darkImg, x: 110, y: 18)
        XCTAssertGreaterThan(lightBg.0, 230, "light-mode date picker background must be white")
        XCTAssertLessThan(darkBg.0, 60, "dark-mode date picker background must use dark slate (#1E293B)")
        XCTAssertGreaterThan(darkBg.2, darkBg.0, "dark-mode slate background has blue channel > red channel")
    }
}
