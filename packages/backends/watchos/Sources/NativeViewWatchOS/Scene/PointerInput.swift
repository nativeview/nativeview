import CNvAbi
import SwiftUI
import NativeViewHost

/// Raw pointer input of a scene canvas (Rank 5 P5b): every OS contact goes to the core pointer
/// stage as an untargeted raw sample (`push_pointer_raw`), which alone runs the top-layer press,
/// hit testing, W3C capture, `:hover` / `:active`, `Press`, and the gesture arena (tap vs touch
/// scroll drag vs long-press context menu). The host keeps no slop, press or scroll state.
///
/// Sources, newest first: `SpatialEventGesture` (iOS 18 / macOS 15 / visionOS 1 / watchOS 11,
/// multi-touch), else a UIKit (multi-touch, pencil, iPad pointer) or AppKit (mouse) forwarding
/// view, else (watchOS 9-10) a single-contact `DragGesture`. Mouse hover comes from
/// `onContinuousHover`.
final class NvScenePointerForwarder {
    static let keepStreamMask = UInt32(NV_POINTER_OUTCOME_CLAIMED | NV_POINTER_OUTCOME_CONSUMED)
    private weak var controller: NvSurfaceController?
    /// Contacts the core has seen go down: platform contact key -> W3C pointer id and device.
    private var active: [AnyHashable: (id: UInt32, kind: Kind)] = [:]
    /// Contacts yielded to a native overlay control (`ownsNativePointer == true`).
    private var yielded: [AnyHashable: (id: UInt32, kind: Kind)] = [:]
    private var press = FocusPress()
    private var nextId: UInt32 = 2
    /// Trackpad gestures begun and not ended, and the focal point of their last sample.
    private var activeTrackpad: Set<InteractionEventId> = []
    private var trackpadPoint: CGPoint = .zero
    /// `true` once the core claims or consumes an active stream (stops enclosing scroll theft).
    private(set) var isClaimingStream = false

    init(_ controller: NvSurfaceController) { self.controller = controller }
    enum Kind {
        case mouse, pen, touch
        /// `nvPointerType*`.
        var code: UInt32 { self == .mouse ? nvPointerTypeMouse : (self == .pen ? nvPointerTypePen : nvPointerTypeTouch) }
    }
    static func w3cButtons(for button: Int) -> UInt16 { button == 2 ? 2 : (button == 1 ? 4 : 1) }

    /// Forwards one sample of contact `key`; first sample is down, `ended`/`cancelled` end it.
    @discardableResult
    func sample(_ key: AnyHashable, kind: Kind, at p: CGPoint, ended: Bool = false, cancelled: Bool = false,
                button: Int = 0, buttons: UInt16? = nil, pressure: CGFloat? = nil, timestampUs: UInt64? = nil) -> UInt32 {
        let time = timestampUs ?? EventRecord.nowUs()
        if let contact = yielded[key] {
            if ended || cancelled { yielded[key] = nil }
            let event: InteractionEventId = cancelled ? .pointerCancel : (ended ? .pointerUp : .pointerMove)
            return focusing(event, at: p, id: contact.id, kind: contact.kind, button: button, timestampUs: time) { 0 }
        }
        let (id, isNew): (UInt32, Bool) = {
            if let contact = active[key] { return (contact.id, false) }
            if kind == .mouse { return (1, true) }
            defer { nextId = nextId == UInt32.max - 1 ? 2 : nextId + 1 }
            return (nextId, true)
        }()
        let event: InteractionEventId
        if isNew {
            guard !ended && !cancelled else { return 0 }
            let isPrimary = button == 0 && (kind == .mouse || (active.isEmpty && yielded.isEmpty))
            if button == 0,
               controller?.shouldYieldRawPointer(at: p, isPrimary: isPrimary, timestampUs: time) == true
            {
                yielded[key] = (id, kind)
                return focusing(.pointerDown, at: p, id: id, kind: kind, button: button, timestampUs: time) { 0 }
            }
            active[key] = (id, kind); event = .pointerDown
        } else { event = cancelled ? .pointerCancel : (ended ? .pointerUp : .pointerMove) }
        if ended || cancelled { active[key] = nil }
        let mask: UInt16 = event == .pointerUp || event == .pointerCancel ? 0 : (buttons ?? Self.w3cButtons(for: button))
        let outcome = focusing(event, at: p, id: id, kind: kind, button: button, timestampUs: time) {
            send(event, at: p, id: id, kind: kind, button: button, buttons: mask, pressure: pressure, timestampUs: time)
        }
        if active.isEmpty { isClaimingStream = false } else if (outcome & Self.keepStreamMask) != 0 { isClaimingStream = true }
        return outcome
    }

    /// Lets the app have a sample (`deliver`, which returns the answer of the core), and moves the focus if it is a press
    /// (`FocusPress`).
    private func focusing(
        _ event: InteractionEventId, at p: CGPoint, id: UInt32, kind: Kind, button: Int, timestampUs: UInt64, deliver: () -> UInt32
    ) -> UInt32 {
        let sample = FocusPress.Sample(event, id: id, pointerType: kind.code, button: button, x: Float(p.x), y: Float(p.y),
                                       timestampUs: timestampUs)
        if press.before(sample) { controller?.focusOnPress(at: p) }
        // The app may take away what the mouse went down on, in answer to it.
        let underMouse = kind == .mouse && event == .pointerDown ? controller?.pressHit(at: p) : nil
        let outcome = deliver()
        if press.after(sample, outcome: outcome), let underMouse { controller?.focusOnPress(underMouse) }
        return outcome
    }

    func hover(_ p: CGPoint?) {
        guard !active.values.contains(where: { $0.kind == .mouse }),
              !yielded.values.contains(where: { $0.kind == .mouse })
        else { return }
        _ = send(p == nil ? .pointerLeave : .pointerMove, at: p ?? .zero, id: 1, kind: .mouse, button: 0, buttons: 0, pressure: nil, timestampUs: nil)
    }

    func cancelAll() {
        isClaimingStream = false
        press.clear()
        yielded.removeAll()
        for (_, c) in active { _ = send(.pointerCancel, at: .zero, id: c.id, kind: c.kind, button: 0, buttons: 0, pressure: nil, timestampUs: nil) }
        active.removeAll()
        let kinds = activeTrackpad
        activeTrackpad.removeAll()
        for kind in kinds.sorted(by: { $0.rawValue < $1.rawValue }) {
            _ = controller?.dispatchTrackpadRaw(kind, x: Float(trackpadPoint.x), y: Float(trackpadPoint.y),
                                                delta: kind == .magnify ? 1 : 0, phase: nvTrackpadPhaseCancelled)
        }
    }

    /// A contact or a trackpad gesture is in progress.
    var hasActiveStreams: Bool { !active.isEmpty || !yielded.isEmpty || !activeTrackpad.isEmpty }

    /// Forwards one OS trackpad sample: `.magnify` (`delta`: scale multiplier) or `.rotate`
    /// (`delta`: clockwise radians) at `p`, with its `nvTrackpadPhase*` value.
    @discardableResult
    func trackpad(_ event: InteractionEventId, at p: CGPoint, delta: Float, phase: UInt32, flags: EventFlags,
                  timestampUs: UInt64?) -> UInt32 {
        let terminal = phase == nvTrackpadPhaseEnded || phase == nvTrackpadPhaseCancelled
        if terminal { activeTrackpad.remove(event) }
        guard let outcome = controller?.dispatchTrackpadRaw(event, x: Float(p.x), y: Float(p.y), delta: delta, phase: phase,
                                                            flags: flags, timestampUs: timestampUs)
        else { return 0 }
        if !terminal { activeTrackpad.insert(event); trackpadPoint = p }
        return outcome
    }

    @discardableResult
    func scrollWheel(at p: CGPoint, delta: CGVector, timestampUs: UInt64?, ended: Bool) -> Bool {
        guard let controller else { return false }
        if let target = controller.store.scrollTarget(at: p) {
            return controller.dispatchWheel(target, delta: delta, timestampUs: timestampUs, ended: ended)
        }
        if ended { _ = controller.settlePendingScrollSnap() }
        return false
    }

    private func send(_ event: InteractionEventId, at p: CGPoint, id: UInt32, kind: Kind, button: Int, buttons: UInt16, pressure: CGFloat?, timestampUs: UInt64?) -> UInt32 {
        let ext = pressure.map { PointerExt(pressure: Float(min(max($0, 0), 1))) }
        return controller?.dispatchPointerRaw(event, x: Float(p.x), y: Float(p.y), pointerId: id, button: button, buttons: buttons, pointerType: UInt8(kind.code), ext: ext, timestampUs: timestampUs) ?? 0
    }
}

extension NvSurfaceController {
    /// Returns `true` when raw pointer-down at `point` should yield to a mounted native control
    /// overlay (`ownsNativePointer == true`), while preserving open modal barriers and
    /// light-dismissing non-modal popovers on primary press.
    internal func shouldYieldRawPointer(at point: CGPoint, isPrimary: Bool, timestampUs: UInt64? = nil) -> Bool {
        guard let hit = try? session.hitTestPainted(point), !hit.isNull else { return false }
        let decision: (yield: Bool, isLightDismiss: Bool, dismissIds: [NodeId])? = store.withTables { t in
            guard let idx = t.scene.index(of: hit),
                  let ov = t.registeredOverlayComponent(at: idx),
                  ov.component.ownsNativePointer(tables: t, table: ov.table, rowIndex: ov.row, nodeIndex: idx)
            else { return (false, false, []) }
            let policy = t.scene.topLayer
            if !policy.overlays.isEmpty {
                var closes: [NodeId] = []
                let press = policy.pressOutcome(
                    x: Float(point.x), y: Float(point.y), hit: hit, tree: SceneTopLayerTree(t.scene)
                ) { closes.append($0) }
                if press.outcome == .blockedByModal || press.modalBarrier {
                    return (false, false, [])
                }
                if press.outcome == .lightDismiss {
                    return (true, true, isPrimary ? closes : [])
                }
            }
            return (true, false, [])
        }
        guard let decision, decision.yield else { return false }
        if decision.isLightDismiss { dispatchClose(decision.dismissIds, timestampUs: timestampUs) }
        return true
    }

    @discardableResult
    public func dispatchPointerRaw(
        _ event: InteractionEventId, x: Float, y: Float, pointerId: UInt32, button: Int = 0, buttons: UInt16 = 0,
        pointerType: UInt8, ext: PointerExt? = nil, timestampUs: UInt64? = nil
    ) -> UInt32 {
        let canDragScroll = (event == .pointerDown || event == .pointerMove)
            && (buttons != 0 || pointerType == UInt8(nvPointerTypeTouch))
        let before = canDragScroll ? capturePagingOffsets() : []
        let dismissBefore = (event == .pointerMove && canDragScroll) ? captureKeyboardDismissScrollOffsets() : []
        var batch = EventBatchBuilder(); swap(&batch, &inboundBatch); batch.clear()
        batch.pushPointerRaw(surface: surfaceId, timestamp: timestampUs ?? EventRecord.nowUs(), event: event, x: x, y: y, pointerId: pointerId, flags: EventFlags().withPointerButton(UInt8(button & 7)), buttons: buttons, pointerType: pointerType, ext: ext)
        let outcome = (try? batch.withRawBatch { try session.dispatchEx($0) })?.pointerOutcome ?? 0
        batch.clear(); if inboundBatch.isEmpty { swap(&inboundBatch, &batch) }; pump()
        if !before.isEmpty { noteUserScrollMovement(before: before, forDrag: true) }
        if !dismissBefore.isEmpty { dismissKeyboardIfScrolledOnDrag(before: dismissBefore) }
        if (event == .pointerUp || event == .pointerCancel), let dragNode = scrollPaging.dragSnapNode {
            scrollPaging.dragSnapNode = nil
            _ = settleScrollSnap(dragNode)
        }
        return outcome
    }
}

extension NvSurfaceController {
    /// Dispatches one untargeted OS trackpad sample (`pushTrackpadRaw`): the core hit-tests its focal
    /// point, feeds the installed gesture engine and delivers `Magnify` / `Rotate` to a listening
    /// hit. Returns the `NV_POINTER_OUTCOME_*` bits, `nil` for a sample ingress would reject.
    @discardableResult
    public func dispatchTrackpadRaw(
        _ event: InteractionEventId, x: Float, y: Float, delta: Float, phase: UInt32, flags: EventFlags = [],
        timestampUs: UInt64? = nil
    ) -> UInt32? {
        var batch = EventBatchBuilder(); swap(&batch, &inboundBatch); batch.clear()
        let pushed = batch.pushTrackpadRaw(surface: surfaceId, timestamp: timestampUs ?? EventRecord.nowUs(), event: event,
                                           x: x, y: y, delta: delta, phase: phase, flags: flags)
        let outcome = pushed ? (try? batch.withRawBatch { try session.dispatchEx($0) })?.pointerOutcome ?? 0 : nil
        batch.clear(); if inboundBatch.isEmpty { swap(&inboundBatch, &batch) }
        if pushed { pump() }
        return outcome
    }
}

extension View {
    @ViewBuilder
    func nvScenePointerInput(_ forwarder: NvScenePointerForwarder, origin: CGPoint = .zero) -> some View {
        modifier(NvScenePointerInputModifier(forwarder: forwarder, origin: origin))
    }
}

private struct NvScenePointerInputModifier: ViewModifier {
    let forwarder: NvScenePointerForwarder; let origin: CGPoint
    @GestureState private var gestureActive = false
    private func shift(_ p: CGPoint) -> CGPoint { CGPoint(x: p.x + origin.x, y: p.y + origin.y) }

    func body(content: Content) -> some View {
        let base = content
            .onChange(of: gestureActive) { if !$0 { forwarder.cancelAll() } }
            .onDisappear { forwarder.cancelAll() }
        if #available(iOS 18, visionOS 2, watchOS 11, macOS 15, *) {
            base.gesture(SpatialEventGesture(coordinateSpace: .local).updating($gestureActive) { _, a, _ in a = true }
                .onChanged { Self.forward($0, forwarder, origin: origin, final: false) }
                .onEnded { Self.forward($0, forwarder, origin: origin, final: true) })
        } else {
            base.gesture(DragGesture(minimumDistance: 0, coordinateSpace: .local).updating($gestureActive) { _, a, _ in a = true }
                .onChanged { forwarder.sample(0, kind: .touch, at: shift($0.location), timestampUs: UInt64(max(0, $0.time.timeIntervalSince1970) * 1_000_000)) }
                .onEnded { forwarder.sample(0, kind: .touch, at: shift($0.location), ended: true, timestampUs: UInt64(max(0, $0.time.timeIntervalSince1970) * 1_000_000)) })
        }
    }

    @available(iOS 18, visionOS 2, watchOS 11, macOS 15, *)
    private static func forward(_ events: SpatialEventCollection, _ forwarder: NvScenePointerForwarder, origin: CGPoint, final: Bool) {
        for e in events {
            forwarder.sample(
                e.id, kind: .touch,
                at: CGPoint(x: e.location.x + origin.x, y: e.location.y + origin.y),
                ended: final || e.phase == .ended, cancelled: e.phase == .cancelled
            )
        }
    }
}
