import CNveAbi
import CoreGraphics
import Foundation
import NveHost
import NveHostAbi
import XCTest
@testable import NveSwiftUI

final class NveTopLayerPortalTests: XCTestCase {
    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    private func makeSceneWithOverlay(flags: UInt16, layer: UInt8) -> (
        controller: NveSurfaceController,
        bgInput: NodeId,
        bgScroll: NodeId,
        overlay: NodeId,
        overlayInput: NodeId,
        overlayScroll: NodeId
    ) {
        var b = SceneBuilder()
        let root = b.node(rect: CGRect(x: 0, y: 0, width: 400, height: 300))
        let bgScroll = b.node(parent: root, rect: CGRect(x: 0, y: 0, width: 400, height: 300))
        b.sparse(NveTables.Scroll.key, words: NveTables.Scroll.words, defaults: NveTables.Scroll.defaults, bgScroll)
        let clippedCard = b.node(parent: bgScroll, rect: CGRect(x: 10, y: 10, width: 100, height: 50))
        let bgInput = b.node(parent: clippedCard, rect: CGRect(x: 12, y: 12, width: 80, height: 30))
        let bgVal = b.str("bg")
        b.sparse(NveTables.TextInput.key, words: NveTables.TextInput.words, defaults: NveTables.TextInput.defaults, bgInput) {
            SceneBuilder.put(&$0, NveTables.TextInput.value, bgVal)
        }
        let overlay = b.node(parent: clippedCard, rect: CGRect(x: 10, y: 10, width: 200, height: 120))
        b.sparse(NveTables.Overlay.key, words: NveTables.Overlay.words, defaults: NveTables.Overlay.defaults, overlay) {
            SceneBuilder.put(&$0, NveTables.Overlay.options, NveOverlayFlags.open)
        }
        let overlayScroll = b.node(parent: overlay, rect: CGRect(x: 10, y: 10, width: 200, height: 120))
        b.sparse(NveTables.Scroll.key, words: NveTables.Scroll.words, defaults: NveTables.Scroll.defaults, overlayScroll)
        let overlayInput = b.node(parent: overlayScroll, rect: CGRect(x: 20, y: 20, width: 160, height: 30))
        let ovVal = b.str("dialog-input")
        b.sparse(NveTables.TextInput.key, words: NveTables.TextInput.words, defaults: NveTables.TextInput.defaults, overlayInput) {
            SceneBuilder.put(&$0, NveTables.TextInput.value, ovVal)
        }
        b.setChildren(root, [bgScroll])
        b.setChildren(bgScroll, [clippedCard])
        b.setChildren(clippedCard, [bgInput, overlay])
        b.setChildren(overlay, [overlayScroll])
        b.setChildren(overlayScroll, [overlayInput])
        b.addOverlay(overlay, rect: CGRect(x: 100, y: 80, width: 200, height: 120), flags: flags, layer: layer)
        MockRuntime.shared.scene = b
        let controller = try! NveSurfaceController(getInterface: nil, runtimeApi: MockRuntime.api, textMeasurer: nil)
        controller.store.sync()
        return (controller, bgInput, bgScroll, overlay, overlayInput, overlayScroll)
    }

    func testModalOverlaySuppressesBackgroundInputsA11yScrollAndHandlesEscape() {
        let modalFlags = UInt16(NVE_OVERLAY_FLAG_MODAL | NVE_OVERLAY_FLAG_BACKDROP_SCRIM | NVE_OVERLAY_FLAG_LIGHT_DISMISS)
        let env = makeSceneWithOverlay(flags: modalFlags, layer: 2)
        let store = env.controller.store

        // 1. Background `paintOrderedChildren` omits the overlay node; modal suppresses background inputs/a11y.
        let layered = store.layeredSceneOverlays(includeTextInputs: true, includeSelectableText: true)
        XCTAssertTrue(layered.hasModalOverlay)
        XCTAssertEqual(layered.overlays.count, 1)
        XCTAssertTrue(layered.backgroundInputs.isEmpty)
        XCTAssertTrue(layered.backgroundAccessibility.isEmpty)
        XCTAssertEqual(layered.topLayerInputs.map(\.id), [env.overlayInput])
        // Overlay input frame is translated by `(ov.x - base.x, ov.y - base.y) = (90, 70)`.
        XCTAssertEqual(layered.topLayerInputs.first?.frame.origin.x ?? -1, 110, accuracy: 0.5)
        XCTAssertEqual(layered.topLayerInputs.first?.frame.origin.y ?? -1, 90, accuracy: 0.5)

        // 2. Scroll outside modal is blocked; scroll inside modal targets overlayScroll.
        XCTAssertNil(store.scrollTarget(at: CGPoint(x: 15, y: 15)))
        XCTAssertEqual(store.scrollTarget(at: CGPoint(x: 150, y: 120)), env.overlayScroll)

        // 3. Outside press triggers light-dismiss; inside press passes through.
        XCTAssertEqual(store.evaluateTopLayerPress(at: CGPoint(x: 15, y: 15)), .dismiss(env.overlay))
        XCTAssertEqual(store.evaluateTopLayerPress(at: CGPoint(x: 150, y: 120)), .passThrough)

        // 4. Escape dispatches custom `"close"` event targeted at the modal overlay.
        XCTAssertTrue(env.controller.handleEscapeKey())
        let closed = MockRuntime.shared.dispatched.last?.first
        XCTAssertEqual(closed?.kind, .custom)
        XCTAssertEqual(closed?.name, "close")
        XCTAssertEqual(closed?.nodeId, env.overlay.raw)
    }

    func testAlertModalBlocksWithoutLightDismissAndManualToastPassesThrough() {
        // Alert dialog: MODAL | BACKDROP_SCRIM (no LIGHT_DISMISS).
        let alertFlags = UInt16(NVE_OVERLAY_FLAG_MODAL | NVE_OVERLAY_FLAG_BACKDROP_SCRIM)
        let alertEnv = makeSceneWithOverlay(flags: alertFlags, layer: 2)
        XCTAssertEqual(alertEnv.controller.store.evaluateTopLayerPress(at: CGPoint(x: 5, y: 5)), .blockedByModal)
        XCTAssertNil(alertEnv.controller.store.scrollTarget(at: CGPoint(x: 5, y: 5)))
        XCTAssertEqual(alertEnv.controller.store.topmostDismissibleOverlayId, alertEnv.overlay)

        // MANUAL toast: flags == 0 -> background inputs/scroll remain active, outside press passes through, Escape ignores.
        let toastEnv = makeSceneWithOverlay(flags: 0, layer: 3)
        let toastLayered = toastEnv.controller.store.layeredSceneOverlays(includeTextInputs: true, includeSelectableText: false)
        XCTAssertFalse(toastLayered.hasModalOverlay)
        XCTAssertEqual(toastLayered.backgroundInputs.map(\.id), [toastEnv.bgInput])
        XCTAssertEqual(toastLayered.topLayerInputs.map(\.id), [toastEnv.overlayInput])
        XCTAssertEqual(toastEnv.controller.store.evaluateTopLayerPress(at: CGPoint(x: 5, y: 5)), .passThrough)
        XCTAssertEqual(toastEnv.controller.store.scrollTarget(at: CGPoint(x: 15, y: 15)), toastEnv.bgScroll)
        XCTAssertFalse(toastEnv.controller.handleEscapeKey())
    }
}
