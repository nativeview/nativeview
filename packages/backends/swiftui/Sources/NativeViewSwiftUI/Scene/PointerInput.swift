import CNvAbi
import SwiftUI
import NativeViewHost
#if canImport(UIKit)
import UIKit
#elseif canImport(AppKit)
import AppKit
#endif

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
    private var yielded: [AnyHashable: Kind] = [:]
    private var nextId: UInt32 = 2
    /// Trackpad gestures begun and not ended, and the focal point of their last sample.
    private var activeTrackpad: Set<InteractionEventId> = []
    private var trackpadPoint: CGPoint = .zero
    /// `true` once the core claims or consumes an active stream (stops enclosing scroll theft).
    private(set) var isClaimingStream = false

    init(_ controller: NvSurfaceController) { self.controller = controller }
    enum Kind { case mouse, pen, touch }
    static func w3cButtons(for button: Int) -> UInt16 { button == 2 ? 2 : (button == 1 ? 4 : 1) }

    /// Forwards one sample of contact `key`; first sample is down, `ended`/`cancelled` end it.
    @discardableResult
    func sample(_ key: AnyHashable, kind: Kind, at p: CGPoint, ended: Bool = false, cancelled: Bool = false,
                button: Int = 0, buttons: UInt16? = nil, pressure: CGFloat? = nil, timestampUs: UInt64? = nil) -> UInt32 {
        if yielded[key] != nil {
            if ended || cancelled { yielded[key] = nil }
            return 0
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
               controller?.shouldYieldRawPointer(at: p, isPrimary: isPrimary, timestampUs: timestampUs) == true
            {
                yielded[key] = kind
                if isPrimary { controller?.focusOnPress(at: p) }
                return 0
            }
            active[key] = (id, kind); event = .pointerDown
        } else { event = cancelled ? .pointerCancel : (ended ? .pointerUp : .pointerMove) }
        if ended || cancelled { active[key] = nil }
        let mask: UInt16 = event == .pointerUp || event == .pointerCancel ? 0 : (buttons ?? Self.w3cButtons(for: button))
        let isPrimaryDown = event == .pointerDown && button == 0 && (kind == .mouse || (active.count == 1 && yielded.isEmpty))
        let outcome = send(event, at: p, id: id, kind: kind, button: button, buttons: mask, pressure: pressure, timestampUs: timestampUs)
        if active.isEmpty { isClaimingStream = false } else if (outcome & Self.keepStreamMask) != 0 { isClaimingStream = true }
        if isPrimaryDown && (outcome & UInt32(NV_POINTER_OUTCOME_MODAL_BARRIER)) == 0 { controller?.focusOnPress(at: p) }
        return outcome
    }

    func hover(_ p: CGPoint?) {
        guard !active.values.contains(where: { $0.kind == .mouse }),
              !yielded.values.contains(.mouse)
        else { return }
        _ = send(p == nil ? .pointerLeave : .pointerMove, at: p ?? .zero, id: 1, kind: .mouse, button: 0, buttons: 0, pressure: nil, timestampUs: nil)
    }

    func cancelAll() {
        isClaimingStream = false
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
        let code: UInt32 = kind == .mouse ? nvPointerTypeMouse : (kind == .pen ? nvPointerTypePen : nvPointerTypeTouch)
        let ext = pressure.map { PointerExt(pressure: Float(min(max($0, 0), 1))) }
        return controller?.dispatchPointerRaw(event, x: Float(p.x), y: Float(p.y), pointerId: id, button: button, buttons: buttons, pointerType: UInt8(code), ext: ext, timestampUs: timestampUs) ?? 0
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
        batch.pushPointerRaw(surface: surfaceId, timestamp: timestampUs ?? NvEvent.nowUs(), event: event, x: x, y: y, pointerId: pointerId, flags: EventFlags().withPointerButton(UInt8(button & 7)), buttons: buttons, pointerType: pointerType, ext: ext)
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
        let pushed = batch.pushTrackpadRaw(surface: surfaceId, timestamp: timestampUs ?? NvEvent.nowUs(), event: event,
                                           x: x, y: y, delta: delta, phase: phase, flags: flags)
        let outcome = pushed ? (try? batch.withRawBatch { try session.dispatchEx($0) })?.pointerOutcome ?? 0 : nil
        batch.clear(); if inboundBatch.isEmpty { swap(&inboundBatch, &batch) }
        if pushed { pump() }
        return outcome
    }
}

#if os(macOS)
/// AppKit trackpad gestures as raw `Magnify` / `Rotate` samples.
enum NvAppKitTrackpad {
    /// `nvTrackpadPhase*` of an AppKit gesture phase (`nil`: not a sample to forward).
    static func phase(_ phase: NSEvent.Phase) -> UInt32? {
        switch phase {
        case .began: return nvTrackpadPhaseBegan
        case .changed: return nvTrackpadPhaseChanged
        case .ended: return nvTrackpadPhaseEnded
        case .cancelled: return nvTrackpadPhaseCancelled
        default: return nil
        }
    }

    /// `Magnify` multiplier of AppKit `magnification` (additive): `1 + m`, at least `1e-4`; a
    /// non-finite or out-of-`Float`-range value becomes NaN (refused at ingress).
    static func scale(magnification m: CGFloat) -> Float {
        let s = Double(1 + m)
        guard s.isFinite, abs(s) <= Double(Float.greatestFiniteMagnitude) else { return .nan }
        return max(Float(s), 1e-4)
    }

    /// Clockwise radians of AppKit `rotation` (counter-clockwise degrees).
    static func radians(rotation degrees: Float) -> Float { -degrees * .pi / 180 }

    /// `MOD_*` flags of AppKit modifier flags (Command is `META`).
    static func flags(_ m: NSEvent.ModifierFlags) -> EventFlags {
        .fromModifiers(meta: m.contains(.command), ctrl: m.contains(.control), shift: m.contains(.shift), alt: m.contains(.option))
    }
}
#endif

extension View {
    @ViewBuilder
    func nvScenePointerInput(_ forwarder: NvScenePointerForwarder, origin: CGPoint = .zero) -> some View {
        #if os(tvOS)
        self
        #else
        modifier(NvScenePointerInputModifier(forwarder: forwarder, origin: origin))
        #endif
    }
}

#if !os(tvOS)
private struct NvScenePointerInputModifier: ViewModifier {
    let forwarder: NvScenePointerForwarder; let origin: CGPoint
    @GestureState private var gestureActive = false
    private func shift(_ p: CGPoint) -> CGPoint { CGPoint(x: p.x + origin.x, y: p.y + origin.y) }

    func body(content: Content) -> some View {
        #if os(watchOS)
        let hovering = content
            .onChange(of: gestureActive) { if !$0 { forwarder.cancelAll() } }.onDisappear { forwarder.cancelAll() }
        #else
        let hovering = content
            .onContinuousHover(coordinateSpace: .local) { if case .active(let p) = $0 { forwarder.hover(shift(p)) } else { forwarder.hover(nil) } }
            .onChange(of: gestureActive) { if !$0 { forwarder.cancelAll() } }.onDisappear { forwarder.cancelAll() }
        #endif
        #if os(macOS)
        hovering.overlay(NvPointerForwardingView(forwarder: forwarder, origin: origin))
        #else
        if #available(iOS 18, visionOS 1, watchOS 11, *) {
            hovering.gesture(SpatialEventGesture(coordinateSpace: .local).updating($gestureActive) { _, a, _ in a = true }
                .onChanged { Self.forward($0, forwarder, origin: origin, final: false) }
                .onEnded { Self.forward($0, forwarder, origin: origin, final: true) })
        } else {
            #if canImport(UIKit) && !os(watchOS)
            hovering.overlay(NvPointerForwardingView(forwarder: forwarder, origin: origin))
            #else
            hovering.gesture(DragGesture(minimumDistance: 0, coordinateSpace: .local).updating($gestureActive) { _, a, _ in a = true }
                .onChanged { forwarder.sample(0, kind: .touch, at: shift($0.location), timestampUs: UInt64(max(0, $0.time.timeIntervalSince1970) * 1_000_000)) }
                .onEnded { forwarder.sample(0, kind: .touch, at: shift($0.location), ended: true, timestampUs: UInt64(max(0, $0.time.timeIntervalSince1970) * 1_000_000)) })
            #endif
        }
        #endif
    }

    @available(iOS 18, macOS 15, visionOS 1, watchOS 11, *)
    private static func forward(_ events: SpatialEventCollection, _ forwarder: NvScenePointerForwarder, origin: CGPoint, final: Bool) {
        for e in events { forwarder.sample(e.id, kind: kind(of: e.kind), at: CGPoint(x: e.location.x + origin.x, y: e.location.y + origin.y), ended: final || e.phase == .ended, cancelled: e.phase == .cancelled) }
    }

    @available(iOS 18, macOS 15, visionOS 1, watchOS 11, *)
    private static func kind(of kind: SpatialEventCollection.Event.Kind) -> NvScenePointerForwarder.Kind {
        #if os(watchOS)
        return .touch
        #else
        if kind == .pointer { return .mouse }
        #if os(iOS)
        if kind == .pencil { return .pen }
        #endif
        return .touch
        #endif
    }
}
#endif

#if canImport(UIKit) && !os(watchOS) && !os(tvOS)
/// UIKit fallback (iOS 16-17): multi-touch, Apple Pencil and the iPad pointer as raw samples.
struct NvPointerForwardingView: UIViewRepresentable {
    let forwarder: NvScenePointerForwarder
    var origin: CGPoint = .zero
    func makeUIView(context: Context) -> NvScenePointerUIView { NvScenePointerUIView(forwarder, origin: origin) }
    func updateUIView(_ view: NvScenePointerUIView, context: Context) { view.forwarder = forwarder; view.origin = origin }
    static func dismantleUIView(_ view: NvScenePointerUIView, coordinator: ()) { view.forwarder.cancelAll() }
}

/// A UIKit view over (part of) a scene canvas that hands every touch, Apple Pencil and iPad
/// pointer contact to the scene as raw pointer samples, at `origin` + the local point. Native
/// overlay views that must not swallow the scene's own input (a context-menu target) subclass it
/// and add their interaction.
open class NvScenePointerUIView: UIView {
    var forwarder: NvScenePointerForwarder
    /// Surface coordinates of this view's top-left corner.
    public var origin: CGPoint

    public init(controller: NvSurfaceController, origin: CGPoint = .zero) {
        forwarder = controller.scenePointers; self.origin = origin; super.init(frame: .zero)
        isMultipleTouchEnabled = true; backgroundColor = .clear
    }

    init(_ forwarder: NvScenePointerForwarder, origin: CGPoint) {
        self.forwarder = forwarder; self.origin = origin; super.init(frame: .zero)
        isMultipleTouchEnabled = true; backgroundColor = .clear
    }
    @available(*, unavailable) public required init?(coder: NSCoder) { fatalError("init(coder:) is unavailable") }

    /// Ends every contact this view's scene has in flight (call when the view goes away).
    public func cancelScenePointers() { forwarder.cancelAll() }

    override open func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool { !forwarder.isClaimingStream }
    private func forward(_ touches: Set<UITouch>, ended: Bool = false, cancelled: Bool = false) {
        for t in touches {
            let kind: NvScenePointerForwarder.Kind = t.type == .pencil ? .pen : (t.type == .indirectPointer ? .mouse : .touch)
            let pressure = t.maximumPossibleForce > 0 ? t.force / t.maximumPossibleForce : nil
            let tsUs = t.timestamp > 0 ? UInt64(t.timestamp * 1_000_000) : nil
            let p = t.location(in: self)
            forwarder.sample(ObjectIdentifier(t), kind: kind, at: CGPoint(x: p.x + origin.x, y: p.y + origin.y), ended: ended, cancelled: cancelled, pressure: kind == .mouse ? nil : pressure, timestampUs: tsUs)
        }
    }
    override open func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) { forward(touches) }
    override open func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) { forward(touches) }
    override open func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) { forward(touches, ended: true) }
    override open func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { forward(touches, cancelled: true) }
}
#elseif canImport(AppKit)
/// AppKit fallback (macOS 13-14): every mouse button as raw samples.
struct NvPointerForwardingView: NSViewRepresentable {
    let forwarder: NvScenePointerForwarder
    var origin: CGPoint = .zero
    func makeNSView(context: Context) -> NvScenePointerNSView { NvScenePointerNSView(forwarder, origin: origin) }
    func updateNSView(_ view: NvScenePointerNSView, context: Context) { view.forwarder = forwarder; view.origin = origin }
    static func dismantleNSView(_ view: NvScenePointerNSView, coordinator: ()) { view.cancelScenePointers() }
}

/// An AppKit view over (part of) a scene canvas that hands every mouse button, scroll wheel and
/// trackpad sample to the scene as raw input, at `origin` + the local point. A subclass that
/// returns a menu from `sceneContextMenu(for:)` shows it on a secondary click (right click or
/// control-click) instead; every other press still reaches the scene. `forwardsHover` also
/// forwards mouse movement (for views not under a SwiftUI hover modifier).
open class NvScenePointerNSView: NSView {
    var forwarder: NvScenePointerForwarder
    /// Surface coordinates of this view's top-left corner.
    public var origin: CGPoint
    public var forwardsHover = false { didSet { updateTrackingAreas() } }
    private var pressedMask: UInt16 = 0
    private var hoverArea: NSTrackingArea?

    public init(controller: NvSurfaceController, origin: CGPoint = .zero) {
        forwarder = controller.scenePointers; self.origin = origin; super.init(frame: .zero)
    }

    init(_ forwarder: NvScenePointerForwarder, origin: CGPoint) { self.forwarder = forwarder; self.origin = origin; super.init(frame: .zero) }
    @available(*, unavailable) public required init?(coder: NSCoder) { fatalError("init(coder:) is unavailable") }
    override open var isFlipped: Bool { true }

    /// The menu a secondary click opens (`nil`: the click goes to the scene).
    open func sceneContextMenu(for event: NSEvent) -> NSMenu? { nil }

    /// Ends every contact and button this view's scene has in flight (call when the view goes away).
    public func cancelScenePointers() { pressedMask = 0; forwarder.cancelAll() }

    override open func viewWillMove(toWindow newWindow: NSWindow?) {
        if newWindow == nil && (pressedMask != 0 || forwarder.hasActiveStreams) { pressedMask = 0; forwarder.cancelAll() }
        super.viewWillMove(toWindow: newWindow)
    }
    override open func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let hoverArea { removeTrackingArea(hoverArea); self.hoverArea = nil }
        guard forwardsHover else { return }
        let area = NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(area)
        hoverArea = area
    }
    private func point(_ e: NSEvent) -> CGPoint {
        let p = convert(e.locationInWindow, from: nil)
        return CGPoint(x: p.x + origin.x, y: p.y + origin.y)
    }
    private func forward(_ e: NSEvent, down: Bool = false, ended: Bool = false) {
        let button = e.buttonNumber == 1 ? 2 : (e.buttonNumber == 2 ? 1 : 0)
        let bit = NvScenePointerForwarder.w3cButtons(for: button)
        if down { pressedMask |= bit } else if ended { pressedMask &= ~bit }
        let tsUs = e.timestamp > 0 ? UInt64(e.timestamp * 1_000_000) : nil
        forwarder.sample(0, kind: .mouse, at: point(e), ended: ended && pressedMask == 0, button: button, buttons: pressedMask, timestampUs: tsUs)
    }
    /// Shows `sceneContextMenu(for:)` for a secondary click; `false`: no menu, forward it.
    private func popUpContextMenu(_ e: NSEvent) -> Bool {
        guard let menu = sceneContextMenu(for: e) else { return false }
        NSMenu.popUpContextMenu(menu, with: e, for: self)
        return true
    }
    override open func mouseDown(with e: NSEvent) {
        if e.modifierFlags.contains(.control), popUpContextMenu(e) { return }
        forward(e, down: true)
    }
    override open func mouseDragged(with e: NSEvent) { forward(e) }
    override open func mouseUp(with e: NSEvent) { forward(e, ended: true) }
    override open func rightMouseDown(with e: NSEvent) { if !popUpContextMenu(e) { forward(e, down: true) } }
    override open func rightMouseDragged(with e: NSEvent) { forward(e) }
    override open func rightMouseUp(with e: NSEvent) { forward(e, ended: true) }
    override open func otherMouseDown(with e: NSEvent) { forward(e, down: true) }
    override open func otherMouseDragged(with e: NSEvent) { forward(e) }
    override open func otherMouseUp(with e: NSEvent) { forward(e, ended: true) }
    override open func mouseMoved(with e: NSEvent) { if forwardsHover { forwarder.hover(point(e)) } }
    override open func mouseExited(with e: NSEvent) { if forwardsHover { forwarder.hover(nil) } }
    override open func magnify(with e: NSEvent) { if !forwardTrackpad(e, .magnify, delta: NvAppKitTrackpad.scale(magnification: e.magnification)) { super.magnify(with: e) } }
    override open func rotate(with e: NSEvent) { if !forwardTrackpad(e, .rotate, delta: NvAppKitTrackpad.radians(rotation: e.rotation)) { super.rotate(with: e) } }
    /// `true` when the core swallowed the sample (modal barrier, claimed or consumed stream).
    private func forwardTrackpad(_ e: NSEvent, _ event: InteractionEventId, delta: Float) -> Bool {
        guard let phase = NvAppKitTrackpad.phase(e.phase) else { return false }
        let tsUs = e.timestamp > 0 ? UInt64(e.timestamp * 1_000_000) : nil
        let outcome = forwarder.trackpad(event, at: point(e), delta: delta, phase: phase,
                                         flags: NvAppKitTrackpad.flags(e.modifierFlags), timestampUs: tsUs)
        return (outcome & (NvScenePointerForwarder.keepStreamMask | UInt32(NV_POINTER_OUTCOME_MODAL_BARRIER))) != 0
    }
    override open func scrollWheel(with e: NSEvent) {
        let scale: CGFloat = e.hasPreciseScrollingDeltas ? 1 : 40
        let delta = CGVector(dx: -e.scrollingDeltaX * scale, dy: -e.scrollingDeltaY * scale)
        let tsUs = e.timestamp > 0 ? UInt64(e.timestamp * 1_000_000) : nil
        let ended = e.phase == .ended || e.phase == .cancelled || e.momentumPhase == .ended
        if !forwarder.scrollWheel(at: point(e), delta: delta, timestampUs: tsUs, ended: ended) {
            super.scrollWheel(with: e)
        }
    }
}
#endif
