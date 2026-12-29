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

/// A `TopLayerTree` that also knows which node ids are live, and which of them take the focus.
public protocol TopLayerFocusTree: TopLayerTree {
    func isLive(_ node: NodeId) -> Bool
    func isFocusable(_ node: NodeId) -> Bool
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
public struct SceneTopLayerTree<View: SceneViewABI>: TopLayerFocusTree {
    public let scene: SceneReader<View>

    public init(_ scene: SceneReader<View>) { self.scene = scene }

    public func isLive(_ node: NodeId) -> Bool { !node.isNull && scene.index(of: node) != nil }

    public func isFocusable(_ node: NodeId) -> Bool { scene.isFocusable(node) }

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

/// What a host does with focus after a sync (`OverlayFocusRestore.settle`), matching
/// `nv::host::OverlayFocusAction`.
public enum OverlayFocusAction: Equatable, Sendable {
    case keep
    case restore
    case trap
    case blur
}

public struct OverlayFocusStep: Equatable, Sendable {
    public let action: OverlayFocusAction
    public let node: NodeId

    public init(action: OverlayFocusAction = .keep, node: NodeId = .null) {
        self.action = action
        self.node = node
    }

    public static let keep = OverlayFocusStep(action: .keep, node: .null)
    public static let trap = OverlayFocusStep(action: .trap, node: .null)
    public static let blur = OverlayFocusStep(action: .blur, node: .null)
}

/// The last focus move of the engine (the `focus_target` / `focus_moves` facts), matching `nv::host::FocusMove`.
public struct FocusMove: Equatable, Sendable {
    /// The element the engine gave the focus to (`.null`: the focus moved on since).
    public let node: NodeId
    /// Another number after every move, odd when the element asked for the focus. Every scene epoch counts on its own.
    public let moves: UInt32
    public let epoch: UInt32

    public init(node: NodeId = .null, moves: UInt32 = 0, epoch: UInt32 = 0) {
        self.node = node
        self.moves = moves
        self.epoch = epoch
    }

    public var asked: Bool { moves & 1 != 0 }
}

/// Top-layer focus bookkeeping: remembers the element focused when each overlay opened (its opener)
/// and hands focus back to it when that overlay closes with focus inside (HTML dialog / popover
/// focus restore), nested overlays included; traps focus in the topmost modal; follows the focus
/// moves of the engine. Mirrors `nv::host::OverlayFocusRestore` identically.
public struct OverlayFocusRestore: Sendable {
    private struct Entry: Sendable {
        var overlay: NodeId
        var opener: NodeId
    }

    private var open: [Entry] = []
    private var closed: [Entry] = []
    private var focusedBefore: NodeId = .null
    private var epoch: UInt32 = 0
    private var moves: UInt32 = 0
    private var modal: NodeId = .null
    private var pending = false

    public init() {}

    /// The opener focus returns to when the topmost tracked overlay closes (`.null`: none).
    public var opener: NodeId { open.last?.opener ?? .null }

    public mutating func clear() {
        open.removeAll(keepingCapacity: true)
        closed.removeAll(keepingCapacity: true)
        focusedBefore = .null
        epoch = 0
        moves = 0
        modal = .null
        pending = false
    }

    public mutating func update<Item: OverlayItemABI>(_ policy: TopLayerPolicy<Item>, focusedBefore before: NodeId) {
        if !pending { focusedBefore = before }
        pending = true
        for i in open.indices.reversed() where policy.find(open[i].overlay) == nil {
            closed.append(open[i])
            open.remove(at: i)
        }
        for ov in policy.overlays where !open.contains(where: { $0.overlay == ov.nodeId }) {
            // One that closed and opens again before a `settle` keeps its opener.
            if let again = closed.firstIndex(where: { $0.overlay == ov.nodeId }) {
                open.append(closed.remove(at: again))
            } else {
                open.append(Entry(overlay: ov.nodeId, opener: focusedBefore))
            }
        }
    }

    /// The first that applies: an element that asked for the focus since the last call, the opener of an overlay that
    /// closed with the focus inside, and without an element that can have the focus any other focus move of the engine,
    /// or the trap of a modal. Without any focus, a modal only takes it when it opens.
    public mutating func settle<Item: OverlayItemABI, Tree: TopLayerFocusTree>(
        _ policy: TopLayerPolicy<Item>, focused: NodeId, tree: Tree, move: FocusMove
    ) -> OverlayFocusStep {
        let last = epoch
        epoch = move.epoch
        if last != 0 && last != epoch {  // no element of the last scene is one of this
            moves = 0
            modal = .null
            closed.removeAll(keepingCapacity: true)
            for i in open.indices { open[i].opener = .null }
        }
        func closedHolding(_ node: NodeId) -> Entry? {
            guard !node.isNull else { return nil }
            return closed.first { tree.isWithin(node, $0.overlay) }
        }
        func resolve(_ rawOpener: NodeId) -> NodeId {
            var opener = rawOpener
            for _ in 0...closed.count {
                guard let c = closedHolding(opener) else { break }
                opener = c.opener
            }
            return opener
        }
        for i in open.indices { open[i].opener = resolve(open[i].opener) }
        func usable(_ node: NodeId) -> Bool {
            !node.isNull && tree.isLive(node) && closedHolding(node) == nil && policy.inActiveLayer(node, tree: tree)
        }
        func takes(_ node: NodeId) -> Bool { usable(node) && tree.isFocusable(node) }
        let before = focusedBefore
        let held = closedHolding(before)
        let lost = held != nil || before.isNull || !tree.isLive(before)
        let opener = held.map { resolve($0.opener) } ?? closed.last.map { resolve($0.opener) } ?? .null
        let moved = moves != move.moves && takes(move.node)
        moves = move.moves
        let topmostModal = policy.topmostModal ?? .null
        let modalOpened = topmostModal != modal
        modal = topmostModal
        var step = OverlayFocusStep.keep
        if moved && move.asked {
            step = OverlayFocusStep(action: .restore, node: move.node)
        } else if !closed.isEmpty && lost && takes(opener) {
            step = OverlayFocusStep(action: .restore, node: opener)
        } else if moved && !takes(focused) {
            step = OverlayFocusStep(action: .restore, node: move.node)
        } else if !usable(focused) && (!focused.isNull || (!topmostModal.isNull && modalOpened)) {
            step = topmostModal.isNull ? .blur : .trap
        }
        if step.action == .restore && step.node == focused { step = .keep }
        pending = false
        focusedBefore = .null
        closed.removeAll(keepingCapacity: true)
        return step
    }
}

public extension SceneReader {
    /// Whether `node` is live (current generation) and focusable per the runtime's `focusable` fact.
    func isFocusable(_ node: NodeId) -> Bool {
        guard !node.isNull, let idx = index(of: node), idx > 0 else { return false }
        return facts.focusableAt(UInt32(idx)) != 0
    }

    /// Focus target (`.null` blurs) of a primary press on `hit` (the deepest painted node),
    /// matching `nativeview_engine::press_focus_target`: nearest focusable ancestor-or-self, or
    /// `current` unchanged when the walk meets `Interaction.keep_focus_on_press` first (the keeper
    /// itself never takes focus).
    func pressFocusTarget(hit: NodeId, current: NodeId) -> NodeId {
        let interaction = table(key: NvTables.Interaction.key)
        var cur = index(of: hit)
        var depth = 0
        while let idx = cur, idx > 0, depth < nodeCapacity {
            if let interaction, let row = tableRow(interaction, forNode: idx),
               interaction.bool(row, NvTables.Interaction.keepFocusOnPress) == true
            {
                return current
            }
            if facts.focusableAt(UInt32(idx)) != 0, let id = nodeId(at: idx) { return id }
            guard let nodeRow = row(idx), let next = index(of: NodeId(raw: nodeRow.parent)), next != idx else {
                return .null
            }
            cur = next
            depth += 1
        }
        return .null
    }
}
