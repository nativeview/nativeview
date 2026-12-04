// NV host runtime: the one top-layer overlay policy every Swift host (AppKit / UIKit via
// apple-common's C++ mirror `nv/host/top_layer_policy.hpp`, SwiftUI here) reads instead of
// re-deriving it per host. Same semantics as the C++ header, query for query.
//
// Input: the open top-layer overlays in back-to-front paint order (`SceneReader.overlays`,
// validated at ingress, duplicate node ids rejected) and the runtime's published top-layer facts
// (ABI v12 `closeTarget` / `topmostModal`: the runtime decides them, hosts never re-derive them
// from flags). Every query is allocation-free and O(open overlays) (`pressOutcome`: plus O(depth)
// `TopLayerTree` walks). The policy keeps only what needs the press position or the hit node.
//
// - `topmostModal`: the modal barrier. Content outside it (and outside overlays painted above it)
//   is inert: non-targetable, non-focusable, hidden from accessibility, never disabled.
// - `closeTarget`: the overlay the runtime closes for an unconsumed `Escape` / `GoBack`
//   ([INV:close-request-single-path]). Hosts never send `close` for those keys; a host that must
//   answer synchronously whether it consumed the key consumes it iff this is non-nil and forwards
//   the `KeyDown` like any other key.
// - `pressOutcome(x:y:hit:tree:dismiss:)`: primary pointer DOWN light dismiss, the HTML "hide
//   popovers until" rule of the Rust reference (`nativeview_layout::hide_popovers_until`), pinned by the
//   generated conformance vectors ([INV:top-layer-policy-conformance]). Only `LIGHT_DISMISS`
//   overlays and the topmost modal take part; any other overlay (a manual toast) never stops the
//   walk and never closes, but a press inside it lands in an open overlay (`.inside` when nothing
//   closes; never blocked by the modal below it). Front to back the walk stops at the first
//   overlay taking part that contains the press (hit node within it, or inside its rect), at the
//   first `LIGHT_DISMISS` overlay whose active anchor holds the hit node (an anchor made inert by
//   a modal is no anchor), and at the topmost modal (the barrier). The backmost `LIGHT_DISMISS`
//   overlay it passed and every `LIGHT_DISMISS` overlay above it close in one batch (`dismiss`,
//   front to back): outside a menu and its submenu closes both, inside the menu only the submenu.

public extension OverlayItemABI {
    /// The overlay blocks input to everything painted below it (modal barrier or backdrop scrim).
    var blocksInput: Bool { isModal || hasBackdropScrim }
    /// The painted scrim as straight-alpha channels (`backdrop_color` is RGBA8888
    /// `r | g<<8 | b<<16 | a<<24`): transparent without `BACKDROP_SCRIM`.
    var scrimColor: ScrimColor { ScrimColor(rgba: hasBackdropScrim ? backdrop_color : 0) }

    /// Inclusive viewport-rect containment of a non-empty overlay box.
    func contains(x px: Float, y py: Float) -> Bool {
        width > 0 && height > 0 && px >= x && py >= y && px <= x + width && py <= y + height
    }
}

/// Straight-alpha 8-bit scrim channels.
public struct ScrimColor: Equatable, Sendable {
    public let r, g, b, a: UInt8
    public init(rgba c: UInt32) {
        r = UInt8(truncatingIfNeeded: c)
        g = UInt8(truncatingIfNeeded: c >> 8)
        b = UInt8(truncatingIfNeeded: c >> 16)
        a = UInt8(truncatingIfNeeded: c >> 24)
    }
    public var painted: Bool { a != 0 }
}

/// Result of a primary pointer DOWN against the open overlays.
public struct TopLayerPress: Equatable, Sendable {
    public enum Outcome: Equatable, Sendable {
        /// No overlay claims the press: normal hit-testing.
        case none
        /// Inside an open overlay (or on an active anchor): normal hit-testing.
        case inside
        /// Dispatch a non-bubbling `close` to every dismissed overlay, one batch.
        case lightDismiss
        /// Outside a modal without `LIGHT_DISMISS`: the press is swallowed.
        case blockedByModal
    }

    public let outcome: Outcome
    /// `.lightDismiss`: the backmost overlay to close.
    public let target: NodeId?
    /// The press must not reach anything below (a modal stopped it).
    public let modalBarrier: Bool

    public init(outcome: Outcome, target: NodeId?, modalBarrier: Bool) {
        self.outcome = outcome
        self.target = target
        self.modalBarrier = modalBarrier
    }

    public static let none = TopLayerPress(outcome: .none, target: nil, modalBarrier: false)
    public static let inside = TopLayerPress(outcome: .inside, target: nil, modalBarrier: false)
}

/// Tree containment `pressOutcome` needs: `isWithin(node, ancestor)` (inclusive). Anchors are the
/// items' `anchor_node_id`.
public protocol TopLayerTree {
    func isWithin(_ node: NodeId, _ ancestor: NodeId) -> Bool
}

/// Read-only policy view over open overlays in back-to-front order (see the file docs).
public struct TopLayerPolicy<Item: OverlayItemABI> {
    public let overlays: UnsafeBufferPointer<Item>
    /// The `topmost_modal` fact (`nil`: none).
    public let topmostModal: NodeId?
    /// The `close_target` fact: the overlay an unconsumed close request closes (`nil`: none).
    public let closeTarget: NodeId?

    public init(_ overlays: UnsafeBufferPointer<Item>, topmostModal: NodeId?, closeTarget: NodeId?) {
        self.overlays = overlays
        self.topmostModal = topmostModal
        self.closeTarget = closeTarget
    }

    public var isEmpty: Bool { overlays.isEmpty }

    public func find(_ id: NodeId) -> Item? {
        for ov in overlays where ov.node_id == id.raw { return ov }
        return nil
    }

    /// Paint index of the topmost modal overlay (the `topmostModal` fact); `overlays.count` when
    /// none. Overlays below it (and all non-overlay content) are inert.
    public var topmostModalIndex: Int {
        guard let modal = topmostModal else { return overlays.count }
        return overlays.lastIndex { $0.node_id == modal.raw } ?? overlays.count
    }

    /// Overlay `i` sits below the topmost modal (inert like the content); nothing is inert without one.
    public func isInert(_ i: Int) -> Bool {
        let modal = topmostModalIndex
        return modal < overlays.count && i < modal
    }

    /// Node `node` takes focus and input: everything without a modal, else only the topmost modal
    /// and the overlays above it (a popover opened inside the modal included).
    public func inActiveLayer<Tree: TopLayerTree>(_ node: NodeId, tree: Tree) -> Bool {
        let modal = topmostModalIndex
        guard modal < overlays.count else { return true }
        return overlays[modal...].contains { tree.isWithin(node, $0.nodeId) }
    }

    /// Primary pointer-down outcome at viewport `(x, y)` over native hit node `hit` (`nil`: none);
    /// `dismiss` receives every overlay to close, front to back (see the file docs).
    public func pressOutcome<Tree: TopLayerTree>(
        x: Float, y: Float, hit: NodeId?, tree: Tree, dismiss: (NodeId) -> Void = { _ in }
    ) -> TopLayerPress {
        func within(_ raw: UInt32) -> Bool { raw != 0 && hit.map { tree.isWithin($0, NodeId(raw: raw)) } ?? false }
        let modal = topmostModalIndex
        var from = overlays.count
        var barrier = false
        var inside = false
        for i in overlays.indices.reversed() {
            let ov = overlays[i]
            let contained = within(ov.node_id) || ov.contains(x: x, y: y)
            if i != modal && !ov.lightDismiss {
                inside = inside || contained  // a manual overlay: takes no part, stops nothing
                continue
            }
            if contained {
                inside = true
                break
            }
            if i == modal {
                barrier = !inside  // a press inside an overlay above the modal is in the active layer
                if ov.lightDismiss { from = i }
                break
            }
            if within(ov.anchor_node_id), let hit, inActiveLayer(hit, tree: tree) {
                inside = true
                break
            }
            from = i
        }
        guard from < overlays.count else {
            return TopLayerPress(outcome: barrier ? .blockedByModal : inside ? .inside : .none, target: nil,
                                 modalBarrier: barrier)
        }
        for i in (from..<overlays.count).reversed() where overlays[i].lightDismiss { dismiss(overlays[i].nodeId) }
        return TopLayerPress(outcome: .lightDismiss, target: overlays[from].nodeId, modalBarrier: barrier)
    }

    /// `true` when no two overlays share a node id (O(n^2) over the few open overlays).
    public static func idsUnique(_ overlays: UnsafeBufferPointer<Item>) -> Bool {
        for i in overlays.indices.dropFirst() {
            for j in 0..<i where overlays[i].node_id == overlays[j].node_id { return false }
        }
        return true
    }
}

fileprivate extension NodeId {
    /// A published node-id fact (`0`: none).
    init?(nonZero raw: UInt32) {
        guard raw != 0 else { return nil }
        self.init(raw: raw)
    }
}

public extension SceneReader {
    /// The top-layer policy over this scene's open overlays.
    var topLayer: TopLayerPolicy<View.OverlayItem> {
        TopLayerPolicy(overlays, topmostModal: NodeId(nonZero: facts.topmostModal),
                       closeTarget: NodeId(nonZero: facts.closeTarget))
    }
}

/// Scene-tree containment over a validated scene (generation-checked, bounded parent walks).
public struct SceneTopLayerTree<View: SceneViewABI>: TopLayerTree {
    public let scene: SceneReader<View>

    public init(_ scene: SceneReader<View>) { self.scene = scene }

    public func isWithin(_ node: NodeId, _ ancestor: NodeId) -> Bool {
        var id = node
        var hops = 0
        while !id.isNull, hops <= scene.nodeCapacity, let idx = scene.index(of: id) {
            if id == ancestor { return true }
            guard let row = scene.row(idx) else { return false }
            id = NodeId(raw: row.parent)
            hops += 1
        }
        return false
    }
}
