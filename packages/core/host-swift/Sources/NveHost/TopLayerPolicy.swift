// NVE host runtime: the one top-layer overlay policy every Swift host (AppKit / UIKit via
// apple-common's C++ mirror `nve/host/top_layer_policy.hpp`, SwiftUI here) reads instead of
// re-deriving it per host. Same semantics as the C++ header, query for query.
//
// Input: the open top-layer overlays in back-to-front paint order (`SceneReader.overlays`,
// validated at ingress, duplicate node ids rejected). Every query is allocation-free and
// O(open overlays) (`pressOutcome`: plus O(depth) `TopLayerTree` walks).
//
// - `topmostModal`: the modal barrier. Content outside it (and outside overlays painted above it)
//   is inert: non-targetable, non-focusable, hidden from accessibility, never disabled.
// - `topmostCloseRequestTarget`: the overlay the runtime closes for an unconsumed `Escape` /
//   `GoBack` ([INV:close-request-single-path]). Hosts never send `close` for those keys; a host
//   that must answer synchronously whether it consumed the key consumes it iff this is non-nil and
//   forwards the `KeyDown` like any other key.
// - `pressOutcome(at:hit:tree:)`: primary pointer DOWN light-dismiss, exactly the skia-shell
//   reference: front to back, a press inside an overlay (hit node within it, or inside its rect)
//   stops; a modal stops (closing itself when `LIGHT_DISMISS`, blocking the press either way); a
//   non-modal `LIGHT_DISMISS` overlay closes unless the press is on its anchor and lets the press
//   through; any other overlay is skipped.

/// A key whose unconsumed `KeyDown` is the runtime's close request: hosts dispatch it to the app
/// even when no node listens for keys (the focused node, else the root).
public func isCloseRequestKey(_ key: String) -> Bool { key == "Escape" || key == "GoBack" }

public extension OverlayItemABI {
    /// The overlay blocks input to everything painted below it (modal barrier or backdrop scrim).
    var blocksInput: Bool { isModal || hasBackdropScrim }
    /// Scrim color as straight-alpha channels (`backdrop_color` is RGBA8888 `r | g<<8 | b<<16 | a<<24`).
    var scrimColor: ScrimColor { ScrimColor(rgba: backdrop_color) }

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
}

/// Result of a primary pointer DOWN against the open overlays.
public struct TopLayerPress: Equatable, Sendable {
    public enum Outcome: Equatable, Sendable {
        /// No overlay claims the press: normal hit-testing.
        case none
        /// Inside an open overlay: normal hit-testing.
        case inside
        /// Dispatch a non-bubbling `close` to `target`.
        case lightDismiss
        /// Outside a modal without `LIGHT_DISMISS`: the press is swallowed.
        case blockedByModal
    }

    public let outcome: Outcome
    /// `.lightDismiss`: the overlay to close.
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

/// Tree containment `pressOutcome` needs: `isWithin(node, ancestor)` (inclusive) and
/// `isWithinAnchor(node, overlay)` (the node is the overlay's anchor or inside it).
public protocol TopLayerTree {
    func isWithin(_ node: NodeId, _ ancestor: NodeId) -> Bool
    func isWithinAnchor(_ node: NodeId, overlay: NodeId) -> Bool
}

/// Read-only policy view over open overlays in back-to-front order (see the file docs).
public struct TopLayerPolicy<Item: OverlayItemABI> {
    public let overlays: UnsafeBufferPointer<Item>

    public init(_ overlays: UnsafeBufferPointer<Item>) { self.overlays = overlays }

    public var isEmpty: Bool { overlays.isEmpty }

    public func find(_ id: NodeId) -> Item? {
        for ov in overlays where ov.node_id == id.raw { return ov }
        return nil
    }

    /// Paint index of the topmost modal overlay; `overlays.count` when none. Overlays below it
    /// (and all non-overlay content) are inert.
    public var topmostModalIndex: Int { overlays.lastIndex { $0.isModal } ?? overlays.count }

    public var topmostModal: NodeId? {
        let i = topmostModalIndex
        return i < overlays.count ? overlays[i].nodeId : nil
    }

    /// Overlay `i` sits below the topmost modal (inert like the content); nothing is inert without one.
    public func isInert(_ i: Int) -> Bool {
        let modal = topmostModalIndex
        return modal < overlays.count && i < modal
    }

    /// The overlay an unconsumed close request closes (front to back, the first modal or
    /// `CLOSE_ON_ESCAPE` overlay owns it; it closes only with `CLOSE_ON_ESCAPE`), `nil` when none.
    public var topmostCloseRequestTarget: NodeId? {
        for ov in overlays.reversed() where ov.isModal || ov.closeOnEscape {
            return ov.closeOnEscape ? ov.nodeId : nil
        }
        return nil
    }

    /// Primary pointer-down outcome at viewport `(x, y)` over native hit node `hit` (`nil`: none).
    public func pressOutcome<Tree: TopLayerTree>(x: Float, y: Float, hit: NodeId?, tree: Tree) -> TopLayerPress {
        for ov in overlays.reversed() {
            let id = ov.nodeId
            if let hit, tree.isWithin(hit, id) { return .inside }
            if ov.contains(x: x, y: y) { return .inside }
            if ov.isModal {
                return ov.lightDismiss
                    ? TopLayerPress(outcome: .lightDismiss, target: id, modalBarrier: true)
                    : TopLayerPress(outcome: .blockedByModal, target: nil, modalBarrier: true)
            }
            if ov.lightDismiss {
                if let hit, tree.isWithinAnchor(hit, overlay: id) { return .none }
                return TopLayerPress(outcome: .lightDismiss, target: id, modalBarrier: false)
            }
        }
        return .none
    }

    /// `true` when no two overlays share a node id (O(n^2) over the few open overlays).
    public static func idsUnique(_ overlays: UnsafeBufferPointer<Item>) -> Bool {
        for i in overlays.indices.dropFirst() {
            for j in 0..<i where overlays[i].node_id == overlays[j].node_id { return false }
        }
        return true
    }
}

public extension SceneReader {
    /// The top-layer policy over this scene's open overlays.
    var topLayer: TopLayerPolicy<View.OverlayItem> { TopLayerPolicy(overlays) }
}

/// Scene-tree containment over a validated scene (generation-checked, bounded parent walks).
/// Anchors resolve from the item's anchor node once the ABI publishes it; until then no press is
/// treated as on an anchor.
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

    public func isWithinAnchor(_ node: NodeId, overlay: NodeId) -> Bool { false }
}

/// Modal focus bookkeeping: remembers the element focused when each modal opened (its opener) and
/// hands it back when that modal closes, nested modals included. Call `update` after every sync
/// with the synced overlays and the focus before the host moves it.
public struct ModalFocusRestore: Sendable {
    private struct Entry: Sendable {
        let modal: NodeId
        let opener: NodeId?
    }

    private var stack: [Entry] = []

    public init() {}

    /// Node focus returns to (`nil`: leave focus alone).
    public mutating func update<Item>(_ policy: TopLayerPolicy<Item>, focused: NodeId?) -> NodeId? {
        var restore: NodeId?
        while let top = stack.last {
            if let ov = policy.find(top.modal), ov.isModal { break }
            restore = top.opener
            stack.removeLast()
        }
        if let modal = policy.topmostModal, stack.last?.modal != modal {
            // A modal replacing a closed one in the same frame inherits its opener.
            stack.append(Entry(modal: modal, opener: restore ?? focused))
            restore = nil
        }
        return restore
    }

    /// The opener focus returns to when the topmost tracked modal closes.
    public var opener: NodeId? { stack.last?.opener }

    public mutating func clear() { stack.removeAll(keepingCapacity: true) }
}
