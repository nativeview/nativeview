import CNvHostTestABI
@testable import NativeViewHost
import XCTest

/// Parent map tree (mirrors the C++ `top_layer_policy`).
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
                  color: UInt32 = 0, anchor: UInt32 = 0) -> NvTestOverlayItem {
    NvTestOverlayItem(node_id: id, x: x, y: y, width: w, height: h, flags: UInt16(flags), layer: 0, placement: 0,
                       backdrop_color: color, anchor_node_id: anchor)
}

private let modal = nvOverlayFlagModal
private let scrim = nvOverlayFlagBackdropScrim
private let light = nvOverlayFlagLightDismiss
private let escape = nvOverlayFlagCloseOnEscape

private func id(_ raw: UInt32) -> NodeId { NodeId(raw: raw) }

final class TopLayerPolicyTests: XCTestCase {
    /// The policy over `items` with the facts the runtime publishes for them (the runtime owns
    /// the derivation; in these fixtures the topmost `modal` item is the modal).
    private func with<R>(_ items: [NvTestOverlayItem], _ body: (TopLayerPolicy<NvTestOverlayItem>) -> R) -> R {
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
                                       closeTarget: nil)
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
        var v = nv_test_scene()!.pointee
        let facts = testFacts(nodeCapacity: 4)
        facts.topLayerStates[2] = UInt8(nvTopLayerStateHoisted)
        v.bind(facts)
        try withExtendedLifetime(facts) {
            let dup: [NvTestOverlayItem] = [a, a]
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

    func testOverlayFocusRestoreMatchesCxxReference() {
        struct FocusTree: TopLayerFocusTree {
            var dead: UInt32 = 0
            var disabled: UInt32 = 0
            func parent(_ n: UInt32) -> UInt32 {
                switch n {
                case 11, 20, 30: return 10
                case 21: return 20
                case 31: return 30
                case 41: return 40
                default: return 0
                }
            }
            func isLive(_ node: NodeId) -> Bool { !node.isNull && node.raw != dead }
            func isFocusable(_ node: NodeId) -> Bool { isLive(node) && node.raw != disabled }
            func isWithin(_ node: NodeId, _ ancestor: NodeId) -> Bool {
                var n = node.raw
                while n != 0 && n != dead {
                    if n == ancestor.raw { return true }
                    n = parent(n)
                }
                return false
            }
        }
        func sync(_ m: inout OverlayFocusRestore, _ items: [NvTestOverlayItem], before: UInt32, after: UInt32,
                  tree: FocusTree = FocusTree(), move: (node: UInt32, moves: UInt32) = (0, 0), epoch: UInt32 = 0) -> OverlayFocusStep {
            with(items) { p in
                m.update(p, focusedBefore: id(before))
                let move = FocusMove(node: id(move.node), moves: move.moves, epoch: epoch)
                return m.settle(p, focused: id(after), tree: tree, move: move)
            }
        }
        let a = item(10, x: 0, y: 0, flags: modal)
        let b = item(20, x: 0, y: 0, flags: modal)
        let c = item(40, x: 0, y: 0, flags: modal)
        let pop = item(30, x: 0, y: 0, flags: light)
        var m = OverlayFocusRestore()
        XCTAssertEqual(sync(&m, [], before: 5, after: 5), .keep)
        XCTAssertEqual(sync(&m, [], before: 0, after: 0), .keep)
        XCTAssertEqual(sync(&m, [pop], before: 5, after: 31), .keep)
        XCTAssertEqual(m.opener, id(5))
        // Modal opens while popover closes: traps into modal, preserves opener.
        XCTAssertEqual(sync(&m, [a], before: 5, after: 5), .trap)
        XCTAssertEqual(m.opener, id(5))
        XCTAssertEqual(sync(&m, [a], before: 11, after: 11), .keep)
        // Popover inside modal: closing with focus inside restores opener in A.
        XCTAssertEqual(sync(&m, [a, pop], before: 11, after: 31), .keep)
        XCTAssertEqual(sync(&m, [a], before: 31, after: 31), OverlayFocusStep(action: .restore, node: id(11)))
        // Nested modal B: traps, then closing B restores opener in A, closing A restores 5.
        XCTAssertEqual(sync(&m, [a, b], before: 11, after: 11), .trap)
        XCTAssertEqual(m.opener, id(11))
        XCTAssertEqual(sync(&m, [a], before: 21, after: 21), OverlayFocusStep(action: .restore, node: id(11)))
        XCTAssertEqual(sync(&m, [], before: 11, after: 0), OverlayFocusStep(action: .restore, node: id(5)))
        XCTAssertEqual(m.opener, .null)
        // Removed opener blurs when no modal remains, or traps into remaining modal.
        XCTAssertEqual(sync(&m, [a], before: 5, after: 11), .keep)
        XCTAssertEqual(sync(&m, [], before: 11, after: 11, tree: FocusTree(dead: 5)), .blur)
        m.clear()
        XCTAssertEqual(sync(&m, [a], before: 5, after: 11), .keep)
        XCTAssertEqual(sync(&m, [a, b], before: 11, after: 21), .keep)
        XCTAssertEqual(sync(&m, [a], before: 21, after: 21, tree: FocusTree(dead: 11)), .trap)
        // Modal C replacing closed A inherits A's opener; closing both nested modals restores outer opener.
        m.clear()
        XCTAssertEqual(sync(&m, [a], before: 5, after: 11), .keep)
        XCTAssertEqual(sync(&m, [c], before: 11, after: 11), .trap)
        XCTAssertEqual(m.opener, id(5))
        XCTAssertEqual(sync(&m, [], before: 41, after: 41), OverlayFocusStep(action: .restore, node: id(5)))
        XCTAssertEqual(sync(&m, [a], before: 5, after: 11), .keep)
        XCTAssertEqual(sync(&m, [a, b], before: 11, after: 21), .keep)
        XCTAssertEqual(sync(&m, [], before: 21, after: 21), OverlayFocusStep(action: .restore, node: id(5)))

        // The host follows the engine: an element that asked first, then the opener of a closed overlay, then, without a usable focus, any other move.
        func to(_ node: UInt32) -> OverlayFocusStep { OverlayFocusStep(action: .restore, node: id(node)) }
        m.clear()
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, move: (1, 3)), to(1), "an element asks for the focus")
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, move: (1, 3)), .keep, "once, not again with the next frame")
        XCTAssertEqual(sync(&m, [], before: 0, after: 0, move: (5, 5)), to(5), "nothing had the focus")
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, move: (5, 7)), .keep, "it has the focus already")
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, move: (0, 9)), .keep, "people moved the focus on")
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, move: (1, 9)), .keep, "that move is over")
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, tree: FocusTree(dead: 5), move: (1, 12)), to(1), "the next one")
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, tree: FocusTree(dead: 5), move: (0, 14)), .blur, "no next one")
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, move: (1, 16)), .keep, "a usable focus stays")
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, move: (1, 19)), to(1), "unless an element asks")
        let without5 = FocusTree(disabled: 5)
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, tree: without5, move: (1, 22)), to(1), "the next one after a disabled one")
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, tree: without5, move: (0, 24)), .keep, "its own control knows what to do")
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, tree: FocusTree(disabled: 1), move: (1, 27)), .keep, "a disabled one gets none")
        m.clear()
        XCTAssertEqual(sync(&m, [pop], before: 5, after: 31), .keep)
        XCTAssertEqual(sync(&m, [], before: 31, after: 31, move: (1, 2)), to(5), "the opener wins over a recovery")
        XCTAssertEqual(sync(&m, [pop], before: 5, after: 31, move: (1, 2)), .keep)
        XCTAssertEqual(sync(&m, [], before: 31, after: 31, move: (1, 5)), to(1), "an element that asks wins")
        XCTAssertEqual(sync(&m, [pop], before: 5, after: 31, move: (0, 5)), .keep)
        XCTAssertEqual(sync(&m, [], before: 31, after: 31, tree: without5, move: (1, 8)), to(1), "the opener is disabled: the next one")
        XCTAssertEqual(sync(&m, [pop], before: 5, after: 31, move: (0, 8)), .keep)
        XCTAssertEqual(sync(&m, [], before: 31, after: 31, tree: without5, move: (0, 8)), .blur, "nothing keeps it without a next one")
        // One that closes and opens again before the settle is still the same: its opener is not an element inside of it.
        m.clear()
        XCTAssertEqual(sync(&m, [a], before: 5, after: 11), .keep)
        with([]) { m.update($0, focusedBefore: id(11)) }
        XCTAssertEqual(sync(&m, [a], before: 11, after: 11), .keep)
        XCTAssertEqual(m.opener, id(5))
        XCTAssertEqual(sync(&m, [], before: 11, after: 11), to(5))
        // The opener in the modal that stays is disabled: that modal takes the focus.
        XCTAssertEqual(sync(&m, [a], before: 5, after: 11), .keep)
        XCTAssertEqual(sync(&m, [a, b], before: 11, after: 21), .keep)
        XCTAssertEqual(sync(&m, [a], before: 21, after: 21, tree: FocusTree(disabled: 11)), .trap)
        m.clear()
        XCTAssertEqual(sync(&m, [a], before: 5, after: 5, move: (11, 2)), to(11), "into the opened modal")
        XCTAssertEqual(m.opener, id(5))
        XCTAssertEqual(sync(&m, [a], before: 11, after: 11, move: (5, 5)), .keep, "not out of the modal")
        m.clear()
        XCTAssertEqual(sync(&m, [a], before: 5, after: 5, move: (0, 2)), .trap, "the modal takes the focus without a move")
        XCTAssertEqual(sync(&m, [a], before: 0, after: 0, move: (0, 2)), .keep, "once: an unfocused window is left alone then")
        XCTAssertEqual(sync(&m, [a], before: 0, after: 5, move: (0, 2)), .trap, "a focus outside of the modal is not")
        m.clear()
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, move: (1, 3), epoch: 1), to(1), "a new surface counts again")
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, move: (1, 3), epoch: 1), .keep)
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, move: (1, 3), epoch: 2), to(1), "and a new scene")
        XCTAssertEqual(sync(&m, [a], before: 5, after: 11, move: (0, 3), epoch: 2), .keep)
        XCTAssertEqual(sync(&m, [], before: 11, after: 11, move: (0, 0), epoch: 3), .keep, "its elements are others")
        // The first scene of a surface is not another one: what opened before it was settled keeps its opener.
        m.clear()
        XCTAssertEqual(sync(&m, [a], before: 5, after: 11, move: (0, 0), epoch: 7), .keep)
        XCTAssertEqual(m.opener, id(5))
        // Programmatic blur (`nvFocusMovesBlur`) clears focus only when the host still focuses the requested node.
        m.clear()
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, move: (5, 3 | nvFocusMovesBlur)), .blur)
        XCTAssertEqual(sync(&m, [], before: 5, after: 5, move: (5, 3 | nvFocusMovesBlur)), .keep)
        XCTAssertEqual(sync(&m, [], before: 5, after: 1, move: (5, 5 | nvFocusMovesBlur)), .keep)
        XCTAssertEqual(sync(&m, [], before: 0, after: 0, move: (5, 7 | nvFocusMovesBlur)), .keep)
    }
}
