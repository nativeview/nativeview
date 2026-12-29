import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewWatchOS
import NativeViewWatchOSTestSupport
import NativeViewToggleApple
import SwiftUI
import XCTest
@testable import NativeViewToggleWatchOS

#if os(macOS)
import AppKit
#endif

final class NvToggleOverlayComponentTests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testToggleOverlayDescriptorChromeSkipPassiveFallbackAndAccessibility() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 160, height: 80))
        let onToggle = d.addNode(parent: root, rect: CGRect(x: 4, y: 12, width: 52, height: 32))
        let offToggle = d.addNode(parent: root, rect: CGRect(x: 64, y: 12, width: 52, height: 32))
        d.setChildren(root, [onToggle, offToggle])
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, onToggle) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(120, 40, 220))
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderColor, Rgba.pack(80, 20, 160))
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderWidth, Float(2).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(8).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.opacity, Float(0.85).bitPattern)
        }
        let wifiStr = d.intern("Wi-Fi")
        d.edit(NvToggleTables.Toggle.key, words: NvToggleTables.Toggle.words, sparse: true, defaults: NvToggleTables.Toggle.defaults, onToggle, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.checked, 1)
            NvSwiftUISceneDouble.putStr(&$0, NvToggleTables.Toggle.label, wifiStr)
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.tint, Rgba.pack(30, 210, 80))
        }
        d.edit(NvToggleTables.Toggle.key, words: NvToggleTables.Toggle.words, sparse: true, defaults: NvToggleTables.Toggle.defaults, offToggle, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.checked, 0)
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.disabled, 1)
        }

        let comp = NvToggleOverlayComponent()
        XCTAssertTrue(comp.paintsOwnChrome)
        let controller = try d.makeController(surfaceId: 101, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        controller.store.sync()

        let toggles = controller.store.toggles()
        XCTAssertEqual(toggles.count, 2)
        XCTAssertEqual(toggles[0].id, onToggle)
        XCTAssertTrue(toggles[0].model.checked)
        XCTAssertEqual(toggles[0].model.label, "Wi-Fi")
        XCTAssertFalse(toggles[0].isDisabled)
        XCTAssertEqual(toggles[0].opacity, 0.85, accuracy: 1e-4)
        XCTAssertEqual(toggles[0].style.background?.packed, Rgba.pack(120, 40, 220))
        XCTAssertEqual(toggles[0].style.borderWidth, 2)

        XCTAssertEqual(toggles[1].id, offToggle)
        XCTAssertFalse(toggles[1].model.checked)
        XCTAssertTrue(toggles[1].isDisabled)

        let a11yById = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11yById[onToggle]?.label, "Wi-Fi")
        XCTAssertEqual(a11yById[onToggle]?.value, "1")
        XCTAssertEqual(a11yById[offToggle]?.value, "0")

        // Passive paintFallback draws track + thumb + custom bg when not skipped;
        // skipping mounted overlay skips BOTH toggle fallback AND Visual background/border (paintsOwnChrome).
        func renderSkipped(_ skip: Set<NodeId>) throws -> CGImage {
            let canvas = Canvas { ctx, _ in
                NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: skip)
            }.frame(width: 160, height: 80)
            let r = ImageRenderer(content: canvas)
            r.scale = 1
            return try XCTUnwrap(r.cgImage)
        }

        let passive = try renderSkipped([])
        let leftTrack = nvPixelAt(passive, x: 16, y: 28)
        XCTAssertGreaterThan(leftTrack.1, 150)
        let rightThumb = nvPixelAt(passive, x: 42, y: 28)
        XCTAssertGreaterThan(rightThumb.0, 200)
        XCTAssertGreaterThan(rightThumb.1, 200)
        XCTAssertGreaterThan(rightThumb.2, 200)

        let mounted = try renderSkipped([onToggle])
        let purpleWhenMounted = nvCountPixels(mounted, in: CGRect(x: 4, y: 12, width: 52, height: 32)) { _, _, _, a in a > 0 }
        XCTAssertEqual(purpleWhenMounted, 0, "mounted chrome-owning toggle overlay skips canvas bg/border/fallback")
    }

    @MainActor
    func testToggleDefersToVisualChildButMountsWithDisplayNoneChild() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 140, height: 40))
        let deferToggle = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 60, height: 40))
        let visChild = d.addNode(parent: deferToggle, rect: CGRect(x: 0, y: 0, width: 60, height: 40))
        let noneToggle = d.addNode(parent: root, rect: CGRect(x: 70, y: 4, width: 52, height: 32))
        let noneChild = d.addNode(parent: noneToggle, rect: CGRect(x: 70, y: 4, width: 52, height: 32))
        d.setChildren(root, [deferToggle, noneToggle])
        d.setChildren(deferToggle, [visChild])
        d.setChildren(noneToggle, [noneChild])
        d.setDisplayNone(noneChild, true)

        for t in [deferToggle, noneToggle] {
            d.edit(NvToggleTables.Toggle.key, words: NvToggleTables.Toggle.words, sparse: true, defaults: NvToggleTables.Toggle.defaults, t, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.checked, 1)
                NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.tint, Rgba.pack(240, 30, 30))
            }
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, visChild) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(10, 40, 220))
        }

        let controller = try d.makeController(
            surfaceId: 102,
            components: NvSwiftUIComponentRegistry(overlays: [NvToggleOverlayComponent()])
        )
        controller.store.sync()

        let toggles = controller.store.toggles()
        XCTAssertEqual(toggles.map(\.id), [noneToggle], "visual child defers overlay; display:none child does not")

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 140, height: 40))
        let deferred = nvPixelAt(cg, x: 30, y: 20)
        XCTAssertGreaterThan(deferred.2, 180)
        XCTAssertLessThan(deferred.0, 40)
        let nonePx = nvPixelAt(cg, x: 82, y: 20)
        XCTAssertGreaterThan(nonePx.0, 180)
        XCTAssertLessThan(nonePx.2, 60)
    }

    @MainActor
    func testToggleDisabledAttenuatesFallbackAndBlocksPressDispatch() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 140, height: 40))
        let enabledOn = d.addNode(parent: root, rect: CGRect(x: 4, y: 4, width: 52, height: 32))
        let disabledOn = d.addNode(parent: root, rect: CGRect(x: 64, y: 4, width: 52, height: 32))
        d.setChildren(root, [enabledOn, disabledOn])
        d.edit(NvToggleTables.Toggle.key, words: NvToggleTables.Toggle.words, sparse: true, defaults: NvToggleTables.Toggle.defaults, enabledOn, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.checked, 1)
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.tint, Rgba.pack(30, 210, 80))
        }
        d.edit(NvToggleTables.Toggle.key, words: NvToggleTables.Toggle.words, sparse: true, defaults: NvToggleTables.Toggle.defaults, disabledOn, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.checked, 1)
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.disabled, 1)
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.tint, Rgba.pack(30, 210, 80))
        }

        let comp = NvToggleOverlayComponent()
        let controller = try d.makeController(surfaceId: 103, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        controller.store.sync()

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 140, height: 40))
        XCTAssertGreaterThan(nvPixelAt(cg, x: 16, y: 20).3, 240)
        let disTrack = nvPixelAt(cg, x: 76, y: 20)
        XCTAssertGreaterThan(disTrack.3, 80)
        XCTAssertLessThan(disTrack.3, 160)

        let descs = controller.store.toggles()
        XCTAssertEqual(descs.count, 2)

        // Dispatch press through enabled toggle -> dispatches .press; disabled toggle -> blocked.
        d.dispatchedBatches.removeAll()
        NvSwiftUIToggleView(descriptor: descs[0], controller: controller).dispatchPressIfEnabled()
        NvSwiftUIToggleView(descriptor: descs[1], controller: controller).dispatchPressIfEnabled()
        let presses = d.dispatchedBatches.flatMap { $0 }.filter { $0.record.interaction == .press }
        XCTAssertEqual(presses.count, 1)
        XCTAssertEqual(presses[0].record.node, enabledOn.raw)
        XCTAssertEqual([presses[0].record.x, presses[0].record.y], [30, 20])

        // Verify SwiftUI view renders cleanly for both empty-label and labeled toggles.
        for desc in descs {
            let renderer = ImageRenderer(content: NvSwiftUIToggleView(descriptor: desc, controller: controller))
            renderer.scale = 1
            let img = try XCTUnwrap(renderer.cgImage)
            XCTAssertGreaterThan(img.width, 0)
            XCTAssertGreaterThan(img.height, 0)
        }
    }

    @MainActor
    func testToggleSubtreeDisabledAttenuatesPassiveFallbackAndDisablesDescriptor() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 140, height: 40))
        let disabledGroup = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 140, height: 40))
        let toggle = d.addNode(parent: disabledGroup, rect: CGRect(x: 4, y: 4, width: 52, height: 32))
        d.setChildren(root, [disabledGroup])
        d.setChildren(disabledGroup, [toggle])
        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, disabledGroup) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Interaction.disabled, 1)
        }
        d.edit(NvToggleTables.Toggle.key, words: NvToggleTables.Toggle.words, sparse: true, defaults: NvToggleTables.Toggle.defaults, toggle, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.checked, 1)
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.tint, Rgba.pack(30, 210, 80))
        }

        let controller = try d.makeController(
            surfaceId: 104,
            components: NvSwiftUIComponentRegistry(overlays: [NvToggleOverlayComponent()])
        )
        controller.store.sync()

        let descs = controller.store.toggles()
        XCTAssertEqual(descs.count, 1)
        XCTAssertTrue(descs[0].isDisabled, "mounted overlay inherits ancestor Interaction.disabled")

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 140, height: 40))
        let trackPx = nvPixelAt(cg, x: 16, y: 20)
        XCTAssertGreaterThan(trackPx.3, 80)
        XCTAssertLessThan(trackPx.3, 160, "passive fallback must attenuate opacity inside a disabled ancestor")
    }
}
