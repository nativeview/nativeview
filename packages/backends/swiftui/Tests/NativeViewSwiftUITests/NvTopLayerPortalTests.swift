import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import SwiftUI
import XCTest
@testable import NativeViewSwiftUI

private let modalFlags = UInt16(NV_OVERLAY_FLAG_MODAL | NV_OVERLAY_FLAG_BACKDROP_SCRIM | NV_OVERLAY_FLAG_LIGHT_DISMISS)
private let mockControlKey = Key64.of("nv.test.overlay_control")

private final class MockOverlayControlComponent: NvSwiftUIOverlayComponent, @unchecked Sendable {
    var tableKey: Key64 { mockControlKey }

    func makeDescriptor(
        tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int,
        nodeId: NodeId, borderBox: CGRect, visibleClip: CGRect?, opacity: Double
    ) -> NvAnyOverlayDescriptor? {
        let label = table.str(rowIndex, try! FieldSpec(word: 0, kind: .str)).flatMap { tables.scene.text($0) } ?? ""
        return NvAnyOverlayDescriptor(
            id: nodeId, tableKey: tableKey, frame: borderBox, visibleClip: visibleClip, opacity: opacity, payload: label
        )
    }

    func accessibilityInfo(
        tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int
    ) -> NvOverlayAccessibilityInfo? {
        let label = table.str(rowIndex, try! FieldSpec(word: 0, kind: .str)).flatMap { tables.scene.text($0) } ?? ""
        return NvOverlayAccessibilityInfo(role: .textField, label: label, value: label, isSecure: false)
    }

    @MainActor
    func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        AnyView(EmptyView())
    }
}

private func keyOf(_ event: NativeViewSwiftUI.NvEvent?) -> String? {
    if case let .key(key, _, _, _, _)? = event?.payload { return key }
    return nil
}

/// RGBA of `image` at `(x, y)` (top-left origin).
private func rgba(_ image: CGImage, _ x: Int, _ y: Int) -> [UInt8] {
    var px = [UInt8](repeating: 0, count: 4)
    let ctx = CGContext(
        data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue)!
    ctx.draw(image, in: CGRect(x: -CGFloat(x), y: -CGFloat(image.height - 1 - y),
                               width: CGFloat(image.width), height: CGFloat(image.height)))
    return px
}

final class NvTopLayerPortalTests: XCTestCase {
    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    private func makeSceneWithOverlay(flags: UInt16, layer: UInt8, backdropColor: UInt32 = 0x8C2A_170F) -> (
        controller: NvSurfaceController,
        bgInput: NodeId,
        bgScroll: NodeId,
        overlay: NodeId,
        overlayInput: NodeId,
        overlayScroll: NodeId
    ) {
        var b = SceneBuilder()
        let root = b.node(rect: CGRect(x: 0, y: 0, width: 400, height: 300))
        let bgScroll = b.node(parent: root, rect: CGRect(x: 0, y: 0, width: 400, height: 300))
        b.sparse(NvTables.Scroll.key, words: NvTables.Scroll.words, defaults: NvTables.Scroll.defaults, bgScroll)
        let clippedCard = b.node(parent: bgScroll, rect: CGRect(x: 10, y: 10, width: 100, height: 50))
        let bgInput = b.node(parent: clippedCard, rect: CGRect(x: 12, y: 12, width: 80, height: 30))
        let bgVal = b.str("bg")
        let strField = try! FieldSpec(word: 0, kind: .str)
        b.sparse(mockControlKey, words: 2, defaults: [0, 0], bgInput, primary: true) {
            SceneBuilder.put(&$0, strField, bgVal)
        }
        let overlay = b.node(parent: clippedCard, rect: CGRect(x: 10, y: 10, width: 200, height: 120))
        b.sparse(NvTables.Overlay.key, words: NvTables.Overlay.words, defaults: NvTables.Overlay.defaults, overlay) {
            SceneBuilder.put(&$0, NvTables.Overlay.options, NvOverlayFlags.open)
        }
        let overlayScroll = b.node(parent: overlay, rect: CGRect(x: 10, y: 10, width: 200, height: 120))
        b.sparse(NvTables.Scroll.key, words: NvTables.Scroll.words, defaults: NvTables.Scroll.defaults, overlayScroll)
        let overlayInput = b.node(parent: overlayScroll, rect: CGRect(x: 20, y: 20, width: 160, height: 30))
        let ovVal = b.str("dialog-input")
        b.sparse(mockControlKey, words: 2, defaults: [0, 0], overlayInput, primary: true) {
            SceneBuilder.put(&$0, strField, ovVal)
        }
        b.setChildren(root, [bgScroll])
        b.setChildren(bgScroll, [clippedCard])
        b.setChildren(clippedCard, [bgInput, overlay])
        b.setChildren(overlay, [overlayScroll])
        b.setChildren(overlayScroll, [overlayInput])
        b.addOverlay(overlay, rect: CGRect(x: 100, y: 80, width: 200, height: 120), flags: flags, layer: layer,
                     backdropColor: backdropColor)
        b.focusable = [bgInput.raw, overlayInput.raw]
        MockRuntime.shared.scene = b
        let registry = NvSwiftUIComponentRegistry(overlays: [MockOverlayControlComponent()])
        let controller = try! NvSurfaceController(
            getInterface: nil, runtimeApi: MockRuntime.api, textMeasurer: nil, components: registry
        )
        controller.store.sync()
        return (controller, bgInput, bgScroll, overlay, overlayInput, overlayScroll)
    }

    func testModalOverlayMakesBackgroundInertAndPressesOnTheSharedPolicy() {
        let env = makeSceneWithOverlay(flags: modalFlags, layer: 2)
        let store = env.controller.store

        // 1. The modal makes the background inert: none of its overlays / a11y elements are mounted.
        let layered = store.layeredSceneOverlays(includeOverlays: true, includeSelectableText: true)
        XCTAssertTrue(layered.hasModalOverlay)
        XCTAssertTrue(layered.capturesHits)
        XCTAssertEqual(layered.overlayCount, 1)
        XCTAssertTrue(layered.backgroundOverlays.isEmpty)
        XCTAssertTrue(layered.backgroundAccessibility.isEmpty)
        XCTAssertEqual(layered.topLayerOverlays.map(\.id), [env.overlayInput])
        XCTAssertEqual(layered.topLayerSkip.overlays, [env.overlayInput])
        XCTAssertFalse(layered.topLayerAccessibilityLayer.contains { $0.id == env.overlayInput },
                       "the native overlay exposes its own accessibility element")
        // Overlay control frame is translated by `(ov.x - base.x, ov.y - base.y) = (90, 70)`.
        XCTAssertEqual(layered.topLayerOverlays.first?.frame.origin.x ?? -1, 110, accuracy: 0.5)
        XCTAssertEqual(layered.topLayerOverlays.first?.frame.origin.y ?? -1, 90, accuracy: 0.5)

        // 2. Scroll outside modal is blocked; scroll inside modal targets overlayScroll.
        XCTAssertNil(store.scrollTarget(at: CGPoint(x: 15, y: 15)))
        XCTAssertEqual(store.scrollTarget(at: CGPoint(x: 150, y: 120)), env.overlayScroll)

        // 3. Pointer DOWN outside a light-dismiss modal closes it and swallows the press; inside
        //    is a normal press.
        XCTAssertEqual(store.topLayerPress(at: CGPoint(x: 15, y: 15)),
                       TopLayerPress(outcome: .lightDismiss, target: env.overlay, modalBarrier: true))
        XCTAssertEqual(store.topLayerPress(at: CGPoint(x: 150, y: 120)), .inside)
        //    An unknown hit (the runtime cannot answer) skips the policy: nothing closes.
        MockRuntime.shared.paintedHitStatus = Int32(bitPattern: NV_RUNTIME_BUSY.rawValue)
        XCTAssertEqual(store.topLayerPress(at: CGPoint(x: 15, y: 15)), .none)
        MockRuntime.shared.paintedHitStatus = 0

        // 4. The layered sets are built once per frame and reused by every body evaluation.
        XCTAssertEqual(store.layeredCache?.key.frame, 1)
        XCTAssertEqual(store.layeredSceneOverlays(includeOverlays: true, includeSelectableText: true), layered)
        XCTAssertNotEqual(store.layeredSceneOverlays(includeOverlays: false, includeSelectableText: false), layered,
                          "other options rebuild")
        XCTAssertEqual(store.layeredCache?.key.includeOverlays, false)
    }

    func testCloseKeysAreForwardedAsDownAndUpToTheFocusedNodeAndNeverCloseInTheHost() {
        let esc = CloseRequestKey.escape
        var mark = 0
        let sent = { Array(MockRuntime.shared.dispatched.dropFirst(mark).joined()) }
        // Without CLOSE_ON_ESCAPE the modal swallows the close request: forwarded, not consumed.
        let env = makeSceneWithOverlay(flags: modalFlags, layer: 2)
        XCTAssertFalse(env.controller.forwardCloseKey(esc, down: true))
        XCTAssertFalse(env.controller.forwardCloseKey(esc, down: false))
        XCTAssertEqual(sent().suffix(2).map(\.kind), [.keyDown, .keyUp])
        XCTAssertEqual(sent().suffix(2).map(\.nodeId), [NodeId.root.raw, NodeId.root.raw], "nothing focused: the root")

        // An escapable overlay owns it: the press is consumed, DOWN to UP; the runtime sends
        // `close` ([INV:close-request-single-path]).
        let escEnv = makeSceneWithOverlay(flags: modalFlags | UInt16(NV_OVERLAY_FLAG_CLOSE_ON_ESCAPE), layer: 2)
        XCTAssertEqual(escEnv.controller.store.closeRequestTarget, escEnv.overlay)
        mark = MockRuntime.shared.dispatched.count
        XCTAssertTrue(escEnv.controller.forwardCloseKeyPress(CloseRequestKey.goBack))
        XCTAssertEqual(sent().map(\.kind), [.keyDown, .keyUp])
        XCTAssertEqual(sent().map(keyOf), [CloseRequestKey.goBack, CloseRequestKey.goBack])
        XCTAssertFalse(sent().contains { $0.name == "close" })

        // A focused control (its native input reported `focus`) gets the keys first; repeats keep
        // the first DOWN's answer and are flagged; a lone UP is never consumed.
        let input = escEnv.overlayInput.raw
        escEnv.controller.dispatchEvent(NvEvent(surfaceId: escEnv.controller.surfaceId, nodeId: input,
                                                 timestampUs: NvEvent.nowUs(), kind: .focus))
        XCTAssertEqual(escEnv.controller.focusedNodeId, input)
        mark = MockRuntime.shared.dispatched.count
        XCTAssertTrue(escEnv.controller.forwardCloseKey(esc, down: true))
        XCTAssertTrue(escEnv.controller.forwardCloseKey(esc, down: true, repeat: true))
        XCTAssertTrue(escEnv.controller.forwardCloseKey(esc, down: false))
        XCTAssertFalse(escEnv.controller.forwardCloseKey(esc, down: false), "a lone UP")
        XCTAssertEqual(sent().map(\.nodeId), Array(repeating: input, count: 3), "the lone UP is dropped")
        if case let .key(_, _, modifiers, _, _) = sent()[1].payload {
            XCTAssertNotEqual(UInt32(modifiers) & EventFlags.modRepeat.rawValue, 0, "auto-repeat flagged")
        } else {
            XCTFail("repeat is a key event")
        }
        escEnv.controller.dispatchEvent(NvEvent(surfaceId: escEnv.controller.surfaceId, nodeId: input,
                                                 timestampUs: NvEvent.nowUs(), kind: .blur))
        XCTAssertEqual(escEnv.controller.focusedNodeId, 0, "blur clears focus")

        // A focused node that stops being focusable without a `blur` (removed, hidden, disabled,
        // closed) is dropped on the next frame: close keys go to the root, never a stale target.
        escEnv.controller.dispatchEvent(NvEvent(surfaceId: escEnv.controller.surfaceId, nodeId: input,
                                                 timestampUs: NvEvent.nowUs(), kind: .focus))
        XCTAssertEqual(escEnv.controller.focusedNodeId, input)
        MockRuntime.shared.scene.focusable.remove(input)
        MockRuntime.shared.frameId += 1
        escEnv.controller.pump()
        XCTAssertEqual(escEnv.controller.focusedNodeId, 0, "the focusable fact dropped the stale target")
        mark = MockRuntime.shared.dispatched.count
        XCTAssertTrue(escEnv.controller.forwardCloseKeyPress(CloseRequestKey.escape))
        XCTAssertEqual(sent().map(\.nodeId), [NodeId.root.raw, NodeId.root.raw])

        // Only close-request keys are consumed, even while an overlay owns the request (tvOS
        // Menu forwards `GoBack`; a legacy `Back` is no close request).
        XCTAssertFalse(escEnv.controller.forwardCloseKey("Back", down: true))
        XCTAssertFalse(escEnv.controller.forwardCloseKey("Enter", down: true))
        XCTAssertEqual(keyOf(MockRuntime.shared.dispatched.last?.first), "Enter", "still forwarded")
    }

    @MainActor
    func testScrimPaintsTheItemBackdropColor() throws {
        // Opaque blue scrim: rgba(0, 0, 255, 255) packed r | g<<8 | b<<16 | a<<24.
        let env = makeSceneWithOverlay(flags: modalFlags, layer: 2, backdropColor: 0xFFFF_0000)
        let store = env.controller.store
        let canvas = Canvas { ctx, size in NvSceneRenderer.drawTopLayers(store: store, into: &ctx, viewportSize: size) }
            .frame(width: 400, height: 300)
        let renderer = ImageRenderer(content: canvas)
        renderer.scale = 1
        let cg = try XCTUnwrap(renderer.cgImage)
        XCTAssertEqual(rgba(cg, 20, 280), [0, 0, 255, 255], "backdrop outside the modal")

        let none = makeSceneWithOverlay(flags: UInt16(NV_OVERLAY_FLAG_MODAL), layer: 2, backdropColor: 0xFFFF_0000)
        let noScrim = ImageRenderer(content: Canvas { ctx, size in
            NvSceneRenderer.drawTopLayers(store: none.controller.store, into: &ctx, viewportSize: size)
        }.frame(width: 400, height: 300))
        noScrim.scale = 1
        XCTAssertEqual(rgba(try XCTUnwrap(noScrim.cgImage), 20, 280)[3], 0, "no BACKDROP_SCRIM, no scrim")
    }

    func testAlertModalBlocksWithoutLightDismissAndManualToastPassesThrough() {
        // Alert dialog: MODAL | BACKDROP_SCRIM (no LIGHT_DISMISS).
        let alertFlags = UInt16(NV_OVERLAY_FLAG_MODAL | NV_OVERLAY_FLAG_BACKDROP_SCRIM)
        let alertEnv = makeSceneWithOverlay(flags: alertFlags, layer: 2)
        XCTAssertEqual(alertEnv.controller.store.topLayerPress(at: CGPoint(x: 5, y: 5)),
                       TopLayerPress(outcome: .blockedByModal, target: nil, modalBarrier: true))
        XCTAssertNil(alertEnv.controller.store.scrollTarget(at: CGPoint(x: 5, y: 5)))
        XCTAssertNil(alertEnv.controller.store.closeRequestTarget)

        // MANUAL toast: flags == 0 -> background overlays/scroll remain active, outside press passes through, Escape ignores.
        let toastEnv = makeSceneWithOverlay(flags: 0, layer: 3)
        let toastLayered = toastEnv.controller.store.layeredSceneOverlays(includeOverlays: true, includeSelectableText: false)
        XCTAssertFalse(toastLayered.hasModalOverlay)
        XCTAssertFalse(toastLayered.capturesHits, "a MANUAL toast never takes pointer input outside itself")
        XCTAssertEqual(toastLayered.backgroundOverlays.map(\.id), [toastEnv.bgInput])
        XCTAssertEqual(toastLayered.topLayerOverlays.map(\.id), [toastEnv.overlayInput])
        XCTAssertEqual(toastEnv.controller.store.topLayerPress(at: CGPoint(x: 5, y: 5)), .none)
        XCTAssertEqual(toastEnv.controller.store.scrollTarget(at: CGPoint(x: 15, y: 15)), toastEnv.bgScroll)
        XCTAssertFalse(toastEnv.controller.forwardCloseKey(CloseRequestKey.escape, down: true))
    }

    @MainActor
    func testRequestComponentRepaintPreservesLayeredCacheAndComponentRevision() {
        let env = makeSceneWithOverlay(flags: 0, layer: 1)
        let store = env.controller.store
        _ = store.layeredSceneOverlays(includeOverlays: false, includeSelectableText: false)
        XCTAssertNotNil(store.layeredCache)
        let compBefore = store.componentRevision
        let paintBefore = store.paintRevision
        store.requestComponentRepaint()
        let deadline = Date().addingTimeInterval(1.0)
        while store.paintRevision == paintBefore && Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
        }
        XCTAssertEqual(store.paintRevision, paintBefore + 1)
        XCTAssertEqual(store.componentRevision, compBefore)
        XCTAssertNotNil(store.layeredCache, "paint-only repaint wake must preserve layeredCache")
    }

    func testTabTraversalHonorsNoWrapBlurOnExitAndModalTrap() {
        let env = makeSceneWithOverlay(flags: 0, layer: 1)
        let ctrl = env.controller
        let n1 = env.bgInput.raw
        let n2 = env.overlayInput.raw

        // Step 1: Tab advances focus from 0 -> n1 with default NO_WRAP | SCROLL_INTO_VIEW.
        MockRuntime.shared.focusTraverseHandler = { cur, dir, flags in
            XCTAssertEqual(flags, UInt32(NV_FOCUS_TRAVERSE_NO_WRAP | NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW))
            if cur == 0, dir == UInt8(NV_FOCUS_DIR_NEXT) { return (n1, 0) }
            if cur == n1, dir == UInt8(NV_FOCUS_DIR_NEXT) { return (n2, 0) }
            return (0, 0)
        }
        XCTAssertTrue(ctrl.handleTabKey(reverse: false))
        XCTAssertEqual(ctrl.focusedNodeId, n1)
        XCTAssertTrue(ctrl.handleTabKey(reverse: false))
        XCTAssertEqual(ctrl.focusedNodeId, n2)

        // Step 2: Reaching boundary outside modal returns false, blurs n2, and clears focusedNodeId.
        let mark = MockRuntime.shared.dispatched.count
        XCTAssertFalse(ctrl.handleTabKey(reverse: false))
        XCTAssertEqual(ctrl.focusedNodeId, 0)
        let exitEvents = MockRuntime.shared.dispatched[mark...].flatMap { $0 }
        XCTAssertEqual(exitEvents.map(\.kind), [.blur])
        XCTAssertEqual(exitEvents.map(\.nodeId), [n2])

        // Step 3: Inside a modal with no focusables (target == 0, TRAPPED), Tab is consumed.
        MockRuntime.shared.focusTraverseHandler = { _, _, _ in
            (0, UInt32(NV_FOCUS_TRAVERSE_OUT_TRAPPED))
        }
        XCTAssertTrue(ctrl.handleTabKey(reverse: false))
    }
}
