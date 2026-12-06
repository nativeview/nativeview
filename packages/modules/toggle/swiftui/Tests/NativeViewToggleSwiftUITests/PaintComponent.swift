import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import NativeViewToggleApple
import NativeViewToggleSwiftUI
import SwiftUI
import XCTest

final class NvTogglePaintComponentTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testTogglePaintComponentRendersCheckedAndUncheckedThroughSceneRenderer() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 120, height: 60))
        let onToggle = d.addNode(parent: root, rect: CGRect(x: 4, y: 12, width: 52, height: 32))
        let offToggle = d.addNode(parent: root, rect: CGRect(x: 64, y: 12, width: 52, height: 32))
        d.setChildren(root, [onToggle, offToggle])
        d.edit(NvToggleTables.Toggle.key, words: NvToggleTables.Toggle.words, sparse: true, defaults: NvToggleTables.Toggle.defaults, onToggle, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.checked, 1)
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.tint, Rgba.pack(30, 210, 80))
        }
        d.edit(NvToggleTables.Toggle.key, words: NvToggleTables.Toggle.words, sparse: true, defaults: NvToggleTables.Toggle.defaults, offToggle, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.checked, 0)
        }

        let controller = try d.makeController(surfaceId: 101, components: NvSwiftUIComponentRegistry([NvTogglePaintComponent()]))
        controller.store.sync()
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 120, height: 60))

        let leftTrack = nvPixelAt(cg, x: 16, y: 28)
        XCTAssertGreaterThan(leftTrack.1, 180)
        XCTAssertLessThan(leftTrack.0, 60)
        let rightThumb = nvPixelAt(cg, x: 42, y: 28)
        XCTAssertGreaterThan(rightThumb.0, 235)
        XCTAssertGreaterThan(rightThumb.1, 235)
        XCTAssertGreaterThan(rightThumb.2, 235)

        let offThumb = nvPixelAt(cg, x: 78, y: 28)
        XCTAssertGreaterThan(offThumb.0, 235)
        XCTAssertGreaterThan(offThumb.1, 235)
        let offTrack = nvPixelAt(cg, x: 104, y: 28)
        XCTAssertGreaterThan(offTrack.3, 40)
        XCTAssertLessThan(offTrack.3, 140)
    }

    @MainActor
    func testToggleDefersToVisualChildButIgnoresDisplayNoneAndHiddenInput() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 180, height: 40))
        let deferToggle = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 60, height: 40))
        let visChild = d.addNode(parent: deferToggle, rect: CGRect(x: 0, y: 0, width: 60, height: 40))
        let noneToggle = d.addNode(parent: root, rect: CGRect(x: 60, y: 4, width: 52, height: 32))
        let noneChild = d.addNode(parent: noneToggle, rect: CGRect(x: 60, y: 4, width: 52, height: 32))
        let hiddenToggle = d.addNode(parent: root, rect: CGRect(x: 120, y: 4, width: 52, height: 32))
        let hiddenInput = d.addNode(parent: hiddenToggle, rect: CGRect(x: 120, y: 4, width: 52, height: 32))
        d.setChildren(root, [deferToggle, noneToggle, hiddenToggle])
        d.setChildren(deferToggle, [visChild])
        d.setChildren(noneToggle, [noneChild])
        d.setChildren(hiddenToggle, [hiddenInput])
        d.setDisplayNone(noneChild, true)

        for t in [deferToggle, noneToggle, hiddenToggle] {
            d.edit(NvToggleTables.Toggle.key, words: NvToggleTables.Toggle.words, sparse: true, defaults: NvToggleTables.Toggle.defaults, t, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.checked, 1)
                NvSwiftUISceneDouble.put(&$0, NvToggleTables.Toggle.tint, Rgba.pack(240, 30, 30))
            }
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, visChild) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(10, 40, 220))
        }
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, noneChild) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(10, 40, 220))
        }
        d.setDisplayNone(hiddenInput, true)

        let controller = try d.makeController(surfaceId: 102, components: NvSwiftUIComponentRegistry([NvTogglePaintComponent()]))
        controller.store.sync()
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 180, height: 40))

        // Visual child wins (blue)
        let deferred = nvPixelAt(cg, x: 30, y: 20)
        XCTAssertGreaterThan(deferred.2, 180)
        XCTAssertLessThan(deferred.0, 40)

        // display:none child ignored -> red toggle track painted
        let nonePx = nvPixelAt(cg, x: 72, y: 20)
        XCTAssertGreaterThan(nonePx.0, 180)
        XCTAssertLessThan(nonePx.2, 60)

        // InputKind.hidden child ignored -> red toggle track painted
        let hiddenPx = nvPixelAt(cg, x: 132, y: 20)
        XCTAssertGreaterThan(hiddenPx.0, 180)
        XCTAssertLessThan(hiddenPx.2, 60)
    }

    @MainActor
    func testToggleDisabledAttenuatesTrackAndThumbAlpha() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 120, height: 40))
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

        let controller = try d.makeController(surfaceId: 103, components: NvSwiftUIComponentRegistry([NvTogglePaintComponent()]))
        controller.store.sync()
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 120, height: 40))

        XCTAssertGreaterThan(nvPixelAt(cg, x: 16, y: 20).3, 240)
        let disTrack = nvPixelAt(cg, x: 76, y: 20)
        XCTAssertGreaterThan(disTrack.3, 80)
        XCTAssertLessThan(disTrack.3, 160)
        let disThumb = nvPixelAt(cg, x: 102, y: 20)
        XCTAssertLessThan(disThumb.3, 240)
    }
}
