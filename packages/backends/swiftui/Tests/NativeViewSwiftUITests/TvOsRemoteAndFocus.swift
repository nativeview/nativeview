import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewSwiftUI
import SwiftUI
import XCTest

/// Apple TV (`tvOS`) Siri Remote, Menu (`GoBack`) close-request, spatial focus traversal, and
/// 10-foot overscan tests over `NvSurfaceController`.
final class NvTvOsRemoteAndFocusTests: XCTestCase {
    private let modalFlags = UInt16(NV_OVERLAY_FLAG_MODAL | NV_OVERLAY_FLAG_CLOSE_ON_ESCAPE)

    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    func testSiriRemoteCommandsTargetFocusedNodeAndFallbackToRoot() {
        var b = SceneBuilder()
        let root = b.node(rect: CGRect(x: 0, y: 0, width: 1920, height: 1080))
        let tile = b.node(parent: root, rect: CGRect(x: 120, y: 120, width: 320, height: 180))
        b.setChildren(root, [tile])
        b.focusable = [tile.raw]
        MockRuntime.shared.scene = b

        let ctrl = try! NvSurfaceController(getInterface: nil, runtimeApi: MockRuntime.api, textMeasurer: nil)
        ctrl.pump()

        // Capture a single live resolver closure once (matching `.nvTvRemoteControls` before focus changes).
        let resolveTarget: () -> UInt32 = { ctrl.tvRemoteTargetNodeId }

        // Unfocused -> live resolver & tvOS tap Select target root (node 1).
        XCTAssertEqual(ctrl.focusedNodeId, 0)
        XCTAssertEqual(resolveTarget(), NodeId.root.raw)
        ctrl.dispatchTvRemoteCommand(.select, timestampUs: 100)
        XCTAssertEqual(MockRuntime.shared.dispatched.last?.first?.nodeId, NodeId.root.raw)
        XCTAssertEqual(MockRuntime.shared.dispatched.last?.first?.payload, .key(key: "Select"))

        // Focus tile WITHOUT recreating `resolveTarget` (non-@Published `focusedNodeId` changes live).
        MockRuntime.shared.hitResult = tile.raw
        ctrl.focusOnPress(at: CGPoint(x: 200, y: 200))
        XCTAssertEqual(ctrl.focusedNodeId, tile.raw)
        XCTAssertEqual(resolveTarget(), tile.raw, "captured resolveNodeId closure must see live focusedNodeId")

        for cmd in [NvTvRemoteCommand.up, .down, .left, .right, .select, .playPause] {
            ctrl.dispatchTvRemoteCommand(cmd, timestampUs: 200)
            let sent = MockRuntime.shared.dispatched.last?.first
            XCTAssertEqual(sent?.kind, .keyDown)
            XCTAssertEqual(sent?.nodeId, tile.raw)
            XCTAssertEqual(sent?.payload, .key(key: cmd.keyName))
        }
    }

    func testTvOsMenuButtonCloseRequestWithOpenModalAndUnhandledRoot() {
        var b = SceneBuilder()
        let root = b.node(rect: CGRect(x: 0, y: 0, width: 1920, height: 1080))
        let opener = b.node(parent: root, rect: CGRect(x: 100, y: 100, width: 240, height: 80))
        let modal = b.node(parent: root, rect: CGRect(x: 460, y: 240, width: 1000, height: 600))
        let modalBtn = b.node(parent: modal, rect: CGRect(x: 520, y: 320, width: 260, height: 80))
        b.setChildren(root, [opener, modal])
        b.setChildren(modal, [modalBtn])
        b.focusable = [opener.raw]
        MockRuntime.shared.scene = b

        let ctrl = try! NvSurfaceController(getInterface: nil, runtimeApi: MockRuntime.api, textMeasurer: nil)
        ctrl.pump()

        // No overlay open -> Menu (GoBack) is NOT consumed so tvOS can exit to Home Screen.
        XCTAssertNil(ctrl.store.closeRequestTarget)
        MockRuntime.shared.dispatched.removeAll()
        XCTAssertFalse(ctrl.forwardCloseKeyPress(CloseRequestKey.goBack))
        let rootEvents = MockRuntime.shared.dispatched.flatMap { $0 }
        XCTAssertEqual(rootEvents.map(\.kind), [.keyDown, .keyUp])
        XCTAssertEqual(rootEvents.map(\.payload), [
            .key(key: CloseRequestKey.goBack),
            .key(key: CloseRequestKey.goBack),
        ])
        // Lone UP without recorded DOWN is dropped.
        let beforeLoneUp = MockRuntime.shared.dispatched.count
        XCTAssertFalse(ctrl.forwardCloseKey(CloseRequestKey.goBack, down: false))
        XCTAssertEqual(MockRuntime.shared.dispatched.count, beforeLoneUp)

        // Focus opener, open modal -> focus traps into modalBtn, Menu consumes GoBack DOWN + UP.
        MockRuntime.shared.hitResult = opener.raw
        ctrl.focusOnPress(at: CGPoint(x: 150, y: 130))
        XCTAssertEqual(ctrl.focusedNodeId, opener.raw)

        b.addOverlay(modal, rect: CGRect(x: 460, y: 240, width: 1000, height: 600), flags: modalFlags, layer: 2)
        b.focusable = [opener.raw, modalBtn.raw]
        MockRuntime.shared.focusTraverseHandler = { _, dir, _ in
            dir == UInt8(NV_FOCUS_DIR_FIRST) ? (modalBtn.raw, 0) : (0, UInt32(NV_FOCUS_TRAVERSE_OUT_TRAPPED))
        }
        MockRuntime.shared.scene = b
        MockRuntime.shared.frameId += 1
        ctrl.pump()
        XCTAssertEqual(ctrl.store.closeRequestTarget, modal)
        XCTAssertEqual(ctrl.focusedNodeId, modalBtn.raw)

        MockRuntime.shared.dispatched.removeAll()
        XCTAssertTrue(ctrl.forwardCloseKey(CloseRequestKey.goBack, down: true))
        // Overlay closes synchronously before repeat & UP arrive; press stays consumed.
        b.overlays = []
        b.focusable = [opener.raw]
        MockRuntime.shared.scene = b
        MockRuntime.shared.frameId += 1
        ctrl.pump()
        XCTAssertNil(ctrl.store.closeRequestTarget)
        XCTAssertEqual(ctrl.focusedNodeId, opener.raw, "closing tvOS modal must restore opener focus")

        XCTAssertTrue(ctrl.forwardCloseKey(CloseRequestKey.goBack, down: true, repeat: true))
        XCTAssertTrue(ctrl.forwardCloseKey(CloseRequestKey.goBack, down: false))

        let modalKeyEvents = MockRuntime.shared.dispatched.flatMap { $0 }.filter {
            $0.kind == .keyDown || $0.kind == .keyUp
        }
        XCTAssertEqual(modalKeyEvents.map(\.kind), [.keyDown, .keyDown, .keyUp])
        XCTAssertEqual(modalKeyEvents[0].nodeId, modalBtn.raw)
        XCTAssertEqual(modalKeyEvents[0].payload, .key(key: CloseRequestKey.goBack, modifiers: 0))
        XCTAssertEqual(
            modalKeyEvents[1].payload,
            .key(key: CloseRequestKey.goBack, modifiers: UInt8(truncatingIfNeeded: EventFlags.modRepeat.rawValue))
        )
        // Hosts never send Overlay.close (`tableEvent`) for Menu/GoBack ([INV:close-request-single-path]).
        XCTAssertTrue(MockRuntime.shared.dispatched.flatMap { $0 }.allSatisfy { $0.kind != .tableEvent })
    }

    func testTvOsSpatialDirectionalFocusTraversalAndScrollIntoView() {
        var b = SceneBuilder()
        let root = b.node(rect: CGRect(x: 0, y: 0, width: 1920, height: 1080))
        let topLeft = b.node(parent: root, rect: CGRect(x: 100, y: 100, width: 300, height: 160))
        let topRight = b.node(parent: root, rect: CGRect(x: 460, y: 100, width: 300, height: 160))
        let bottomLeft = b.node(parent: root, rect: CGRect(x: 100, y: 320, width: 300, height: 160))
        b.setChildren(root, [topLeft, topRight, bottomLeft])
        b.focusable = [topLeft.raw, topRight.raw, bottomLeft.raw]
        MockRuntime.shared.scene = b

        let ctrl = try! NvSurfaceController(getInterface: nil, runtimeApi: MockRuntime.api, textMeasurer: nil)
        ctrl.pump()

        MockRuntime.shared.hitResult = topLeft.raw
        ctrl.focusOnPress(at: CGPoint(x: 150, y: 150))
        XCTAssertEqual(ctrl.focusedNodeId, topLeft.raw)

        MockRuntime.shared.focusTraverseHandler = { cur, dir, _ in
            switch (cur, dir) {
            case (topLeft.raw, UInt8(NV_FOCUS_DIR_RIGHT)):
                return (topRight.raw, 0)
            case (topRight.raw, UInt8(NV_FOCUS_DIR_LEFT)):
                return (topLeft.raw, 0)
            case (topLeft.raw, UInt8(NV_FOCUS_DIR_DOWN)):
                return (bottomLeft.raw, UInt32(NV_FOCUS_TRAVERSE_OUT_SCROLLED))
            case (bottomLeft.raw, UInt8(NV_FOCUS_DIR_UP)):
                return (topLeft.raw, 0)
            default:
                return (0, 0)
            }
        }

        XCTAssertTrue(ctrl.traverseFocus(direction: UInt8(NV_FOCUS_DIR_RIGHT)))
        XCTAssertEqual(ctrl.focusedNodeId, topRight.raw)

        XCTAssertTrue(ctrl.traverseFocus(direction: UInt8(NV_FOCUS_DIR_LEFT)))
        XCTAssertEqual(ctrl.focusedNodeId, topLeft.raw)

        let framesBefore = MockRuntime.shared.frameId
        MockRuntime.shared.frameId = framesBefore + 1
        XCTAssertTrue(ctrl.traverseFocus(direction: UInt8(NV_FOCUS_DIR_DOWN)))
        XCTAssertEqual(ctrl.focusedNodeId, bottomLeft.raw)

        XCTAssertTrue(ctrl.traverseFocus(direction: UInt8(NV_FOCUS_DIR_UP)))
        XCTAssertEqual(ctrl.focusedNodeId, topLeft.raw)
    }

    func testTvOsModifierAnd4KOverscanInsets() {
        let profile = NvAppleDeviceProfile.forPlatform(.tvOS)
        XCTAssertTrue(profile.isTenFootUI)
        XCTAssertTrue(profile.supportsSiriRemote)
        XCTAssertEqual(profile.recommendedMinimumHitTargetPt, 66.0)

        let insets4k = NvTvOverscanInsets.forViewport(size: CGSize(width: 3840, height: 2160))
        XCTAssertEqual(insets4k.leading, 192.0, accuracy: 1e-4)
        XCTAssertEqual(insets4k.top, 108.0, accuracy: 1e-4)
        XCTAssertEqual(insets4k.edgeInsets, EdgeInsets(top: 108, leading: 192, bottom: 108, trailing: 192))

        // Exercise view modifier construction with live resolveNodeId closures and nil/non-nil Menu close handlers.
        var dynamicTarget: UInt32 = 1
        _ = Color.clear.nvTvRemoteControls(
            surfaceId: 1,
            resolveNodeId: { dynamicTarget },
            applyTitleSafeOverscan: true,
            onCloseRequest: nil
        ) { _ in }
        dynamicTarget = 2
        _ = Color.clear.nvTvRemoteControls(
            surfaceId: 1,
            resolveNodeId: { dynamicTarget },
            applyTitleSafeOverscan: false,
            onCloseRequest: {}
        ) { _ in }
    }
}
