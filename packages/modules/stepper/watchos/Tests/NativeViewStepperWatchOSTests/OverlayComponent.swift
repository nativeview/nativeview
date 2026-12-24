import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewStepperApple
import NativeViewWatchOS
import NativeViewWatchOSTestSupport
import SwiftUI
import XCTest
@testable import NativeViewStepperWatchOS

final class NvStepperOverlayComponentTests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testStepperOverlayDescriptorEventsDisabledMeasureAndFallback() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 160))
        let st = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 94, height: 32))
        let atMin = d.addNode(parent: root, rect: CGRect(x: 10, y: 54, width: 94, height: 32))
        let disParent = d.addNode(parent: root, rect: CGRect(x: 10, y: 98, width: 94, height: 32))
        let disChild = d.addNode(parent: disParent, rect: CGRect(x: 10, y: 98, width: 94, height: 32))
        d.setChildren(root, [st, atMin, disParent])
        d.setChildren(disParent, [disChild])

        let lbl = d.intern("Quantity")
        d.edit(NvStepperTables.Stepper.key, words: NvStepperTables.Stepper.words, sparse: true, defaults: NvStepperTables.Stepper.defaults, st, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.value, Float(5).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.min, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.max, Float(10).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.step, Float(1).bitPattern)
            NvSwiftUISceneDouble.putStr(&$0, NvStepperTables.Stepper.label, lbl)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.tint, Rgba.pack(30, 180, 90))
        }
        d.edit(NvStepperTables.Stepper.key, words: NvStepperTables.Stepper.words, sparse: true, defaults: NvStepperTables.Stepper.defaults, atMin, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.value, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.min, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.max, Float(10).bitPattern)
        }
        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, disParent) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Interaction.disabled, 1)
        }
        d.edit(NvStepperTables.Stepper.key, words: NvStepperTables.Stepper.words, sparse: true, defaults: NvStepperTables.Stepper.defaults, disChild, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.value, Float(3).bitPattern)
        }

        let comp = NvStepperOverlayComponent()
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
        XCTAssertGreaterThan(measured.width, 0)
        XCTAssertGreaterThan(measured.height, 0)
        bare.flags = nvLeafMeasureHasVisualChildren
        XCTAssertNil(comp.measureLeaf(bare, textMeasurer: tm))

        let controller = try d.makeController(surfaceId: 801, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        controller.store.sync()

        let steppers = controller.store.steppers()
        XCTAssertEqual(steppers.count, 3)
        XCTAssertEqual(steppers[0].id, st)
        XCTAssertEqual(steppers[0].model.clampedValue, 5)
        XCTAssertFalse(steppers[0].isDisabled)
        XCTAssertFalse(steppers[1].model.canDecrement)
        XCTAssertTrue(steppers[1].model.canIncrement)
        XCTAssertTrue(steppers[2].isDisabled, "ancestor Interaction::disabled must propagate")

        let a11y = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11y[st]?.label, "Quantity")
        XCTAssertEqual(a11y[st]?.value, "5")

        // Step dispatches Change + Commit with IEEE-754 f32 bits, suppresses unchanged, blocks disabled.
        d.dispatchedBatches.removeAll()
        let v0 = NvSwiftUIStepperView(descriptor: steppers[0], controller: controller)
        v0.dispatchStep(6)
        v0.dispatchStep(5) // unchanged -> suppressed
        NvSwiftUIStepperView(descriptor: steppers[2], controller: controller).dispatchStep(4)

        let emitted = d.dispatchedBatches.flatMap { $0 }.filter { $0.record.table == NvStepperTables.Stepper.key }
        XCTAssertEqual(emitted.count, 2)
        if emitted.count == 2 {
            XCTAssertEqual(emitted[0].record.node, st.raw)
            XCTAssertEqual(emitted[0].record.tableWords, NvTableWords(
                table: NvStepperTables.Stepper.key,
                event: NvStepperTables.Stepper.Event.change.rawValue,
                p0: Float(6).bitPattern
            ))
            XCTAssertEqual(emitted[1].record.tableWords, NvTableWords(
                table: NvStepperTables.Stepper.key,
                event: NvStepperTables.Stepper.Event.commit.rawValue,
                p0: Float(6).bitPattern
            ))
        }

        // Passive fallback draws green tinted border & glyphs.
        let passive = try XCTUnwrap(nvRenderScene(controller.store, width: 220, height: 160))
        let greenPx = nvCountPixels(passive, in: CGRect(x: 10, y: 10, width: 94, height: 32)) { r, g, b, _ in
            g > 130 && r < 100 && b < 130
        }
        XCTAssertGreaterThan(greenPx, 30)

        // Mounted overlay skips canvas fallback cleanly.
        let canvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: [st])
        }.frame(width: 220, height: 160)
        let r = ImageRenderer(content: canvas)
        r.scale = 1
        let skipped = try XCTUnwrap(r.cgImage)
        XCTAssertEqual(nvCountPixels(skipped, in: CGRect(x: 10, y: 10, width: 94, height: 32)) { _, _, _, a in a > 0 }, 0)
    }

    @MainActor
    func testStepperDefersToVisualChildAndSupportsDarkMode() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 200, height: 100))
        let deferSt = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 94, height: 32))
        let visChild = d.addNode(parent: deferSt, rect: CGRect(x: 10, y: 10, width: 94, height: 32))
        let standalone = d.addNode(parent: root, rect: CGRect(x: 10, y: 54, width: 94, height: 32))
        let noneChild = d.addNode(parent: standalone, rect: CGRect(x: 10, y: 54, width: 94, height: 32))
        d.setChildren(root, [deferSt, standalone])
        d.setChildren(deferSt, [visChild])
        d.setChildren(standalone, [noneChild])
        d.setDisplayNone(noneChild, true)

        for n in [deferSt, standalone] {
            d.edit(NvStepperTables.Stepper.key, words: NvStepperTables.Stepper.words, sparse: true, defaults: NvStepperTables.Stepper.defaults, n, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.value, Float(2).bitPattern)
            }
        }
        let controller = try d.makeController(surfaceId: 802, components: NvSwiftUIComponentRegistry(overlays: [NvStepperOverlayComponent()]))
        controller.store.sync()
        XCTAssertEqual(controller.store.steppers().map(\.id), [standalone])

        let darkCanvas = Canvas { ctx, _ in
            NvStepperOverlayComponent.draw(
                NvStepperModel(value: 5, min: 0, max: 10),
                in: CGRect(x: 0, y: 0, width: 94, height: 32),
                isDark: true,
                into: &ctx
            )
        }.frame(width: 94, height: 32)
        let dr = ImageRenderer(content: darkCanvas)
        dr.scale = 1
        let darkImg = try XCTUnwrap(dr.cgImage)
        let px = nvPixelAt(darkImg, x: 10, y: 6)
        XCTAssertLessThan(px.0, 80, "dark mode stepper surface should be dark")
    }
}
