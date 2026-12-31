import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost

// MARK: - Focus, Close-Request Forwarding & Top-Layer Focus Restore

extension NvSurfaceController {
    func trackFocus(_ record: EventRecord) {
        switch record.interaction {
        case .focus: focusedNodeId = record.node
        case .blur where record.node == focusedNodeId: focusedNodeId = 0
        default: break
        }
    }

    /// Moves focus to `next` (`0` blurs), dispatching `Blur` / `Focus` in one batch when changed.
    func setFocusedNode(_ next: UInt32) {
        let prev = focusedNodeId
        guard next != prev else { return }
        focusedNodeId = next
        let ts = EventRecord.nowUs()
        dispatchBatch { batch in
            if prev != 0 { batch.pushBlur(surface: surfaceId, node: prev, timestamp: ts) }
            if next != 0 { batch.pushFocus(surface: surfaceId, node: next, timestamp: ts) }
        }
    }

    /// The deepest painted node at canvas-local `point` (`.null`: nothing is there, `nil`: nobody knows).
    func pressHit(at point: CGPoint) -> NodeId? { try? session.hitTestPainted(point) }

    /// Moves the focus for a press at canvas-local `point` that counts (`FocusPress`).
    public func focusOnPress(at point: CGPoint) {
        if let hit = pressHit(at: point) { focusOnPress(hit) }
    }

    /// Moves the focus for a press on `hit` by the rule of the engine (`SceneReader.pressFocusTarget`).
    func focusOnPress(_ hit: NodeId) {
        let current = NodeId(raw: focusedNodeId)
        let next: NodeId = hit.isNull
            ? .null
            : ((try? session.withScene { $0.pressFocusTarget(hit: hit, current: current) }) ?? current)
        setFocusedNode(next.raw)
    }

    /// After a scene sync: restores focus to a closed overlay's opener, traps focus into an opened
    /// modal, blurs focus left inside a closed overlay, or follows a focus move of the engine (`OverlayFocusRestore`).
    func settleOverlayFocus(focusedBefore: UInt32) {
        _ = try? session.withScene { overlayFocus.update($0.topLayer, focusedBefore: NodeId(raw: focusedBefore)) }
        focusSyncedAgain = true
        guard !settlingFocus else { return }  // a focus callback synced this frame: the outermost call settles it
        settlingFocus = true
        defer { settlingFocus = false }
        for _ in 0..<8 where focusSyncedAgain {
            focusSyncedAgain = false
            settleOverlayFocusOnce()
        }
    }

    private func settleOverlayFocusOnce() {
        let settled: OverlayFocusStep? = try? session.withScene { scene in
            overlayFocus.settle(
                scene.topLayer, focused: NodeId(raw: focusedNodeId), tree: SceneTopLayerTree(scene),
                move: FocusMove(
                    node: NodeId(raw: scene.facts.focusTarget), moves: scene.facts.focusMoves, epoch: scene.sceneEpoch
                )
            )
        }
        switch settled?.action ?? .keep {
        case .keep: return
        case .restore: setFocusedNode(settled!.node.raw)
        case .blur: setFocusedNode(0)
        case .trap:
            _ = traverseFocus(direction: UInt8(NV_FOCUS_DIR_FIRST), flags: UInt32(NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW))
            if focusedNodeId != 0 {
                let inActive = (try? session.withScene {
                    $0.topLayer.inActiveLayer(NodeId(raw: focusedNodeId), tree: SceneTopLayerTree($0))
                }) ?? false
                if !inActive { setFocusedNode(0) }
            }
        }
    }

    /// Forwards a DOWN (`down`; `isRepeat` for auto-repeat) or UP of key `key` as a plain key event
    /// to the focused node, else the root, so a focused control that handles it sees it first; the
    /// runtime closes the topmost escapable overlay when no node consumes a close-request key's
    /// first DOWN ([INV:close-request-single-path]); the host never sends `close` for it. Returns
    /// whether the event is consumed: decided on a close-request key's first DOWN from the
    /// `close_target` fact and kept for its repeats and UP (`CloseKeyPress`).
    @discardableResult
    public func forwardCloseKey(_ key: String, down: Bool, repeat isRepeat: Bool = false) -> Bool {
        let consumed: Bool
        if down {
            consumed = closeKeyPress.down(key, repeat: isRepeat, closeTarget: store.closeRequestTarget?.raw ?? 0)
        } else {
            let up = closeKeyPress.up(key)
            guard up.forward else { return false }  // an UP without a recorded DOWN is dropped
            consumed = up.consumed
        }
        let target = focusedNodeId != 0 ? focusedNodeId : NodeId.root.raw
        dispatchBatch {
            $0.pushKey(surface: surfaceId, node: target, timestamp: EventRecord.nowUs(),
                       event: down ? .keyDown : .keyUp, key: key, flags: isRepeat ? .modRepeat : [])
        }
        return consumed
    }

    /// One whole press of `key` (DOWN then UP) for platform actions without key events (tvOS
    /// Menu); returns whether it is consumed.
    @discardableResult
    public func forwardCloseKeyPress(_ key: String) -> Bool {
        let consumed = forwardCloseKey(key, down: true)
        forwardCloseKey(key, down: false)
        return consumed
    }

    /// Live node target for tvOS Siri Remote / gamepad key events (focused node, else root).
    public var tvRemoteTargetNodeId: UInt32 {
        focusedNodeId != 0 ? focusedNodeId : NodeId.root.raw
    }

    /// Dispatches one tvOS Siri Remote command targeting the live focused node (or root).
    public func dispatchTvRemoteCommand(_ command: NvTvRemoteCommand, timestampUs: UInt64 = EventRecord.nowUs()) {
        dispatchBatch {
            $0.pushKeyDown(surface: surfaceId, node: tvRemoteTargetNodeId, timestamp: timestampUs, key: command.keyName)
        }
    }

    /// Advances focus in `direction` (`NV_FOCUS_DIR_*`) through the runtime's unified
    /// `FocusTraversalPolicy`, dispatching `Blur`/`Focus` events and pumping when scroll-into-view
    /// moved a scroll container. Defaults to `NO_WRAP | SCROLL_INTO_VIEW` so embedded surfaces
    /// yield Tab at the boundary (blurring any previously focused node on exit) while modals still
    /// trap unconditionally. Returns `true` when focus moved or an active modal trapped Tab.
    @discardableResult
    public func traverseFocus(
        direction: UInt8,
        flags: UInt32 = UInt32(NV_FOCUS_TRAVERSE_NO_WRAP | NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW)
    ) -> Bool {
        guard let outcome = try? session.focusTraverse(
            current: NodeId(raw: focusedNodeId),
            direction: direction,
            flags: flags
        ) else {
            return false
        }
        if outcome.didScroll {
            pump()
        }
        let next = outcome.target.raw
        if next == 0 {
            if !outcome.isTrapped { setFocusedNode(0) }
            return outcome.isTrapped
        }
        setFocusedNode(next)
        return true
    }

    /// Handles a hardware `Tab` / `Shift+Tab` press via `traverseFocus` (`NO_WRAP` outside modals).
    @discardableResult
    public func handleTabKey(
        reverse: Bool,
        flags: UInt32 = UInt32(NV_FOCUS_TRAVERSE_NO_WRAP | NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW)
    ) -> Bool {
        let dir = UInt8(reverse ? NV_FOCUS_DIR_PREV : NV_FOCUS_DIR_NEXT)
        return traverseFocus(direction: dir, flags: flags)
    }

    /// Dispatches a `KeyDown` / `KeyUp` event for a native text control via `session.dispatchEx`,
    /// returning `true` iff `down && !composing` and the runtime returned
    /// `NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT`.
    @discardableResult
    public func dispatchKeyPreventDefault(
        nodeId: UInt32,
        down: Bool,
        key: String,
        code: String = "",
        flags: EventFlags = [],
        keyCode: UInt32 = 0,
        composing: Bool = false
    ) -> Bool {
        var batch = EventBatchBuilder()
        swap(&batch, &inboundBatch)
        batch.clear()
        let effectiveFlags = flags.union(.inTextInput).union(composing ? .composing : [])
        batch.pushKey(
            surface: surfaceId, node: nodeId, timestamp: EventRecord.nowUs(),
            event: down ? .keyDown : .keyUp, key: key, code: code,
            flags: effectiveFlags, keyCode: keyCode
        )
        let res = try? batch.withRawBatch { try session.dispatchEx($0) }
        batch.clear()
        if inboundBatch.isEmpty { swap(&inboundBatch, &batch) }
        pump()
        guard down, !composing, let disp = res?.disposition else { return false }
        return (disp & UInt32(NV_INPUT_DISPOSITION_MASK)) == UInt32(NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT)
    }
}
