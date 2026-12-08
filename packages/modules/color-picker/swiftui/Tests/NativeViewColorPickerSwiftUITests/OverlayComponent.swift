import CNvAbi
import CoreGraphics
import Foundation
import NativeViewColorPickerApple
import NativeViewHost
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import SwiftUI
import XCTest
@testable import NativeViewColorPickerSwiftUI

final class NvColorPickerOverlayComponentTests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testColorPickerOverlayDescriptorEventsAlphaClampingDisabledAndFallback() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 180))
        let opaque = d.addNode(parent: root, rect: CGRect(x: 10, y: 12, width: 120, height: 32))
        let alpha = d.addNode(parent: root, rect: CGRect(x: 10, y: 56, width: 44, height: 32))
        let disParent = d.addNode(parent: root, rect: CGRect(x: 10, y: 100, width: 44, height: 32))
        let disChild = d.addNode(parent: disParent, rect: CGRect(x: 10, y: 100, width: 44, height: 32))
        d.setChildren(root, [opaque, alpha, disParent])
        d.setChildren(disParent, [disChild])

        let lbl = d.intern("Accent color")
        d.edit(NvColorPickerTables.ColorPicker.key, words: NvColorPickerTables.ColorPicker.words, sparse: true, defaults: NvColorPickerTables.ColorPicker.defaults, opaque, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvColorPickerTables.ColorPicker.value, Rgba.pack(30, 180, 90, 128))
            NvSwiftUISceneDouble.put(&$0, NvColorPickerTables.ColorPicker.supportsAlpha, 0)
            NvSwiftUISceneDouble.putStr(&$0, NvColorPickerTables.ColorPicker.label, lbl)
        }
        d.edit(NvColorPickerTables.ColorPicker.key, words: NvColorPickerTables.ColorPicker.words, sparse: true, defaults: NvColorPickerTables.ColorPicker.defaults, alpha, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvColorPickerTables.ColorPicker.value, Rgba.pack(37, 99, 235, 128))
            NvSwiftUISceneDouble.put(&$0, NvColorPickerTables.ColorPicker.supportsAlpha, 1)
        }
        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, disParent) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Interaction.disabled, 1)
        }
        d.edit(NvColorPickerTables.ColorPicker.key, words: NvColorPickerTables.ColorPicker.words, sparse: true, defaults: NvColorPickerTables.ColorPicker.defaults, disChild, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvColorPickerTables.ColorPicker.value, Rgba.pack(220, 38, 38))
        }

        let comp = NvColorPickerOverlayComponent()
        XCTAssertTrue(comp.paintsOwnChrome)
        let controller = try d.makeController(surfaceId: 701, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        controller.store.sync()

        let pickers = controller.store.colorPickers()
        XCTAssertEqual(pickers.count, 3)
        XCTAssertEqual(pickers[0].id, opaque)
        XCTAssertEqual(pickers[0].model.normalizedValue, Rgba(r: 30, g: 180, b: 90, a: 255))
        XCTAssertEqual(pickers[0].model.hexString, "#1eb45a")
        XCTAssertFalse(pickers[0].isDisabled)
        XCTAssertEqual(pickers[1].id, alpha)
        XCTAssertEqual(pickers[1].model.hexString, "#2563eb80")
        XCTAssertEqual(pickers[2].id, disChild)
        XCTAssertTrue(pickers[2].isDisabled, "ancestor Interaction::disabled must propagate to child color picker")

        let a11y = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11y[opaque]?.label, "Accent color")
        XCTAssertEqual(a11y[opaque]?.value, "#1eb45a")
        XCTAssertEqual(a11y[alpha]?.value, "#2563eb80")

        // Dispatch clamps alpha when !supportsAlpha, emits Change + Commit, and blocks disabled nodes.
        d.dispatchedBatches.removeAll()
        let v0 = NvSwiftUIColorPickerView(descriptor: pickers[0], controller: controller)
        let candidate = NvColorPickerModel.makeSrgbCGColor(Rgba(r: 0xAA, g: 0xBB, b: 0xCC, a: 0x40))
        v0.dispatchColor(candidate)
        NvSwiftUIColorPickerView(descriptor: pickers[2], controller: controller).dispatchColor(candidate)

        let emitted = d.dispatchedBatches.flatMap { $0 }.filter { $0.kind == .tableEvent }
        XCTAssertEqual(emitted.count, 2)
        if emitted.count == 2 {
            let expectedWord = Rgba.pack(0xAA, 0xBB, 0xCC, 0xFF)
            XCTAssertEqual(emitted[0].nodeId, opaque.raw)
            XCTAssertEqual(emitted[0].payload, .tableWords(
                table: NvColorPickerTables.ColorPicker.key,
                event: NvColorPickerTables.ColorPicker.Event.change.rawValue,
                p0: expectedWord
            ))
            XCTAssertEqual(emitted[1].payload, .tableWords(
                table: NvColorPickerTables.ColorPicker.key,
                event: NvColorPickerTables.ColorPicker.Event.commit.rawValue,
                p0: expectedWord
            ))
        }

        // Passive fallback draws green swatch on `opaque` and semi-transparent blue on `alpha`.
        let passive = try XCTUnwrap(nvRenderScene(controller.store, width: 220, height: 150))
        let greenPx = nvCountPixels(passive, in: CGRect(x: 10, y: 12, width: 44, height: 32)) { r, g, b, _ in
            g > 130 && r < 80 && b < 130
        }
        XCTAssertGreaterThan(greenPx, 100)

        // Mounted overlay skips canvas fallback cleanly.
        let canvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: [opaque])
        }.frame(width: 220, height: 150)
        let r = ImageRenderer(content: canvas)
        r.scale = 1
        let skipped = try XCTUnwrap(r.cgImage)
        XCTAssertEqual(nvCountPixels(skipped, in: CGRect(x: 10, y: 12, width: 120, height: 32)) { _, _, _, a in a > 0 }, 0)

        // Render SwiftUI overlay views cleanly.
        for desc in pickers {
            let vr = ImageRenderer(content: NvSwiftUIColorPickerView(descriptor: desc, controller: controller))
            vr.scale = 1
            let img = try XCTUnwrap(vr.cgImage)
            XCTAssertGreaterThan(img.width, 0)
            XCTAssertGreaterThan(img.height, 0)
        }
    }

    @MainActor
    func testColorPickerDefersToVisualChildAndMirrorsRtlWideSwatch() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 200, height: 120))
        let deferCp = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 140, height: 32))
        let visChild = d.addNode(parent: deferCp, rect: CGRect(x: 10, y: 10, width: 140, height: 32))
        let rtlCp = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 140, height: 32))
        let noneChild = d.addNode(parent: rtlCp, rect: CGRect(x: 10, y: 60, width: 140, height: 32))
        d.setChildren(root, [deferCp, rtlCp])
        d.setChildren(deferCp, [visChild])
        d.setChildren(rtlCp, [noneChild])
        d.setDisplayNone(noneChild, true)
        d.setLayoutDirection(rtlCp, UInt8(nvLayoutDirRtl))

        for n in [deferCp, rtlCp] {
            d.edit(NvColorPickerTables.ColorPicker.key, words: NvColorPickerTables.ColorPicker.words, sparse: true, defaults: NvColorPickerTables.ColorPicker.defaults, n, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvColorPickerTables.ColorPicker.value, Rgba.pack(220, 40, 40))
            }
        }
        let controller = try d.makeController(surfaceId: 702, components: NvSwiftUIComponentRegistry(overlays: [NvColorPickerOverlayComponent()]))
        controller.store.sync()

        let mounted = controller.store.colorPickers()
        XCTAssertEqual(mounted.map(\.id), [rtlCp])
        XCTAssertTrue(mounted[0].isRtl)

        // Wide RTL color picker paints red swatch on the RIGHT side (not left).
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 200, height: 120))
        let rightSwatch = nvCountPixels(cg, in: CGRect(x: 118, y: 62, width: 30, height: 28)) { r, g, b, _ in r > 170 && g < 100 && b < 100 }
        let leftArea = nvCountPixels(cg, in: CGRect(x: 12, y: 62, width: 30, height: 28)) { r, g, b, _ in r > 170 && g < 100 && b < 100 }
        XCTAssertGreaterThan(rightSwatch, 100, "RTL wide color picker must paint swatch on the right")
        XCTAssertEqual(leftArea, 0, "RTL wide color picker must not paint swatch on the left")

        // Dark-mode canvas fallback renders distinct darker surface fill than light mode.
        let lightCanvas = ImageRenderer(content: Canvas { ctx, _ in
            NvColorPickerOverlayComponent.draw(
                mounted[0].model,
                in: CGRect(x: 0, y: 0, width: 140, height: 32),
                isRtl: false,
                isDark: false,
                into: &ctx
            )
        }.frame(width: 140, height: 32))
        lightCanvas.scale = 1
        let darkCanvas = ImageRenderer(content: Canvas { ctx, _ in
            NvColorPickerOverlayComponent.draw(
                mounted[0].model,
                in: CGRect(x: 0, y: 0, width: 140, height: 32),
                isRtl: false,
                isDark: true,
                into: &ctx
            )
        }.frame(width: 140, height: 32))
        darkCanvas.scale = 1
        let lightImg = try XCTUnwrap(lightCanvas.cgImage)
        let darkImg = try XCTUnwrap(darkCanvas.cgImage)
        let lightBg = nvCountPixels(lightImg, in: CGRect(x: 60, y: 4, width: 40, height: 24)) { r, g, b, _ in r > 200 && g > 200 && b > 200 }
        let darkBg = nvCountPixels(darkImg, in: CGRect(x: 60, y: 4, width: 40, height: 24)) { r, g, b, _ in r < 80 && g < 80 && b < 90 }
        XCTAssertGreaterThan(lightBg, 100)
        XCTAssertGreaterThan(darkBg, 100)
    }
}
