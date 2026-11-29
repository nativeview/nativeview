import CNveHostTestABI
@testable import NveHost
import XCTest

/// Parent map tree with an explicit anchor per overlay (mirrors the C++ `test_top_layer_policy`).
private struct MapTree: TopLayerTree {
    var parent: [UInt32: UInt32] = [:]
    var anchor: [UInt32: UInt32] = [:]

    func isWithin(_ node: NodeId, _ ancestor: NodeId) -> Bool {
        var id: UInt32? = node.raw
        while let cur = id {
            if cur == ancestor.raw { return true }
            id = parent[cur]
        }
        return false
    }

    func isWithinAnchor(_ node: NodeId, overlay: NodeId) -> Bool {
        guard let a = anchor[overlay.raw] else { return false }
        return isWithin(node, NodeId(raw: a))
    }
}

private func item(_ id: UInt32, x: Float, y: Float, w: Float = 10, h: Float = 10, flags: UInt32,
                  color: UInt32 = 0) -> NveTestOverlayItem {
    NveTestOverlayItem(node_id: id, x: x, y: y, width: w, height: h, flags: UInt16(flags), layer: 0, _pad: 0,
                       backdrop_color: color)
}

private let modal = nveOverlayFlagModal
private let scrim = nveOverlayFlagBackdropScrim
private let light = nveOverlayFlagLightDismiss
private let escape = nveOverlayFlagCloseOnEscape

private func id(_ raw: UInt32) -> NodeId { NodeId(raw: raw) }

final class TopLayerPolicyTests: XCTestCase {
    private func with<R>(_ items: [NveTestOverlayItem], _ body: (TopLayerPolicy<NveTestOverlayItem>) -> R) -> R {
        items.withUnsafeBufferPointer { body(TopLayerPolicy($0)) }
    }

    func testEmptyPolicyClaimsNothing() {
        with([]) { p in
            XCTAssertTrue(p.isEmpty)
            XCTAssertNil(p.topmostModal)
            XCTAssertEqual(p.topmostModalIndex, 0)
            XCTAssertFalse(p.isInert(0))
            XCTAssertNil(p.topmostCloseRequestTarget)
            XCTAssertEqual(p.pressOutcome(x: 1, y: 1, hit: id(9), tree: MapTree()), .none)
        }
    }

    func testTopmostModalAndInertness() {
        let items = [item(10, x: 0, y: 0, flags: light), item(11, x: 0, y: 0, flags: modal),
                     item(12, x: 0, y: 0, flags: light), item(13, x: 0, y: 0, flags: modal | scrim),
                     item(14, x: 0, y: 0, flags: 0)]
        with(items) { p in
            XCTAssertEqual(p.topmostModalIndex, 3)
            XCTAssertEqual(p.topmostModal, id(13))
            XCTAssertEqual((0..<5).map(p.isInert), [true, true, true, false, false])
            XCTAssertEqual(p.find(id(12))?.node_id, 12)
            XCTAssertNil(p.find(id(99)))
            XCTAssertTrue(items[3].blocksInput && items[1].blocksInput && !items[0].blocksInput)
        }
        with([item(1, x: 0, y: 0, flags: light), item(2, x: 0, y: 0, flags: scrim)]) { p in
            XCTAssertNil(p.topmostModal)
            XCTAssertEqual((0..<2).map(p.isInert), [false, false], "nothing is inert without a modal")
        }
    }

    func testCloseRequestTargetMatchesTheRuntimeOwnership() {
        // Front to back: the first modal or CLOSE_ON_ESCAPE overlay owns it.
        with([item(1, x: 0, y: 0, flags: escape), item(2, x: 0, y: 0, flags: light)]) {
            XCTAssertEqual($0.topmostCloseRequestTarget, id(1), "a non-escapable popover above does not own it")
        }
        with([item(1, x: 0, y: 0, flags: escape), item(2, x: 0, y: 0, flags: modal)]) {
            XCTAssertNil($0.topmostCloseRequestTarget, "a non-escapable modal swallows the request")
        }
        with([item(1, x: 0, y: 0, flags: modal | escape), item(2, x: 0, y: 0, flags: escape)]) {
            XCTAssertEqual($0.topmostCloseRequestTarget, id(2))
        }
        with([item(1, x: 0, y: 0, flags: light | scrim)]) { XCTAssertNil($0.topmostCloseRequestTarget) }
        XCTAssertTrue(isCloseRequestKey("Escape") && isCloseRequestKey("GoBack"))
        XCTAssertFalse(isCloseRequestKey("escape") || isCloseRequestKey("Back") || isCloseRequestKey(""))
    }

    func testPressOutcomeFollowsTheSkiaReference() {
        // 20 popover (anchor 5) at 100,100; 21 modal at 0,0 40x40 below it in paint order.
        let tree = MapTree(parent: [22: 20, 5: 1, 6: 5, 30: 1], anchor: [20: 5])
        with([item(20, x: 100, y: 100, flags: light)]) { p in
            XCTAssertEqual(p.pressOutcome(x: 105, y: 105, hit: nil, tree: tree), .inside, "inside the rect")
            XCTAssertEqual(p.pressOutcome(x: 0, y: 0, hit: id(22), tree: tree), .inside, "hit within the overlay")
            XCTAssertEqual(p.pressOutcome(x: 0, y: 0, hit: id(6), tree: tree), .none, "inside the anchor")
            XCTAssertEqual(p.pressOutcome(x: 0, y: 0, hit: id(30), tree: tree),
                           TopLayerPress(outcome: .lightDismiss, target: id(20), modalBarrier: false))
            XCTAssertEqual(p.pressOutcome(x: 0, y: 0, hit: nil, tree: tree).target, id(20))
        }
        with([item(21, x: 0, y: 0, w: 40, h: 40, flags: modal), item(20, x: 100, y: 100, flags: light)]) { p in
            XCTAssertEqual(p.pressOutcome(x: 300, y: 300, hit: nil, tree: tree),
                           TopLayerPress(outcome: .lightDismiss, target: id(20), modalBarrier: false),
                           "the topmost light-dismiss overlay closes first")
            XCTAssertEqual(p.pressOutcome(x: 10, y: 10, hit: nil, tree: tree).target, id(20),
                           "inside the modal but outside the popover above it: the popover closes")
            XCTAssertEqual(p.pressOutcome(x: 105, y: 105, hit: nil, tree: tree), .inside)
        }
        with([item(21, x: 0, y: 0, w: 40, h: 40, flags: modal)]) { p in
            XCTAssertEqual(p.pressOutcome(x: 300, y: 300, hit: id(30), tree: tree),
                           TopLayerPress(outcome: .blockedByModal, target: nil, modalBarrier: true))
        }
        with([item(21, x: 0, y: 0, w: 40, h: 40, flags: modal | light), item(23, x: 200, y: 0, flags: 0)]) { p in
            XCTAssertEqual(p.pressOutcome(x: 300, y: 300, hit: nil, tree: tree),
                           TopLayerPress(outcome: .lightDismiss, target: id(21), modalBarrier: true),
                           "a plain overlay above is skipped; the light-dismiss modal closes and swallows")
        }
        with([item(24, x: 0, y: 0, w: 0, h: 0, flags: light)]) { p in
            XCTAssertEqual(p.pressOutcome(x: 0, y: 0, hit: nil, tree: tree).outcome, .lightDismiss,
                           "an empty box contains no point")
        }
    }

    func testScrimColorUnpacksRgba8888() {
        let c = item(1, x: 0, y: 0, flags: scrim, color: 0x8C2A_170F).scrimColor
        XCTAssertEqual(c, ScrimColor(rgba: 0x8C2A_170F))
        XCTAssertEqual([c.r, c.g, c.b, c.a], [15, 23, 42, 140])
        XCTAssertEqual(ScrimColor(rgba: 0x80FF_0000).b, 255)
    }

    func testIdsUniqueAndReaderRejectsDuplicates() throws {
        let a = item(NodeId(index: 2, generation: 1).raw, x: 0, y: 0, flags: modal)
        [a, a].withUnsafeBufferPointer { XCTAssertFalse(TopLayerPolicy.idsUnique($0)) }
        [a].withUnsafeBufferPointer { XCTAssertTrue(TopLayerPolicy.idsUnique($0)) }
        var v = nve_test_scene()!.pointee
        let states: [UInt8] = [0, 0, UInt8(nveTopLayerStateHoisted), 0]
        try states.withUnsafeBufferPointer { sp in
            v.top_layer_states = sp.baseAddress
            let dup: [NveTestOverlayItem] = [a, a]
            try dup.withUnsafeBufferPointer { op in
                v.overlays = op.baseAddress
                v.overlay_count = 2
                XCTAssertThrowsError(try SceneReader.open(v, expectedSchema: Key64(0xF00D_FACE_C0FF_EE11)))
                v.overlay_count = 1
                let s = try SceneReader.open(v, expectedSchema: Key64(0xF00D_FACE_C0FF_EE11))
                XCTAssertEqual(s.topLayer.topmostModal, NodeId(index: 2, generation: 1))
                let tree = SceneTopLayerTree(s)
                let root = try XCTUnwrap(s.nodeId(at: 1))
                XCTAssertTrue(tree.isWithin(NodeId(index: 2, generation: 1), root))
                XCTAssertTrue(tree.isWithin(root, root))
                XCTAssertFalse(tree.isWithin(root, NodeId(index: 2, generation: 1)))
                XCTAssertFalse(tree.isWithin(NodeId(index: 2, generation: 7), root), "stale generation")
                XCTAssertFalse(tree.isWithin(NodeId(index: 3, generation: 2), root), "dead slot")
            }
        }
    }

    func testModalFocusRestoreHandsFocusBackToTheOpener() {
        var restore = ModalFocusRestore()
        with([]) { XCTAssertNil(restore.update($0, focused: id(7))) }
        with([item(40, x: 0, y: 0, flags: modal)]) { XCTAssertNil(restore.update($0, focused: id(7))) }
        XCTAssertEqual(restore.opener, id(7))
        with([item(40, x: 0, y: 0, flags: modal), item(41, x: 0, y: 0, flags: modal)]) {
            XCTAssertNil(restore.update($0, focused: id(40)))
        }
        XCTAssertEqual(restore.opener, id(40))
        with([item(40, x: 0, y: 0, flags: modal)]) { XCTAssertEqual(restore.update($0, focused: id(41)), id(40)) }
        // A modal replacing a closed one in the same frame inherits its opener.
        with([item(42, x: 0, y: 0, flags: modal)]) { XCTAssertNil(restore.update($0, focused: id(40))) }
        XCTAssertEqual(restore.opener, id(7))
        with([]) { XCTAssertEqual(restore.update($0, focused: id(42)), id(7)) }
        XCTAssertNil(restore.opener)
    }
}
