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
    private var nextId: UInt32 = 2
    /// `true` once the core claims or consumes an active stream (stops enclosing scroll theft).
    private(set) var isClaimingStream = false

    init(_ controller: NvSurfaceController) { self.controller = controller }
    enum Kind { case mouse, pen, touch }
    static func w3cButtons(for button: Int) -> UInt16 { button == 2 ? 2 : (button == 1 ? 4 : 1) }

    /// Forwards one sample of contact `key`; first sample is down, `ended`/`cancelled` end it.
    @discardableResult
    func sample(_ key: AnyHashable, kind: Kind, at p: CGPoint, ended: Bool = false, cancelled: Bool = false,
                button: Int = 0, buttons: UInt16? = nil, pressure: CGFloat? = nil, timestampUs: UInt64? = nil) -> UInt32 {
        let (id, isNew): (UInt32, Bool) = {
            if let contact = active[key] { return (contact.id, false) }
            if kind == .mouse { return (1, true) }
            defer { nextId = nextId == UInt32.max - 1 ? 2 : nextId + 1 }
            return (nextId, true)
        }()
        let event: InteractionEventId
        if isNew {
            guard !ended && !cancelled else { return 0 }
            active[key] = (id, kind)
            event = .pointerDown
        } else { event = cancelled ? .pointerCancel : (ended ? .pointerUp : .pointerMove) }
        if ended || cancelled { active[key] = nil }
        let mask: UInt16 = event == .pointerUp || event == .pointerCancel ? 0 : (buttons ?? Self.w3cButtons(for: button))
        let isPrimaryDown = event == .pointerDown && button == 0 && (kind == .mouse || active.count == 1)
        let outcome = send(event, at: p, id: id, kind: kind, button: button, buttons: mask, pressure: pressure,
                           timestampUs: timestampUs)
        if active.isEmpty { isClaimingStream = false } else if (outcome & Self.keepStreamMask) != 0 { isClaimingStream = true }
        if isPrimaryDown && (outcome & UInt32(NV_POINTER_OUTCOME_MODAL_BARRIER)) == 0 {
            controller?.focusOnPress(at: p)
        }
        return outcome
    }

    /// Mouse hover (no button): moves `:hover`; `nil` = the mouse left the canvas.
    func hover(_ p: CGPoint?) {
        guard !active.values.contains(where: { $0.kind == .mouse }) else { return }
        _ = send(p == nil ? .pointerLeave : .pointerMove, at: p ?? .zero, id: 1, kind: .mouse, button: 0, buttons: 0,
                 pressure: nil, timestampUs: nil)
    }

    /// Cancels every active contact (the view went away or the OS took the gesture).
    func cancelAll() {
        isClaimingStream = false
        for (_, c) in active {
            _ = send(.pointerCancel, at: .zero, id: c.id, kind: c.kind, button: 0, buttons: 0, pressure: nil,
                     timestampUs: nil)
        }
        active.removeAll()
    }

    private func send(_ event: InteractionEventId, at p: CGPoint, id: UInt32, kind: Kind, button: Int, buttons: UInt16,
                      pressure: CGFloat?, timestampUs: UInt64?) -> UInt32 {
        let code: UInt32 = kind == .mouse ? nvPointerTypeMouse : (kind == .pen ? nvPointerTypePen : nvPointerTypeTouch)
        let ext = pressure.map { PointerExt(pressure: Float(min(max($0, 0), 1))) }
        return controller?.dispatchPointerRaw(event, x: Float(p.x), y: Float(p.y), pointerId: id,
                                              button: button, buttons: buttons, pointerType: UInt8(code), ext: ext,
                                              timestampUs: timestampUs) ?? 0
    }
}

extension NvSurfaceController {
    /// Dispatches one untargeted raw pointer sample to the core pointer stage (which runs the
    /// top-layer press, hit testing, capture, pseudo-states and the gesture arena) and pumps the
    /// runtime, returning the `NV_POINTER_OUTCOME_*` bits (`0` on failure).
    @discardableResult
    public func dispatchPointerRaw(
        _ event: InteractionEventId, x: Float, y: Float, pointerId: UInt32, button: Int = 0, buttons: UInt16 = 0,
        pointerType: UInt8, ext: PointerExt? = nil, timestampUs: UInt64? = nil
    ) -> UInt32 {
        var batch = EventBatchBuilder()
        swap(&batch, &inboundBatch)
        batch.clear()
        batch.pushPointerRaw(surface: surfaceId, timestamp: timestampUs ?? NvEvent.nowUs(), event: event, x: x, y: y,
                             pointerId: pointerId, flags: EventFlags().withPointerButton(UInt8(button & 7)),
                             buttons: buttons, pointerType: pointerType, ext: ext)
        let outcome = (try? batch.withRawBatch { try session.dispatchEx($0) })?.pointerOutcome ?? 0
        batch.clear()
        if inboundBatch.isEmpty { swap(&inboundBatch, &batch) }
        pump()
        return outcome
    }
}

extension View {
    /// Routes every contact on this view to the core pointer stage (see `NvScenePointerForwarder`).
    @ViewBuilder
    func nvScenePointerInput(_ forwarder: NvScenePointerForwarder) -> some View {
        #if os(tvOS)
        self
        #else
        modifier(NvScenePointerInputModifier(forwarder: forwarder))
        #endif
    }
}

#if !os(tvOS)
private struct NvScenePointerInputModifier: ViewModifier {
    let forwarder: NvScenePointerForwarder
    @GestureState private var gestureActive = false

    func body(content: Content) -> some View {
        let hovering = content
            .onContinuousHover(coordinateSpace: .local) { phase in
                if case .active(let p) = phase { forwarder.hover(p) } else { forwarder.hover(nil) }
            }
            .onChange(of: gestureActive) { if !$0 { forwarder.cancelAll() } }
            .onDisappear { forwarder.cancelAll() }
        #if os(macOS)
        // AppKit handles left/right/middle mouse buttons and OS `NSEvent.timestamp` across all
        // macOS versions (SwiftUI's `SpatialEventGesture` drops right/middle mouse clicks).
        hovering.overlay(NvPointerForwardingView(forwarder: forwarder))
        #else
        if #available(iOS 18, visionOS 1, watchOS 11, *) {
            hovering.gesture(
                SpatialEventGesture(coordinateSpace: .local)
                    .updating($gestureActive) { _, active, _ in active = true }
                    .onChanged { Self.forward($0, forwarder, final: false) }
                    .onEnded { Self.forward($0, forwarder, final: true) }
            )
        } else {
            #if canImport(UIKit) && !os(watchOS)
            hovering.overlay(NvPointerForwardingView(forwarder: forwarder))
            #else
            hovering.gesture(
                DragGesture(minimumDistance: 0, coordinateSpace: .local)
                    .updating($gestureActive) { _, active, _ in active = true }
                    .onChanged { forwarder.sample(0, kind: .touch, at: $0.location, timestampUs: UInt64(max(0, $0.time.timeIntervalSince1970) * 1_000_000)) }
                    .onEnded { forwarder.sample(0, kind: .touch, at: $0.location, ended: true, timestampUs: UInt64(max(0, $0.time.timeIntervalSince1970) * 1_000_000)) }
            )
            #endif
        }
        #endif
    }

    @available(iOS 18, macOS 15, visionOS 1, watchOS 11, *)
    private static func forward(_ events: SpatialEventCollection, _ forwarder: NvScenePointerForwarder, final: Bool) {
        for e in events {
            forwarder.sample(e.id, kind: kind(of: e.kind), at: e.location, ended: final || e.phase == .ended,
                             cancelled: e.phase == .cancelled)
        }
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
    func makeUIView(context: Context) -> View { View(forwarder) }
    func updateUIView(_ view: View, context: Context) { view.forwarder = forwarder }
    static func dismantleUIView(_ view: View, coordinator: ()) { view.forwarder.cancelAll() }

    final class View: UIView {
        var forwarder: NvScenePointerForwarder
        init(_ forwarder: NvScenePointerForwarder) {
            self.forwarder = forwarder; super.init(frame: .zero)
            isMultipleTouchEnabled = true; backgroundColor = .clear
        }
        @available(*, unavailable) required init?(coder: NSCoder) { fatalError("init(coder:) is unavailable") }
        override func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
            !forwarder.isClaimingStream
        }
        private func forward(_ touches: Set<UITouch>, ended: Bool = false, cancelled: Bool = false) {
            for t in touches {
                let kind: NvScenePointerForwarder.Kind = t.type == .pencil ? .pen : (t.type == .indirectPointer ? .mouse : .touch)
                let pressure = t.maximumPossibleForce > 0 ? t.force / t.maximumPossibleForce : nil
                let tsUs = t.timestamp > 0 ? UInt64(t.timestamp * 1_000_000) : nil
                forwarder.sample(ObjectIdentifier(t), kind: kind, at: t.location(in: self), ended: ended,
                                 cancelled: cancelled, pressure: kind == .mouse ? nil : pressure, timestampUs: tsUs)
            }
        }
        override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) { forward(touches) }
        override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) { forward(touches) }
        override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) { forward(touches, ended: true) }
        override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { forward(touches, cancelled: true) }
    }
}
#elseif canImport(AppKit)
/// AppKit fallback (macOS 13-14): every mouse button as raw samples.
struct NvPointerForwardingView: NSViewRepresentable {
    let forwarder: NvScenePointerForwarder
    func makeNSView(context: Context) -> View { View(forwarder) }
    func updateNSView(_ view: View, context: Context) { view.forwarder = forwarder }
    static func dismantleNSView(_ view: View, coordinator: ()) {
        view.resetButtons()
        view.forwarder.cancelAll()
    }

    final class View: NSView {
        var forwarder: NvScenePointerForwarder
        private var pressedMask: UInt16 = 0
        init(_ forwarder: NvScenePointerForwarder) { self.forwarder = forwarder; super.init(frame: .zero) }
        @available(*, unavailable) required init?(coder: NSCoder) { fatalError("init(coder:) is unavailable") }
        override var isFlipped: Bool { true }
        func resetButtons() { pressedMask = 0 }
        override func viewWillMove(toWindow newWindow: NSWindow?) {
            if newWindow == nil && pressedMask != 0 {
                pressedMask = 0
                forwarder.cancelAll()
            }
            super.viewWillMove(toWindow: newWindow)
        }
        private func forward(_ e: NSEvent, down: Bool = false, ended: Bool = false) {
            let button = e.buttonNumber == 1 ? 2 : (e.buttonNumber == 2 ? 1 : 0)
            let bit = NvScenePointerForwarder.w3cButtons(for: button)
            if down {
                pressedMask |= bit
            } else if ended {
                pressedMask &= ~bit
            }
            let tsUs = e.timestamp > 0 ? UInt64(e.timestamp * 1_000_000) : nil
            forwarder.sample(0, kind: .mouse, at: convert(e.locationInWindow, from: nil),
                             ended: ended && pressedMask == 0, button: button, buttons: pressedMask, timestampUs: tsUs)
        }
        override func mouseDown(with e: NSEvent) { forward(e, down: true) }
        override func mouseDragged(with e: NSEvent) { forward(e) }
        override func mouseUp(with e: NSEvent) { forward(e, ended: true) }
        override func rightMouseDown(with e: NSEvent) { forward(e, down: true) }
        override func rightMouseDragged(with e: NSEvent) { forward(e) }
        override func rightMouseUp(with e: NSEvent) { forward(e, ended: true) }
        override func otherMouseDown(with e: NSEvent) { forward(e, down: true) }
        override func otherMouseDragged(with e: NSEvent) { forward(e) }
        override func otherMouseUp(with e: NSEvent) { forward(e, ended: true) }
    }
}
#endif
