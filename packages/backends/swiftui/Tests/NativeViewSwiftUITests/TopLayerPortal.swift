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

        // 2. Wheel-like scroll outside the modal is blocked; inside it targets overlayScroll.
        XCTAssertNil(store.scrollTarget(at: CGPoint(x: 15, y: 15)))
        XCTAssertEqual(store.scrollTarget(at: CGPoint(x: 150, y: 120)), env.overlayScroll)

        // 3. The layered sets are built once per frame and reused by every body evaluation.
        XCTAssertEqual(store.layeredCache?.key.frame, 1)
        XCTAssertEqual(store.layeredSceneOverlays(includeOverlays: true, includeSelectableText: true), layered)
        XCTAssertNotEqual(store.layeredSceneOverlays(includeOverlays: false, includeSelectableText: false), layered,
                          "other options rebuild")
        XCTAssertEqual(store.layeredCache?.key.includeOverlays, false)
    }

    /// A light-dismiss native popover anchored to a node in a scroll container (offset `(0, 16)`),
    /// holding one mounted control.
    private func makeNativePopoverScene() throws -> (controller: NvSurfaceController, panel: NodeId, control: NodeId) {
        let flags = UInt16(NV_OVERLAY_FLAG_NATIVE | NV_OVERLAY_FLAG_LIGHT_DISMISS)
        var b = SceneBuilder()
        let root = b.node(rect: CGRect(x: 0, y: 0, width: 400, height: 300))
        let scroll = b.node(parent: root, rect: CGRect(x: 0, y: 0, width: 400, height: 300))
        b.sparse(NvTables.Scroll.key, words: NvTables.Scroll.words, defaults: NvTables.Scroll.defaults, scroll)
        let anchor = b.node(parent: scroll, rect: CGRect(x: 300, y: 40, width: 60, height: 24))
        let panel = b.node(parent: scroll, rect: CGRect(x: 0, y: 0, width: 200, height: 120))
        b.sparse(NvTables.Overlay.key, words: NvTables.Overlay.words, defaults: NvTables.Overlay.defaults, panel) {
            SceneBuilder.put(&$0, NvTables.Overlay.options, NvOverlayFlags.open)
        }
        let control = b.node(parent: panel, rect: CGRect(x: 10, y: 10, width: 120, height: 30))
        let label = b.str("segmented")
        b.sparse(mockControlKey, words: 2, defaults: [0, 0], control, primary: true) {
            SceneBuilder.put(&$0, try! FieldSpec(word: 0, kind: .str), label)
        }
        b.setChildren(root, [scroll])
        b.setChildren(scroll, [anchor, panel])
        b.setChildren(panel, [control])
        b.addOverlay(panel, rect: CGRect(x: 160, y: 72, width: 200, height: 120), flags: flags,
                     layer: UInt8(nvOverlayLayerPopover), anchor: anchor)
        MockRuntime.shared.scene = b
        MockRuntime.shared.scroll[scroll.raw] = (0, 16)
        let controller = try NvSurfaceController(
            getInterface: nil, runtimeApi: MockRuntime.api, textMeasurer: nil,
            components: NvSwiftUIComponentRegistry(overlays: [MockOverlayControlComponent()]))
        controller.store.sync()
        return (controller, panel, control)
    }

    func testNativePopoverLeavesTheTopLayerCanvasForAnOsPopoverHostingItsSubtree() throws {
        let (controller, panel, control) = try makeNativePopoverScene()
        let layered = controller.store.layeredSceneOverlays(includeOverlays: true, includeSelectableText: true)

        guard NvNativePopoverSupport.isAvailable else {
            XCTAssertTrue(layered.nativePopovers.isEmpty, "no OS presenter: the top-layer canvas paints it")
            return
        }
        // The OS popover owns it: not in the top-layer canvas, its hit capture or its sets.
        XCTAssertEqual(layered.nativePopoverIds, [panel])
        XCTAssertFalse(layered.capturesHits, "light dismiss of an OS popover is the OS's")
        XCTAssertTrue(layered.topLayerOverlays.isEmpty)
        XCTAssertTrue(layered.topLayerAccessibility.isEmpty)
        let item = try XCTUnwrap(layered.nativePopovers.first)
        XCTAssertEqual(item.frame, CGRect(x: 160, y: 72, width: 200, height: 120))
        XCTAssertEqual(item.lightDismiss, true)
        // The anchor's visual box: layout box moved by its scroll ancestor.
        XCTAssertEqual(item.anchorRect, CGRect(x: 300, y: 24, width: 60, height: 24))
        XCTAssertEqual(item.sourceRect, item.anchorRect)
        // Its subtree's native control, in surface coordinates (shifted like the hoisted overlay).
        XCTAssertEqual(item.overlays.map(\.id), [control])
        XCTAssertEqual(item.overlays.first?.frame, CGRect(x: 170, y: 82, width: 120, height: 30))
        XCTAssertEqual(item.skip.overlays, [control])

        // An OS dismiss closes it through the same non-bubbling `close` as a light dismiss.
        MockRuntime.shared.dispatched.removeAll()
        XCTAssertTrue(controller.dispatchClose([panel]))
        let sent = MockRuntime.shared.dispatched.flatMap { $0 }
        XCTAssertEqual(sent.map(\.kind), [.custom])
        XCTAssertEqual(sent.first?.nodeId, panel.raw)
        XCTAssertEqual(sent.first?.name, "close")
    }

    #if os(macOS)
    @MainActor
    func testOsPopoverPresentsOnceItsAnchorJoinsAVisibleWindowAndReportsAnOsDismissOnce() throws {
        let (controller, panel, _) = try makeNativePopoverScene()
        _ = NSApplication.shared
        let item = try XCTUnwrap(controller.store.layeredSceneOverlays().nativePopovers.first)
        let portal = NvNativePopoverPortal(controller: controller, id: panel)
        portal.popover.animates = false
        portal.update(item)
        XCTAssertFalse(portal.isPresented, "no window yet")
        XCTAssertTrue(portal.isPending)

        let window = NSWindow(contentRect: NSRect(x: -10000, y: -10000, width: 400, height: 300),
                              styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSView(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
        window.orderFront(nil)
        portal.anchor.frame = item.sourceRect
        window.contentView?.addSubview(portal.anchor)  // no further update: the window attach presents it
        func spin(until done: () -> Bool) {
            let deadline = Date().addingTimeInterval(2)
            while !done() && Date() < deadline { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
        }
        spin { portal.isPresented }
        XCTAssertTrue(portal.isPresented)
        XCTAssertEqual(portal.popover.contentSize, item.frame.size)
        XCTAssertEqual(portal.popover.behavior, .transient)

        MockRuntime.shared.dispatched.removeAll()
        portal.popover.close()  // what light dismiss / Escape end in
        spin { !MockRuntime.shared.dispatched.isEmpty }
        let sent = MockRuntime.shared.dispatched.flatMap { $0 }
        XCTAssertEqual(sent.map(\.name), ["close"])
        XCTAssertFalse(portal.isPending, "an OS-dismissed popover waits for Rust, never re-presents")
        portal.update(item)
        XCTAssertFalse(portal.isPresented)

        portal.closeFromRust()
        XCTAssertEqual(MockRuntime.shared.dispatched.flatMap { $0 }.count, 1, "a Rust close reports nothing")
        window.orderOut(nil)
    }
    #endif

    /// A modifier table (attached, never primary: `nv.context_menu`) is realized by its overlay
    /// component like a primary one, and a node's primary table wins over an attached one.
    func testOverlayComponentsRealizeAttachedModifierTables() throws {
        let attachedKey = Key64.of("nv.test.attached_modifier")
        final class Attached: NvSwiftUIOverlayComponent, @unchecked Sendable {
            let key: Key64
            init(_ key: Key64) { self.key = key }
            var tableKey: Key64 { key }
            func makeDescriptor(
                tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int,
                nodeId: NodeId, borderBox: CGRect, visibleClip: CGRect?, opacity: Double
            ) -> NvAnyOverlayDescriptor? {
                NvAnyOverlayDescriptor(id: nodeId, tableKey: key, frame: borderBox, visibleClip: visibleClip, opacity: opacity, payload: "attached")
            }
            @MainActor func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView { AnyView(EmptyView()) }
        }
        var b = SceneBuilder()
        let root = b.node(rect: CGRect(x: 0, y: 0, width: 300, height: 200))
        let card = b.node(parent: root, rect: CGRect(x: 10, y: 10, width: 200, height: 80))
        b.sparse(attachedKey, words: 1, defaults: [0], card)  // attached only: primary stays none
        let both = b.node(parent: root, rect: CGRect(x: 10, y: 100, width: 100, height: 30))
        b.sparse(attachedKey, words: 1, defaults: [0], both)
        b.sparse(mockControlKey, words: 2, defaults: [0, 0], both, primary: true)
        b.setChildren(root, [card, both])
        MockRuntime.shared.scene = b
        let controller = try NvSurfaceController(
            getInterface: nil, runtimeApi: MockRuntime.api, textMeasurer: nil,
            components: NvSwiftUIComponentRegistry(overlays: [Attached(attachedKey), MockOverlayControlComponent()]))
        controller.store.sync()
        let byId = Dictionary(uniqueKeysWithValues: controller.store.layeredSceneOverlays().backgroundOverlays.map { ($0.id, $0.tableKey) })
        XCTAssertEqual(byId[card], attachedKey, "the attached modifier table mounts its overlay")
        XCTAssertEqual(byId[both], mockControlKey, "the primary table wins")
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
        XCTAssertNil(alertEnv.controller.store.closeRequestTarget)

        // MANUAL toast: flags == 0 -> background overlays/scroll remain active, outside press passes through, Escape ignores.
        let toastEnv = makeSceneWithOverlay(flags: 0, layer: 3)
        let toastLayered = toastEnv.controller.store.layeredSceneOverlays(includeOverlays: true, includeSelectableText: false)
        XCTAssertFalse(toastLayered.hasModalOverlay)
        XCTAssertFalse(toastLayered.capturesHits, "a MANUAL toast never takes pointer input outside itself")
        XCTAssertEqual(toastLayered.backgroundOverlays.map(\.id), [toastEnv.bgInput])
        XCTAssertEqual(toastLayered.topLayerOverlays.map(\.id), [toastEnv.overlayInput])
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

    func testPrimaryPressFocusesNonTextControlAndModalOpenTrapAndCloseRestoresOpener() {
        // Scene with background button (non-text focusable), keep-focus toolbar, and a modal overlay.
        var b = SceneBuilder()
        let root = b.node(rect: CGRect(x: 0, y: 0, width: 400, height: 300))
        let opener = b.node(parent: root, rect: CGRect(x: 10, y: 10, width: 80, height: 30))
        let openerChild = b.node(parent: opener, rect: CGRect(x: 12, y: 12, width: 40, height: 20))
        let keepFocus = b.node(parent: root, rect: CGRect(x: 100, y: 10, width: 60, height: 30))
        b.sparse(NvTables.Interaction.key, words: NvTables.Interaction.words, defaults: NvTables.Interaction.defaults, keepFocus) {
            SceneBuilder.put(&$0, NvTables.Interaction.keepFocusOnPress, UInt32(1))
        }
        let modal = b.node(parent: root, rect: CGRect(x: 60, y: 60, width: 200, height: 120))
        let modalBtn = b.node(parent: modal, rect: CGRect(x: 70, y: 70, width: 100, height: 30))
        b.setChildren(root, [opener, keepFocus, modal])
        b.setChildren(opener, [openerChild])
        b.setChildren(modal, [modalBtn])
        b.focusable = [opener.raw]
        MockRuntime.shared.scene = b
        let ctrl = try! NvSurfaceController(getInterface: nil, runtimeApi: MockRuntime.api, textMeasurer: nil)
        ctrl.pump()

        // 1. Primary press on a child of a non-text focusable control focuses the ancestor control.
        MockRuntime.shared.hitResult = openerChild.raw
        ctrl.scenePointers.sample(0, kind: .mouse, at: CGPoint(x: 20, y: 20), button: 0)
        ctrl.scenePointers.sample(0, kind: .mouse, at: CGPoint(x: 20, y: 20), ended: true, button: 0)
        XCTAssertEqual(ctrl.focusedNodeId, opener.raw)

        // 2. Pressing a `keep_focus_on_press` node leaves focus on `opener`.
        MockRuntime.shared.hitResult = keepFocus.raw
        ctrl.scenePointers.sample(0, kind: .mouse, at: CGPoint(x: 120, y: 20), button: 0)
        ctrl.scenePointers.sample(0, kind: .mouse, at: CGPoint(x: 120, y: 20), ended: true, button: 0)
        XCTAssertEqual(ctrl.focusedNodeId, opener.raw)

        // 3. Secondary press on non-focusable background never blurs or moves focus.
        MockRuntime.shared.hitResult = root.raw
        ctrl.scenePointers.sample(0, kind: .mouse, at: CGPoint(x: 350, y: 250), button: 2)
        ctrl.scenePointers.sample(0, kind: .mouse, at: CGPoint(x: 350, y: 250), ended: true, button: 2)
        XCTAssertEqual(ctrl.focusedNodeId, opener.raw)

        // 4. Opening a modal traps focus into the modal's first focusable (`NV_FOCUS_DIR_FIRST`).
        b.addOverlay(modal, rect: CGRect(x: 60, y: 60, width: 200, height: 120), flags: modalFlags, layer: 2)
        b.focusable = [opener.raw, modalBtn.raw]
        MockRuntime.shared.scene = b
        MockRuntime.shared.frameId += 1
        MockRuntime.shared.focusTraverseHandler = { _, dir, _ in
            dir == UInt8(NV_FOCUS_DIR_FIRST) ? (modalBtn.raw, 0) : (0, UInt32(NV_FOCUS_TRAVERSE_OUT_TRAPPED))
        }
        ctrl.pump()
        XCTAssertEqual(ctrl.focusedNodeId, modalBtn.raw, "opening a modal traps focus into its first focusable")

        // 5. Closing the modal makes `modalBtn` non-focusable, restores focus to `opener`, and dispatches Blur(modalBtn) + Focus(opener).
        b.overlays = []
        b.focusable = [opener.raw]
        MockRuntime.shared.scene = b
        MockRuntime.shared.frameId += 1
        let mark = MockRuntime.shared.dispatched.count
        ctrl.pump()
        XCTAssertEqual(ctrl.focusedNodeId, opener.raw, "closing modal restores focus to its opener")
        let restored = MockRuntime.shared.dispatched[mark...].flatMap { $0 }
        XCTAssertEqual(restored.map(\.kind), [.blur, .focus])
        XCTAssertEqual(restored.map(\.nodeId), [modalBtn.raw, opener.raw])

        // 6. Primary press on non-focusable background blurs `opener`.
        MockRuntime.shared.hitResult = root.raw
        ctrl.scenePointers.sample(0, kind: .mouse, at: CGPoint(x: 350, y: 250), button: 0)
        ctrl.scenePointers.sample(0, kind: .mouse, at: CGPoint(x: 350, y: 250), ended: true, button: 0)
        XCTAssertEqual(ctrl.focusedNodeId, 0)
    }

    func testNestedModalsPopoverInsideModalAndRemovedOpener() {
        var b = SceneBuilder()
        let root = b.node(rect: CGRect(x: 0, y: 0, width: 400, height: 300))
        let opener = b.node(parent: root, rect: CGRect(x: 10, y: 10, width: 80, height: 30))
        let outerModal = b.node(parent: root, rect: CGRect(x: 40, y: 40, width: 280, height: 200))
        let outerBtn = b.node(parent: outerModal, rect: CGRect(x: 50, y: 50, width: 100, height: 30))
        let innerModal = b.node(parent: outerModal, rect: CGRect(x: 80, y: 80, width: 160, height: 100))
        let innerBtn = b.node(parent: innerModal, rect: CGRect(x: 90, y: 90, width: 100, height: 30))
        let popover = b.node(parent: outerModal, rect: CGRect(x: 160, y: 60, width: 100, height: 60))
        let popBtn = b.node(parent: popover, rect: CGRect(x: 170, y: 70, width: 80, height: 24))
        b.setChildren(root, [opener, outerModal])
        b.setChildren(outerModal, [outerBtn, innerModal, popover])
        b.setChildren(innerModal, [innerBtn])
        b.setChildren(popover, [popBtn])
        b.focusable = [opener.raw]
        MockRuntime.shared.scene = b
        let ctrl = try! NvSurfaceController(getInterface: nil, runtimeApi: MockRuntime.api, textMeasurer: nil)
        ctrl.pump()

        let pump = {
            MockRuntime.shared.scene = b
            MockRuntime.shared.frameId += 1
            ctrl.pump()
        }

        // Focus background opener.
        MockRuntime.shared.hitResult = opener.raw
        ctrl.focusOnPress(at: CGPoint(x: 20, y: 20))
        XCTAssertEqual(ctrl.focusedNodeId, opener.raw)

        // 1. Open outer modal -> traps into outerBtn.
        b.addOverlay(outerModal, rect: CGRect(x: 40, y: 40, width: 280, height: 200), flags: modalFlags, layer: 2)
        b.focusable = [opener.raw, outerBtn.raw]
        MockRuntime.shared.focusTraverseHandler = { _, dir, _ in
            dir == UInt8(NV_FOCUS_DIR_FIRST) ? (outerBtn.raw, 0) : (0, UInt32(NV_FOCUS_TRAVERSE_OUT_TRAPPED))
        }
        pump()
        XCTAssertEqual(ctrl.focusedNodeId, outerBtn.raw)

        // 2. Nested modal opens on top of outer modal -> traps into innerBtn; closing inner restores outerBtn.
        b.addOverlay(innerModal, rect: CGRect(x: 80, y: 80, width: 160, height: 100), flags: modalFlags, layer: 2)
        b.focusable = [opener.raw, outerBtn.raw, innerBtn.raw]
        MockRuntime.shared.focusTraverseHandler = { _, dir, _ in
            dir == UInt8(NV_FOCUS_DIR_FIRST) ? (innerBtn.raw, 0) : (0, UInt32(NV_FOCUS_TRAVERSE_OUT_TRAPPED))
        }
        pump()
        XCTAssertEqual(ctrl.focusedNodeId, innerBtn.raw, "nested modal traps focus into itself")

        b.overlays = [b.overlays[0]]
        b.focusable = [opener.raw, outerBtn.raw]
        pump()
        XCTAssertEqual(ctrl.focusedNodeId, outerBtn.raw, "closing nested modal restores its opener in outer modal")

        // 3. Popover inside outer modal is in the active layer; focusing inside it and closing restores outerBtn.
        let popFlags = UInt16(NV_OVERLAY_FLAG_LIGHT_DISMISS)
        b.addOverlay(popover, rect: CGRect(x: 160, y: 60, width: 100, height: 60), flags: popFlags, layer: 1)
        b.focusable = [opener.raw, outerBtn.raw, popBtn.raw]
        pump()
        XCTAssertEqual(ctrl.focusedNodeId, outerBtn.raw)
        MockRuntime.shared.hitResult = popBtn.raw
        ctrl.focusOnPress(at: CGPoint(x: 180, y: 80))
        XCTAssertEqual(ctrl.focusedNodeId, popBtn.raw, "popover inside modal accepts focus in active layer")
        b.overlays = [b.overlays[0]]
        b.focusable = [opener.raw, outerBtn.raw]
        pump()
        XCTAssertEqual(ctrl.focusedNodeId, outerBtn.raw, "closing popover inside modal restores outer modal opener")

        // 4. Closing both nested modals at once restores the original background opener.
        b.addOverlay(innerModal, rect: CGRect(x: 80, y: 80, width: 160, height: 100), flags: modalFlags, layer: 2)
        b.focusable = [opener.raw, outerBtn.raw, innerBtn.raw]
        MockRuntime.shared.focusTraverseHandler = { _, dir, _ in
            dir == UInt8(NV_FOCUS_DIR_FIRST) ? (innerBtn.raw, 0) : (0, UInt32(NV_FOCUS_TRAVERSE_OUT_TRAPPED))
        }
        pump()
        XCTAssertEqual(ctrl.focusedNodeId, innerBtn.raw)
        b.overlays = []
        b.focusable = [opener.raw]
        pump()
        XCTAssertEqual(ctrl.focusedNodeId, opener.raw, "closing both nested modals at once restores outer opener")

        // 5. Reopen outer modal, remove its opener, then close outer modal -> blurs cleanly with Blur event.
        b.addOverlay(outerModal, rect: CGRect(x: 40, y: 40, width: 280, height: 200), flags: modalFlags, layer: 2)
        b.focusable = [opener.raw, outerBtn.raw]
        MockRuntime.shared.focusTraverseHandler = { _, dir, _ in
            dir == UInt8(NV_FOCUS_DIR_FIRST) ? (outerBtn.raw, 0) : (0, UInt32(NV_FOCUS_TRAVERSE_OUT_TRAPPED))
        }
        pump()
        XCTAssertEqual(ctrl.focusedNodeId, outerBtn.raw)

        b.overlays = []
        b.rows[opener.index].flags = 0
        b.setChildren(root, [outerModal])
        b.focusable = []
        let mark = MockRuntime.shared.dispatched.count
        pump()
        XCTAssertEqual(ctrl.focusedNodeId, 0, "closing modal whose opener was removed blurs")
        let evs = MockRuntime.shared.dispatched[mark...].flatMap { $0 }
        XCTAssertEqual(evs.map(\.kind), [.blur])
        XCTAssertEqual(evs.map(\.nodeId), [outerBtn.raw])
    }

    func testAccessibilitySkipsNonAccessibleHiddenAndDecorativeNodesWithoutConcatenatingText() {
        var b = SceneBuilder()
        let root = b.node(rect: CGRect(x: 0, y: 0, width: 400, height: 300))

        // 1. Plain non-semantic wrapper containing a text child: wrapper itself must NOT emit an
        // accessible element (only the accessible child or button should).
        let wrapper = b.node(parent: root, rect: CGRect(x: 0, y: 0, width: 200, height: 40))
        let wrapperTxt = b.node(parent: wrapper, rect: CGRect(x: 0, y: 0, width: 200, height: 40))
        b.text(wrapperTxt, "Inside wrapper")

        // 2. Decorative presentation button with child text: must NOT emit or concatenate text.
        let presBtn = b.node(parent: root, rect: CGRect(x: 0, y: 50, width: 120, height: 30))
        let presTxt = b.node(parent: presBtn, rect: CGRect(x: 0, y: 50, width: 120, height: 30))
        b.sparse(NvTables.Interaction.key, words: NvTables.Interaction.words, defaults: NvTables.Interaction.defaults, presBtn) {
            SceneBuilder.setEvents(&$0, eventsWord: NvTables.Interaction.eventsWord, NvInteractionEventSet.press)
        }
        b.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, presBtn) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.presentation.rawValue)
        }
        b.text(presTxt, "Decorative text")

        // 3. visibility:hidden button wrapping visible text: hidden parent must NOT emit or inherit visible.
        let visHidden = b.node(parent: root, rect: CGRect(x: 0, y: 90, width: 120, height: 30))
        let visChild = b.node(parent: visHidden, rect: CGRect(x: 0, y: 90, width: 120, height: 30))
        b.visual(visHidden) {
            SceneBuilder.put(&$0, NvTables.Visual.visibility, NvVisibility.hidden.rawValue)
        }
        b.sparse(NvTables.Interaction.key, words: NvTables.Interaction.words, defaults: NvTables.Interaction.defaults, visHidden) {
            SceneBuilder.setEvents(&$0, eventsWord: NvTables.Interaction.eventsWord, NvInteractionEventSet.press)
        }
        b.text(visChild, "Hidden button")

        // 4. Accessible button containing one visible child and one aria-hidden child: only visible text collected.
        let realBtn = b.node(parent: root, rect: CGRect(x: 0, y: 130, width: 160, height: 36))
        let realVis = b.node(parent: realBtn, rect: CGRect(x: 0, y: 130, width: 80, height: 36))
        let realHid = b.node(parent: realBtn, rect: CGRect(x: 80, y: 130, width: 80, height: 36))
        b.sparse(NvTables.Interaction.key, words: NvTables.Interaction.words, defaults: NvTables.Interaction.defaults, realBtn) {
            SceneBuilder.setEvents(&$0, eventsWord: NvTables.Interaction.eventsWord, NvInteractionEventSet.press)
        }
        b.text(realVis, "Save")
        b.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, realHid) {
            SceneBuilder.put(&$0, NvTables.Accessibility.hidden, UInt32(1))
        }
        b.text(realHid, "Secret")

        b.setChildren(root, [wrapper, presBtn, visHidden, realBtn])
        b.setChildren(wrapper, [wrapperTxt])
        b.setChildren(presBtn, [presTxt])
        b.setChildren(visHidden, [visChild])
        b.setChildren(realBtn, [realVis, realHid])
        MockRuntime.shared.scene = b
        let ctrl = try! NvSurfaceController(getInterface: nil, runtimeApi: MockRuntime.api, textMeasurer: nil)
        ctrl.store.sync()

        let a11y = ctrl.store.layeredSceneOverlays(includeOverlays: false, includeSelectableText: false).backgroundAccessibility
        XCTAssertFalse(a11y.contains { $0.id == wrapper }, "non-semantic wrapper must not emit")
        XCTAssertFalse(a11y.contains { $0.id == presBtn }, "presentation node must not emit")
        XCTAssertFalse(a11y.contains { $0.id == visHidden }, "visibility:hidden node must not emit")
        let btnElem = a11y.first { $0.id == realBtn }
        XCTAssertEqual(btnElem?.label, "Save", "accessible button collects only visible non-hidden text")
    }

    func testAccessibilityPreservesPresentationDescendantTextConflictResolutionAndSrOnlyOpacityZero() {
        var b = SceneBuilder()
        let root = b.node(rect: CGRect(x: 0, y: 0, width: 400, height: 300))

        // 1. <button><span role="presentation">Save</span></button> must still collect "Save".
        let btnWithPresSpan = b.node(parent: root, rect: CGRect(x: 0, y: 0, width: 120, height: 32))
        let presSpan = b.node(parent: btnWithPresSpan, rect: CGRect(x: 0, y: 0, width: 120, height: 32))
        b.sparse(NvTables.Interaction.key, words: NvTables.Interaction.words, defaults: NvTables.Interaction.defaults, btnWithPresSpan) {
            SceneBuilder.setEvents(&$0, eventsWord: NvTables.Interaction.eventsWord, NvInteractionEventSet.press)
        }
        b.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, presSpan) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.presentation.rawValue)
        }
        b.text(presSpan, "Save")

        // 2. opacity: 0 (sr-only) label inside a button and standalone must stay accessible.
        let srBtn = b.node(parent: root, rect: CGRect(x: 0, y: 40, width: 120, height: 32))
        let srLabel = b.node(parent: srBtn, rect: CGRect(x: 0, y: 40, width: 1, height: 1))
        b.sparse(NvTables.Interaction.key, words: NvTables.Interaction.words, defaults: NvTables.Interaction.defaults, srBtn) {
            SceneBuilder.setEvents(&$0, eventsWord: NvTables.Interaction.eventsWord, NvInteractionEventSet.press)
        }
        b.visual(srLabel) { SceneBuilder.put(&$0, NvTables.Visual.opacity, Float(0.0).bitPattern) }
        b.text(srLabel, "Close dialog")

        let standaloneSr = b.node(parent: root, rect: CGRect(x: 0, y: 80, width: 1, height: 1))
        b.visual(standaloneSr) { SceneBuilder.put(&$0, NvTables.Visual.opacity, Float(0.0).bitPattern) }
        b.text(standaloneSr, "Screen reader only")

        // 3. Focusable role="presentation" button overrides presentation per WAI-ARIA §5.2.8.1.
        let focusPresBtn = b.node(parent: root, rect: CGRect(x: 0, y: 120, width: 120, height: 32))
        let focusPresTxt = b.node(parent: focusPresBtn, rect: CGRect(x: 0, y: 120, width: 120, height: 32))
        b.sparse(NvTables.Interaction.key, words: NvTables.Interaction.words, defaults: NvTables.Interaction.defaults, focusPresBtn) {
            SceneBuilder.setEvents(&$0, eventsWord: NvTables.Interaction.eventsWord, NvInteractionEventSet.press)
        }
        b.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, focusPresBtn) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.presentation.rawValue)
        }
        b.text(focusPresTxt, "Focusable Conflict")

        b.setChildren(root, [btnWithPresSpan, srBtn, standaloneSr, focusPresBtn])
        b.setChildren(btnWithPresSpan, [presSpan])
        b.setChildren(srBtn, [srLabel])
        b.setChildren(focusPresBtn, [focusPresTxt])
        b.focusable = [focusPresBtn.raw]
        MockRuntime.shared.scene = b

        let ctrl = try! NvSurfaceController(getInterface: nil, runtimeApi: MockRuntime.api, textMeasurer: nil)
        ctrl.store.sync()

        let a11y = ctrl.store.layeredSceneOverlays(includeOverlays: false, includeSelectableText: false).backgroundAccessibility
        XCTAssertEqual(a11y.first { $0.id == btnWithPresSpan }?.label, "Save")
        XCTAssertEqual(a11y.first { $0.id == srBtn }?.label, "Close dialog")
        XCTAssertEqual(a11y.first { $0.id == standaloneSr }?.label, "Screen reader only")
        let fp = a11y.first { $0.id == focusPresBtn }
        XCTAssertEqual(fp?.role, .button)
        XCTAssertEqual(fp?.label, "Focusable Conflict")
    }
}
