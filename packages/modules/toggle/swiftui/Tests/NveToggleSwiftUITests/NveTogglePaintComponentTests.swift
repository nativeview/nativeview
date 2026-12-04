import CNveAbi
import CoreGraphics
import Foundation
import NveHost
import NveSwiftUI
import NveSwiftUITestSupport
import NveToggleApple
import NveToggleSwiftUI
import SwiftUI
import XCTest

final class NveTogglePaintComponentTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NveSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testTogglePaintComponentRendersCheckedAndUncheckedThroughSceneRenderer() throws {
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 120, height: 60))
        let onToggle = d.addNode(parent: root, rect: CGRect(x: 4, y: 12, width: 52, height: 32))
        let offToggle = d.addNode(parent: root, rect: CGRect(x: 64, y: 12, width: 52, height: 32))
        d.setChildren(root, [onToggle, offToggle])
        d.edit(NveToggleTables.Toggle.key, words: NveToggleTables.Toggle.words, sparse: true, defaults: NveToggleTables.Toggle.defaults, onToggle, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveToggleTables.Toggle.checked, 1)
            NveSwiftUISceneDouble.put(&$0, NveToggleTables.Toggle.tint, Rgba.pack(30, 210, 80))
        }
        d.edit(NveToggleTables.Toggle.key, words: NveToggleTables.Toggle.words, sparse: true, defaults: NveToggleTables.Toggle.defaults, offToggle, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveToggleTables.Toggle.checked, 0)
        }

        let controller = try d.makeController(surfaceId: 101, components: NveSwiftUIComponentRegistry([NveTogglePaintComponent()]))
        controller.store.sync()
        let cg = try XCTUnwrap(nveRenderScene(controller.store, width: 120, height: 60))

        let leftTrack = nvePixelAt(cg, x: 16, y: 28)
        XCTAssertGreaterThan(leftTrack.1, 180)
        XCTAssertLessThan(leftTrack.0, 60)
        let rightThumb = nvePixelAt(cg, x: 42, y: 28)
        XCTAssertGreaterThan(rightThumb.0, 235)
        XCTAssertGreaterThan(rightThumb.1, 235)
        XCTAssertGreaterThan(rightThumb.2, 235)

        let offThumb = nvePixelAt(cg, x: 78, y: 28)
        XCTAssertGreaterThan(offThumb.0, 235)
        XCTAssertGreaterThan(offThumb.1, 235)
        let offTrack = nvePixelAt(cg, x: 104, y: 28)
        XCTAssertGreaterThan(offTrack.3, 40)
        XCTAssertLessThan(offTrack.3, 140)
    }

    @MainActor
    func testToggleDefersToVisualChildButIgnoresDisplayNoneAndHiddenInput() throws {
        let d = NveSwiftUISceneDouble.shared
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
            d.edit(NveToggleTables.Toggle.key, words: NveToggleTables.Toggle.words, sparse: true, defaults: NveToggleTables.Toggle.defaults, t, primary: true) {
                NveSwiftUISceneDouble.put(&$0, NveToggleTables.Toggle.checked, 1)
                NveSwiftUISceneDouble.put(&$0, NveToggleTables.Toggle.tint, Rgba.pack(240, 30, 30))
            }
        }
        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, visChild) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(10, 40, 220))
        }
        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, noneChild) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(10, 40, 220))
        }
        d.edit(NveTables.TextInput.key, words: NveTables.TextInput.words, sparse: true, defaults: NveTables.TextInput.defaults, hiddenInput, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveTables.TextInput.inputKind, NveInputKind.hidden.rawValue)
        }

        let controller = try d.makeController(surfaceId: 102, components: NveSwiftUIComponentRegistry([NveTogglePaintComponent()]))
        controller.store.sync()
        let cg = try XCTUnwrap(nveRenderScene(controller.store, width: 180, height: 40))

        // Visual child wins (blue)
        let deferred = nvePixelAt(cg, x: 30, y: 20)
        XCTAssertGreaterThan(deferred.2, 180)
        XCTAssertLessThan(deferred.0, 40)

        // display:none child ignored -> red toggle track painted
        let nonePx = nvePixelAt(cg, x: 72, y: 20)
        XCTAssertGreaterThan(nonePx.0, 180)
        XCTAssertLessThan(nonePx.2, 60)

        // InputKind.hidden child ignored -> red toggle track painted
        let hiddenPx = nvePixelAt(cg, x: 132, y: 20)
        XCTAssertGreaterThan(hiddenPx.0, 180)
        XCTAssertLessThan(hiddenPx.2, 60)
    }

    @MainActor
    func testToggleDisabledAttenuatesTrackAndThumbAlpha() throws {
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 120, height: 40))
        let enabledOn = d.addNode(parent: root, rect: CGRect(x: 4, y: 4, width: 52, height: 32))
        let disabledOn = d.addNode(parent: root, rect: CGRect(x: 64, y: 4, width: 52, height: 32))
        d.setChildren(root, [enabledOn, disabledOn])
        d.edit(NveToggleTables.Toggle.key, words: NveToggleTables.Toggle.words, sparse: true, defaults: NveToggleTables.Toggle.defaults, enabledOn, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveToggleTables.Toggle.checked, 1)
            NveSwiftUISceneDouble.put(&$0, NveToggleTables.Toggle.tint, Rgba.pack(30, 210, 80))
        }
        d.edit(NveToggleTables.Toggle.key, words: NveToggleTables.Toggle.words, sparse: true, defaults: NveToggleTables.Toggle.defaults, disabledOn, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveToggleTables.Toggle.checked, 1)
            NveSwiftUISceneDouble.put(&$0, NveToggleTables.Toggle.disabled, 1)
            NveSwiftUISceneDouble.put(&$0, NveToggleTables.Toggle.tint, Rgba.pack(30, 210, 80))
        }

        let controller = try d.makeController(surfaceId: 103, components: NveSwiftUIComponentRegistry([NveTogglePaintComponent()]))
        controller.store.sync()
        let cg = try XCTUnwrap(nveRenderScene(controller.store, width: 120, height: 40))

        XCTAssertGreaterThan(nvePixelAt(cg, x: 16, y: 20).3, 240)
        let disTrack = nvePixelAt(cg, x: 76, y: 20)
        XCTAssertGreaterThan(disTrack.3, 80)
        XCTAssertLessThan(disTrack.3, 160)
        let disThumb = nvePixelAt(cg, x: 102, y: 20)
        XCTAssertLessThan(disThumb.3, 240)
    }
}
