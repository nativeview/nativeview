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
        XCTAssertTrue(isCloseRequestKey("Escape") && isCloseRequestKey("GoBack"))
        XCTAssertFalse(isCloseRequestKey("escape") || isCloseRequestKey("Esc") || isCloseRequestKey("Back") || isCloseRequestKey(""))
        XCTAssertEqual(CloseRequestKey.all, [CloseRequestKey.escape, CloseRequestKey.goBack])
    }

    /// The rule table of the Rust reference (`nve-layout` `light_dismiss_tests.rs`, C++
    /// `test_press_outcome_table`): the backmost light-dismiss overlay outside the press and every
    /// light-dismiss overlay above it close, front to back.
    func testPressOutcomeHidesPopoversUntilThePress() {
        // ROOT(1) -> content(2) -> anchor(3) -> label(4); overlay 10 -> 11; menu 20 -> item 21.
        let tree = MapTree(parent: [2: 1, 3: 2, 4: 3, 10: 1, 11: 10, 20: 1, 21: 20, 30: 1])
        let menu = item(20, x: 0, y: 0, flags: light, anchor: 3)
        let submenu = item(10, x: 100, y: 0, flags: light, anchor: 21)
        typealias Row = (String, [NveTestOverlayItem], Float, UInt32, TopLayerPress.Outcome, UInt32?, Bool, [UInt32])
        let rows: [Row] = [
            ("no overlays", [], 50, 2, .none, nil, false, []),
            ("inside by tree", [item(10, x: 0, y: 0, flags: light)], 50, 11, .inside, nil, false, []),
            ("inside by rect", [item(10, x: 0, y: 0, flags: light)], 5, 0, .inside, nil, false, []),
            ("modal blocks", [item(10, x: 0, y: 0, flags: modal)], 50, 2, .blockedByModal, nil, true, []),
            ("light-dismiss modal closes and blocks", [item(10, x: 0, y: 0, flags: modal | light)], 50, 0,
             .lightDismiss, 10, true, [10]),
            ("press on the anchor keeps its overlay", [item(20, x: 100, y: 0, flags: light, anchor: 3)], 50, 4,
             .inside, nil, false, []),
            ("unanchored: no anchor exclusion", [item(10, x: 100, y: 0, flags: light)], 50, 4,
             .lightDismiss, 10, false, [10]),
            ("plain overlay is skipped and stays", [item(10, x: 0, y: 0, flags: light), item(20, x: 100, y: 0, flags: 0)],
             50, 2, .lightDismiss, 10, false, [10]),
            ("outside menu and submenu: both", [menu, submenu], 50, 2, .lightDismiss, 20, false, [10, 20]),
            ("inside the menu: the submenu only", [menu, submenu], 5, 0, .lightDismiss, 10, false, [10]),
            ("on the submenu's anchor item: nothing", [menu, submenu], 50, 21, .inside, nil, false, []),
            ("on the menu's anchor: the submenu only", [menu, submenu], 50, 4, .lightDismiss, 10, false, [10]),
            ("manual overlay containing the press stops", [menu, item(30, x: 40, y: 0, flags: 0), submenu], 45, 0,
             .lightDismiss, 10, false, [10]),
            ("modal barrier shields lower overlays", [item(10, x: 0, y: 0, flags: light), item(20, x: 100, y: 0, flags: modal)],
             50, 2, .blockedByModal, nil, true, []),
            ("popover above a modal closes, press blocked", [item(30, x: 200, y: 0, flags: modal), submenu], 50, 2,
             .lightDismiss, 10, true, [10]),
            ("backdrop closes a light-dismiss modal and its nested popover",
             [item(30, x: 200, y: 0, flags: modal | light), submenu], 50, 0, .lightDismiss, 30, true, [10, 30]),
            ("inert anchor under the modal is no anchor",
             [item(30, x: 200, y: 0, flags: modal), item(20, x: 100, y: 0, flags: light, anchor: 3)], 50, 4,
             .lightDismiss, 20, true, [20]),
            ("active anchor inside the modal keeps its popover", [item(20, x: 200, y: 0, flags: modal), submenu], 50, 21,
             .inside, nil, false, []),
            ("empty box never contains", [item(10, x: 0, y: 0, w: 0, h: 0, flags: light)], 0, 0,
             .lightDismiss, 10, false, [10]),
        ]
        for (name, items, x, hit, outcome, target, barrier, dismissed) in rows {
            with(items) { p in
                var got: [UInt32] = []
                let r = p.pressOutcome(x: x, y: 5, hit: hit == 0 ? nil : id(hit), tree: tree) { got.append($0.raw) }
                XCTAssertEqual(r, TopLayerPress(outcome: outcome, target: target.map(id), modalBarrier: barrier), name)
                XCTAssertEqual(got, dismissed, name)
            }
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
