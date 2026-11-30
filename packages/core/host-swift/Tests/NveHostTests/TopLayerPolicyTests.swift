import CNveHostTestABI
@testable import NveHost
import XCTest

/// Parent map tree (mirrors the C++ `test_top_layer_policy`).
private struct MapTree: TopLayerTree {
    var parent: [UInt32: UInt32] = [:]

    func isWithin(_ node: NodeId, _ ancestor: NodeId) -> Bool {
        var id: UInt32? = node.raw
        while let cur = id {
            if cur == ancestor.raw { return true }
            id = parent[cur]
        }
        return false
    }
}

private func item(_ id: UInt32, x: Float, y: Float, w: Float = 10, h: Float = 10, flags: UInt32,
                  color: UInt32 = 0, anchor: UInt32 = 0) -> NveTestOverlayItem {
    NveTestOverlayItem(node_id: id, x: x, y: y, width: w, height: h, flags: UInt16(flags), layer: 0, _pad: 0,
                       backdrop_color: color, anchor_node_id: anchor)
}

private let modal = nveOverlayFlagModal
private let scrim = nveOverlayFlagBackdropScrim
private let light = nveOverlayFlagLightDismiss
private let escape = nveOverlayFlagCloseOnEscape

private func id(_ raw: UInt32) -> NodeId { NodeId(raw: raw) }

final class TopLayerPolicyTests: XCTestCase {
    /// The policy over `items` with the facts the runtime publishes for them (the runtime owns
    /// the derivation; in these fixtures the topmost `modal` item is the modal).
    private func with<R>(_ items: [NveTestOverlayItem], _ body: (TopLayerPolicy<NveTestOverlayItem>) -> R) -> R {
        let topmost = items.last { UInt32($0.flags) & modal != 0 }.map { id($0.node_id) }
        return items.withUnsafeBufferPointer { body(TopLayerPolicy($0, topmostModal: topmost, closeTarget: nil)) }
    }

    func testEmptyPolicyClaimsNothing() {
        with([]) { p in
            XCTAssertTrue(p.isEmpty)
            XCTAssertNil(p.topmostModal)
            XCTAssertEqual(p.topmostModalIndex, 0)
            XCTAssertFalse(p.isInert(0))
            XCTAssertNil(p.closeTarget)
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

    func testThePolicyReadsThePublishedFactsNeverTheFlags() {
        // Deliberately not the flag-derived answers: the runtime decides them.
        let items = [item(1, x: 0, y: 0, flags: modal), item(2, x: 0, y: 0, flags: escape), item(3, x: 0, y: 0, flags: 0)]
        items.withUnsafeBufferPointer {
            let p = TopLayerPolicy($0, topmostModal: id(3), closeTarget: id(1))
            XCTAssertEqual(p.topmostModal, id(3))
            XCTAssertEqual(p.topmostModalIndex, 2)
            XCTAssertEqual(p.closeTarget, id(1))
            XCTAssertEqual((0..<3).map(p.isInert), [true, true, false])
            XCTAssertEqual(TopLayerPolicy($0, topmostModal: id(9), closeTarget: nil).topmostModalIndex, 3,
                           "a fact naming no open overlay is no barrier")
        }
        XCTAssertEqual(CloseRequestKey.all, [CloseRequestKey.escape, CloseRequestKey.goBack])
    }

    /// Every generated conformance vector ([INV:top-layer-policy-conformance]): the verdicts the
    /// Rust reference computed, with the published facts, plus the close-key probes.
    func testConformanceVectors() {
        XCTAssertGreaterThanOrEqual(topLayerPressVectors.count, 40)
        for v in topLayerPressVectors {
            let tree = MapTree(parent: topLayerTrees[v.tree])
            v.overlays.withUnsafeBufferPointer { items in
                let p = TopLayerPolicy(items, topmostModal: v.topmostModal == 0 ? nil : id(v.topmostModal),
                                       closeTarget: v.closeTarget == 0 ? nil : id(v.closeTarget))
                var got: [UInt32] = []
                let r = p.pressOutcome(x: v.x, y: v.y, hit: v.hit == 0 ? nil : id(v.hit), tree: tree) { got.append($0.raw) }
                let expect = TopLayerPress(outcome: v.outcome, target: v.until == 0 ? nil : id(v.until),
                                           modalBarrier: v.modalBarrier)
                XCTAssertEqual(r, expect, v.name)
                XCTAssertEqual(got, v.dismissed, v.name)
            }
        }
        for (key, isClose) in closeKeyVectors {
            XCTAssertEqual(isCloseRequestKey(key), isClose, "close key '\(key)'")
        }
    }

    func testScrimColorUnpacksRgba8888() {
        let c = item(1, x: 0, y: 0, flags: scrim, color: 0x8C2A_170F).scrimColor
        XCTAssertEqual(c, ScrimColor(rgba: 0x8C2A_170F))
        XCTAssertEqual([c.r, c.g, c.b, c.a], [15, 23, 42, 140])
        XCTAssertEqual(ScrimColor(rgba: 0x80FF_0000).b, 255)
        XCTAssertTrue(c.painted)
        // Without BACKDROP_SCRIM (a bare modal barrier) or with zero alpha nothing is painted.
        XCTAssertFalse(item(1, x: 0, y: 0, flags: modal, color: 0x8C2A_170F).scrimColor.painted)
        XCTAssertFalse(item(1, x: 0, y: 0, flags: scrim, color: 0x002A_170F).scrimColor.painted)
    }

    func testIdsUniqueAndReaderRejectsDuplicates() throws {
        let a = item(NodeId(index: 2, generation: 1).raw, x: 0, y: 0, flags: modal)
        [a, a].withUnsafeBufferPointer { XCTAssertFalse(TopLayerPolicy.idsUnique($0)) }
        [a].withUnsafeBufferPointer { XCTAssertTrue(TopLayerPolicy.idsUnique($0)) }
        var v = nve_test_scene()!.pointee
        let facts = testFacts(nodeCapacity: 4)
        facts.topLayerStates[2] = UInt8(nveTopLayerStateHoisted)
        v.bind(facts)
        try withExtendedLifetime(facts) {
            let dup: [NveTestOverlayItem] = [a, a]
            try dup.withUnsafeBufferPointer { op in
                v.overlays = op.baseAddress
                v.overlay_count = 2
                XCTAssertThrowsError(try SceneReader.open(v, expectedSchema: Key64(0xF00D_FACE_C0FF_EE11)))
                v.overlay_count = 1
                let s = try SceneReader.open(v, expectedSchema: Key64(0xF00D_FACE_C0FF_EE11))
                // The policy reads the published facts (this fixture publishes no modal), never flags.
                XCTAssertEqual(s.topLayer.overlays.count, 1)
                XCTAssertEqual(s.topLayer.topmostModal?.raw ?? 0, s.facts.topmostModal)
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
}
