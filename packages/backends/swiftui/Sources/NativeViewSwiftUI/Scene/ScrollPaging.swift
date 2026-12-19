import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
#if canImport(UIKit) && !os(watchOS) && !os(tvOS)
import UIKit
#endif

public extension NvRuntimeTables {
    func wantsScrollSnap(_ i: Int) -> Bool {
        scroll.map { scene.hasEvent($0, forNode: i, eventsWord: NvTables.Scroll.eventsWord, bit: NvTables.Scroll.Listeners.snap) } ?? false
    }

    func wantsScrollPrepare(_ i: Int) -> Bool {
        scroll.map { scene.hasEvent($0, forNode: i, eventsWord: NvTables.Scroll.eventsWord, bit: NvTables.Scroll.Listeners.prepare) } ?? false
    }
}

/// Per-surface paging scroll settle tracker (drag release + debounced wheel/crown settle).
/// Never fires on programmatic `requested_scroll_seq` updates and cancels cleanly on detach/deinit.
final class NvScrollPagingState {
    static let wheelSettleDelayMs: Int = 60

    var dragSnapNode: NodeId?
    var pendingWheelNode: NodeId?
    var settleTimer: DispatchSourceTimer?
    var gestureOrigin: [NodeId: CGPoint] = [:]
    var lastRequestedSeq: [NodeId: UInt32] = [:]
    var lastSceneEpoch: UInt32?

    func cancelTimer() {
        settleTimer?.cancel()
        settleTimer = nil
    }

    func cancel(_ node: NodeId) {
        if pendingWheelNode == node {
            pendingWheelNode = nil
            cancelTimer()
        }
        if dragSnapNode == node {
            dragSnapNode = nil
        }
        gestureOrigin.removeValue(forKey: node)
    }

    func cancelAll() {
        pendingWheelNode = nil
        dragSnapNode = nil
        gestureOrigin.removeAll(keepingCapacity: true)
        cancelTimer()
    }

    func reset() {
        cancelAll()
        lastRequestedSeq.removeAll(keepingCapacity: true)
        lastSceneEpoch = nil
    }
}

extension NvSurfaceController {
    /// Node awaiting a debounced wheel/crown paging snap (`nil` when none).
    public var pendingScrollSnapNode: NodeId? { scrollPaging.pendingWheelNode }

    /// Synchronizes epoch and programmatic `requested_scroll_seq` changes after `store.sync()`,
    /// cancelling any stale pending snap when the app scrolls a container programmatically.
    func syncScrollPagingAfterFrame() {
        store.withTables { t in
            let epoch = t.scene.sceneEpoch
            if let prev = scrollPaging.lastSceneEpoch, prev != epoch {
                scrollPaging.reset()
            }
            scrollPaging.lastSceneEpoch = epoch
            guard let scroll = t.scroll else {
                scrollPaging.lastRequestedSeq.removeAll(keepingCapacity: true)
                return
            }
            var live: [NodeId: UInt32] = [:]
            for r in 0 ..< scroll.rowCount {
                guard let raw = scroll.owner(r) else { continue }
                let id = NodeId(raw: raw)
                guard let i = t.scene.index(of: id) else { continue }
                let seq = t.scrollRequestedSeq(i)
                live[id] = seq
                if let prevSeq = scrollPaging.lastRequestedSeq[id], prevSeq != seq {
                    scrollPaging.cancel(id)
                }
            }
            if let pending = scrollPaging.pendingWheelNode, live[pending] == nil {
                scrollPaging.cancel(pending)
            }
            if let drag = scrollPaging.dragSnapNode, live[drag] == nil {
                scrollPaging.cancel(drag)
            }
            scrollPaging.lastRequestedSeq = live
        }
    }

    /// Snapshot of a paging scroll container's offset and `requested_scroll_seq` before user input.
    struct PagingSnapshot {
        let id: NodeId
        let offset: CGPoint
        let requestedSeq: UInt32
    }

    /// Snapshots scroll containers with `keyboardDismissMode != .none` before a pointer-move drag.
    func captureKeyboardDismissScrollOffsets() -> [(id: NodeId, offset: CGPoint, requestedSeq: UInt32)] {
        store.withTables { t -> [(id: NodeId, offset: CGPoint, requestedSeq: UInt32)] in
            guard let scroll = t.scroll, scroll.rowCount > 0 else { return [] }
            var out: [(id: NodeId, offset: CGPoint, requestedSeq: UInt32)] = []
            for r in 0 ..< scroll.rowCount {
                guard let raw = scroll.owner(r) else { continue }
                let id = NodeId(raw: raw)
                guard let i = t.scene.index(of: id),
                      !t.isDisplayNone(i), !t.isSubtreeDisabled(i),
                      t.scrollKeyboardDismissMode(i) != .none_
                else { continue }
                out.append((id: id, offset: store.scrollOffset(for: id), requestedSeq: t.scrollRequestedSeq(i)))
            }
            return out
        } ?? []
    }

    /// Dismisses the iOS software keyboard when a user drag scrolls a container with `keyboardDismissMode` enabled.
    func dismissKeyboardIfScrolledOnDrag(before: [(id: NodeId, offset: CGPoint, requestedSeq: UInt32)]) {
        let scrolled = store.withTables { t -> Bool in
            for snap in before {
                guard let i = t.scene.index(of: snap.id),
                      !t.isDisplayNone(i), !t.isSubtreeDisabled(i),
                      t.scrollKeyboardDismissMode(i) != .none_,
                      t.scrollRequestedSeq(i) == snap.requestedSeq
                else { continue }
                let cur = store.scrollOffset(for: snap.id)
                if abs(cur.x - snap.offset.x) > 0.5 || abs(cur.y - snap.offset.y) > 0.5 {
                    return true
                }
            }
            return false
        } ?? false
        guard scrolled else { return }
        #if canImport(UIKit) && !os(watchOS) && !os(tvOS)
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        #endif
    }

    /// Snapshots current offsets and `requested_scroll_seq` of live enabled snap/paging scroll containers before user scroll input.
    func capturePagingOffsets() -> [PagingSnapshot] {
        store.withTables { t -> [PagingSnapshot] in
            guard let scroll = t.scroll, scroll.rowCount > 0 else { return [] }
            var out: [PagingSnapshot] = []
            for r in 0 ..< scroll.rowCount {
                guard let raw = scroll.owner(r) else { continue }
                let id = NodeId(raw: raw)
                guard let i = t.scene.index(of: id),
                      !t.isDisplayNone(i), t.hasScrollSnapOrPaging(i), !t.isSubtreeDisabled(i)
                else { continue }
                out.append(PagingSnapshot(id: id, offset: store.scrollOffset(for: id), requestedSeq: t.scrollRequestedSeq(i)))
            }
            return out
        } ?? []
    }

    func noteUserScrollMovement(before: [PagingSnapshot], forDrag: Bool, settleImmediately: Bool = false) {
        guard !before.isEmpty else { return }
        let moved: PagingSnapshot? = store.withTables { t -> PagingSnapshot? in
            for snap in before {
                guard let i = t.scene.index(of: snap.id),
                      !t.isDisplayNone(i), t.hasScrollSnapOrPaging(i), !t.isSubtreeDisabled(i),
                      t.scrollRequestedSeq(i) == snap.requestedSeq
                else { continue }
                let cur = store.scrollOffset(for: snap.id)
                if abs(cur.x - snap.offset.x) > 0.5 || abs(cur.y - snap.offset.y) > 0.5 {
                    return snap
                }
            }
            return nil
        } ?? nil
        guard let moved else { return }
        let id = moved.id
        if scrollPaging.gestureOrigin[id] == nil {
            scrollPaging.gestureOrigin[id] = moved.offset
        }
        if forDrag {
            if scrollPaging.pendingWheelNode == id {
                scrollPaging.pendingWheelNode = nil
                scrollPaging.cancelTimer()
            }
            scrollPaging.dragSnapNode = id
        } else if settleImmediately {
            _ = settleScrollSnap(id)
        } else {
            scheduleScrollSnap(id)
        }
    }

    /// Routes a wheel or trackpad scroll delta through the runtime scroll chain and arms paging
    /// settle when a paging container moved (`ended` settles immediately, e.g. trackpad gesture end).
    @discardableResult
    public func dispatchWheel(
        _ node: NodeId, delta: CGVector, timestampUs: UInt64? = nil, ended: Bool = false
    ) -> Bool {
        guard !node.isNull else { return false }
        let before = capturePagingOffsets()
        let ts = timestampUs ?? NvEvent.nowUs()
        var batch = EventBatchBuilder()
        swap(&batch, &inboundBatch)
        batch.clear()
        batch.pushWheel(surface: surfaceId, node: node.raw, timestamp: ts, deltaX: Float(delta.dx), deltaY: Float(delta.dy))
        let outcome = (try? batch.withRawBatch { try session.dispatchEx($0) })?.pointerOutcome ?? 0
        batch.clear()
        if inboundBatch.isEmpty { swap(&inboundBatch, &batch) }
        pump()
        let consumed = (outcome & UInt32(NV_POINTER_OUTCOME_CONSUMED)) != 0
        noteUserScrollMovement(before: before, forDrag: false, settleImmediately: ended)
        if ended, let pending = scrollPaging.pendingWheelNode {
            _ = settleScrollSnap(pending)
        }
        return consumed
    }

    /// Applies direct user scroll delta (e.g. watchOS Digital Crown) and schedules paging settle.
    public func dispatchUserScroll(_ node: NodeId, by delta: CGVector, timestampUs: UInt64? = nil) {
        let before = capturePagingOffsets()
        guard let offset = store.scroll(node, by: delta) else { return }
        let content = store.withTables { t -> CGSize in
            guard let i = t.scene.index(of: node) else { return .zero }
            return t.scrollContentSize(i)
        } ?? .zero
        dispatchEvent(NvEvent(
            surfaceId: surfaceId, nodeId: node.raw, timestampUs: timestampUs ?? NvEvent.nowUs(), kind: .scroll,
            payload: .scroll(x: Float(offset.x), y: Float(offset.y), contentWidth: Float(content.width), contentHeight: Float(content.height))
        ))
        noteUserScrollMovement(before: before, forDrag: false)
    }

    /// Arms or resets the wheel/crown settle debounce timer for paging container `node`.
    public func scheduleScrollSnap(_ node: NodeId, delayMs: Int = 60) {
        scrollPaging.cancelTimer()
        scrollPaging.pendingWheelNode = node
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now() + .milliseconds(max(1, delayMs)), leeway: .milliseconds(1))
        timer.setEventHandler { [weak self] in
            guard let self, self.scrollPaging.settleTimer === timer else { return }
            _ = self.settlePendingScrollSnap()
        }
        scrollPaging.settleTimer = timer
        timer.resume()
    }

    /// Settles any pending debounced wheel/crown paging container immediately.
    @discardableResult
    public func settlePendingScrollSnap() -> Bool {
        guard let node = scrollPaging.pendingWheelNode else { return false }
        return settleScrollSnap(node)
    }

    /// Snaps scroll container `node` to its resolved item-level snap target (or viewport-multiple page
    /// for legacy `paging`) and emits `NV_SCROLL_EVENT_SNAP` via `EventBatchBuilder.pushScrollSnap`
    /// with 0-based `itemIndexPlusOne` when subscribed and subtree-enabled.
    @discardableResult
    public func settleScrollSnap(_ node: NodeId) -> Bool {
        let origin = scrollPaging.gestureOrigin[node]
        scrollPaging.cancel(node)
        guard !node.isNull else { return false }
        let resolved = store.withTables { t -> (snap: NvSceneScrollSnapResult, cur: CGPoint, content: CGSize, seq: UInt32, hasItemSnap: Bool, paging: Bool)? in
            guard let i = t.scene.index(of: node), !t.isDisplayNone(i),
                  t.isScroll(i), t.hasScrollSnapOrPaging(i), !t.isSubtreeDisabled(i)
            else { return nil }
            let box = t.rect(i)
            let content = t.scrollContentSize(i)
            let cur = store.scrollOffset(for: node)
            let start = origin ?? cur
            let snap = Self.resolveSceneScrollSnap(
                tables: t, containerIdx: i, box: box, content: content,
                current: start, projected: cur
            )
            return (snap, cur, content, t.scrollRequestedSeq(i), t.scrollSnapAxis(i) != .none_, t.scrollPaging(i))
        } ?? nil
        guard let info = resolved else { return false }
        let cw = Float(info.content.width), ch = Float(info.content.height)
        let curX = Float(info.cur.x), curY = Float(info.cur.y)
        var finalX = info.snap.x, finalY = info.snap.y
        var acted = false
        if abs(info.snap.x - curX) > 0.5 || abs(info.snap.y - curY) > 0.5 {
            if let moved = store.scroll(node, by: CGVector(dx: CGFloat(info.snap.x - curX), dy: CGFloat(info.snap.y - curY))) {
                finalX = Float(moved.x)
                finalY = Float(moved.y)
            }
            let ts = NvEvent.nowUs()
            dispatchBatch { $0.pushScroll(surface: surfaceId, node: node.raw, timestamp: ts, x: finalX, y: finalY, contentWidth: cw, contentHeight: ch) }
            acted = true
        }
        let shouldEmitSnap = store.withTables { t -> Bool in
            guard let i = t.scene.index(of: node), !t.isDisplayNone(i) else { return false }
            let activeSnap = info.paging || (info.hasItemSnap && info.snap.snapped)
            return t.isScroll(i) && activeSnap && t.wantsScrollSnap(i) && !t.isSubtreeDisabled(i)
                && t.scrollRequestedSeq(i) == info.seq
        } ?? false
        if shouldEmitSnap {
            let ts = NvEvent.nowUs()
            let idxPlusOne = info.snap.itemIndexPlusOne
            dispatchBatch { $0.pushScrollSnap(surface: surfaceId, node: node.raw, timestamp: ts, x: finalX, y: finalY, contentWidth: cw, contentHeight: ch, itemIndexPlusOne: idxPlusOne) }
            acted = true
        }
        return acted
    }

    private static func forEachSnapChild(
        tables t: NvRuntimeTables, containerIdx: Int, _ body: (Int, NvScrollSnapAlign, NvScrollSnapStop, UInt32) -> Void
    ) {
        guard let rootKids = t.scene.children(of: containerIdx) else { return }
        var stack: [(ids: UnsafeBufferPointer<UInt32>, pos: Int)] = [(rootKids, 0)]
        var snapIdx: UInt32 = 0
        while !stack.isEmpty {
            let topIdx = stack.count - 1
            if stack[topIdx].pos >= stack[topIdx].ids.count {
                stack.removeLast()
                continue
            }
            let raw = stack[topIdx].ids[stack[topIdx].pos]
            stack[topIdx].pos += 1
            guard let idx = t.scene.index(of: NodeId(raw: raw)), !t.isDisplayNone(idx) else { continue }
            if t.isDisplayContents(idx) {
                if stack.count < 16, let grand = t.scene.children(of: idx), !grand.isEmpty {
                    stack.append((grand, 0))
                }
                continue
            }
            let align = t.scrollSnapAlign(idx)
            if align == .none_ { continue }
            body(idx, align, t.scrollSnapStop(idx), snapIdx)
            snapIdx += 1
        }
    }

    private static func resolveSceneScrollSnap(
        tables t: NvRuntimeTables, containerIdx i: Int, box: CGRect, content: CGSize,
        current: CGPoint, projected: CGPoint
    ) -> NvSceneScrollSnapResult {
        let vw = Float(box.width), vh = Float(box.height)
        let cw = Float(content.width), ch = Float(content.height)
        let maxX = max(0, cw - vw), maxY = max(0, ch - vh)
        let curX = min(max(Float(current.x), 0), maxX), curY = min(max(Float(current.y), 0), maxY)
        let projX = min(max(Float(projected.x), 0), maxX), projY = min(max(Float(projected.y), 0), maxY)
        let axes = t.scrollAxes(i)
        let allowX = axes == .horizontal || axes == .both
        let allowY = axes == .vertical || axes == .both
        let snapAxis = t.scrollSnapAxis(i)

        if snapAxis == .none_ {
            guard t.scrollPaging(i) else {
                return NvSceneScrollSnapResult(x: projX, y: projY, snappedX: false, snappedY: false, itemIndexPlusOne: 0)
            }
            let p = NvPagingSnapTarget.resolve(axes: axes, x: projX, y: projY, viewportW: vw, viewportH: vh, contentW: cw, contentH: ch)
            return NvSceneScrollSnapResult(x: p.x, y: p.y, snappedX: allowX && vw > 0, snappedY: allowY && vh > 0, itemIndexPlusOne: 0)
        }

        let strictness = t.scrollSnapStrictness(i)
        let pad = t.scrollPadding(i)
        let isRtl = t.effectiveIsRtl(i)
        let snapX = allowX && (snapAxis == .x || snapAxis == .both)
        let snapY = allowY && (snapAxis == .y || snapAxis == .both)

        var outX = projX, outY = projY
        var resX: NvItemSnapAxisResult? = nil
        var resY: NvItemSnapAxisResult? = nil

        if snapX && vw > 0 {
            let p = NvItemSnapAxisParams(
                currentOffset: curX, projectedOffset: projX, velocity: projX - curX,
                viewport: vw, minOffset: 0, maxOffset: maxX,
                padStart: pad.left, padEnd: pad.right, strictness: strictness, isRtl: isRtl
            )
            resX = nvResolveItemSnapAxis(params: p) { emit in
                forEachSnapChild(tables: t, containerIdx: i) { cidx, align, stop, itemIdx in
                    let cr = t.rect(cidx)
                    emit(NvItemSnapSpan(start: Float(cr.minX - box.minX), extent: Float(cr.width), align: align, stop: stop, index: itemIdx))
                }
            }
            if let r = resX { outX = r.offset }
        }

        if snapY && vh > 0 {
            let p = NvItemSnapAxisParams(
                currentOffset: curY, projectedOffset: projY, velocity: projY - curY,
                viewport: vh, minOffset: 0, maxOffset: maxY,
                padStart: pad.top, padEnd: pad.bottom, strictness: strictness, isRtl: false
            )
            resY = nvResolveItemSnapAxis(params: p) { emit in
                forEachSnapChild(tables: t, containerIdx: i) { cidx, align, stop, itemIdx in
                    let cr = t.rect(cidx)
                    emit(NvItemSnapSpan(start: Float(cr.minY - box.minY), extent: Float(cr.height), align: align, stop: stop, index: itemIdx))
                }
            }
            if let r = resY { outY = r.offset }
        }

        let idxPlusOne: UInt32
        if let rx = resX, resY == nil || abs(projX - curX) >= abs(projY - curY) {
            idxPlusOne = rx.itemIndex + 1
        } else if let ry = resY {
            idxPlusOne = ry.itemIndex + 1
        } else {
            idxPlusOne = 0
        }
        return NvSceneScrollSnapResult(x: outX, y: outY, snappedX: resX != nil, snappedY: resY != nil, itemIndexPlusOne: idxPlusOne)
    }
}
