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
    private weak var controller: NvSurfaceController?
    /// Contacts the core has seen go down: platform contact key -> W3C pointer id and device.
    private var active: [AnyHashable: (id: UInt32, kind: Kind)] = [:]
    private var nextId: UInt32 = 2

    init(_ controller: NvSurfaceController) { self.controller = controller }

    enum Kind { case mouse, pen, touch }

    /// Forwards one sample of contact `key`: the first sample of a contact is its down;
    /// `ended` / `cancelled` end it.
    func sample(_ key: AnyHashable, kind: Kind, at p: CGPoint, ended: Bool = false, cancelled: Bool = false,
                button: Int = 0, pressure: CGFloat? = nil) {
        let (id, isNew): (UInt32, Bool) = {
            if let contact = active[key] { return (contact.id, false) }
            if kind == .mouse { return (1, true) }
            defer { nextId = nextId == UInt32.max - 1 ? 2 : nextId + 1 }
            return (nextId, true)
        }()
        let event: InteractionEventId
        if isNew {
            guard !ended && !cancelled else { return }
            active[key] = (id, kind)
            event = .pointerDown
        } else if cancelled {
            event = .pointerCancel
        } else if ended {
            event = .pointerUp
        } else {
            event = .pointerMove
        }
        if ended || cancelled { active[key] = nil }
        let buttons: UInt16 = event == .pointerUp || event == .pointerCancel ? 0 : UInt16(1 << button)
        send(event, at: p, id: id, kind: kind, button: button, buttons: buttons, pressure: pressure)
    }

    /// Mouse hover (no button): moves `:hover`; `nil` = the mouse left the canvas.
    func hover(_ p: CGPoint?) {
        guard !active.values.contains(where: { $0.kind == .mouse }) else { return }
        send(p == nil ? .pointerLeave : .pointerMove, at: p ?? .zero, id: 1, kind: .mouse, button: 0, buttons: 0, pressure: nil)
    }

    /// Cancels every active contact (the view went away or the OS took the gesture).
    func cancelAll() {
        for (_, contact) in active {
            send(.pointerCancel, at: .zero, id: contact.id, kind: contact.kind, button: 0, buttons: 0, pressure: nil)
        }
        active.removeAll()
    }

    private func send(_ event: InteractionEventId, at p: CGPoint, id: UInt32, kind: Kind, button: Int, buttons: UInt16,
                      pressure: CGFloat?) {
        let code: UInt32 = switch kind {
        case .mouse: nvPointerTypeMouse
        case .pen: nvPointerTypePen
        case .touch: nvPointerTypeTouch
        }
        let type = UInt8(code)
        let ext = pressure.map { PointerExt(pressure: Float(min(max($0, 0), 1))) }
        controller?.dispatchPointerRaw(event, x: Float(p.x), y: Float(p.y), pointerId: id,
                                       button: button, buttons: buttons, pointerType: type, ext: ext)
    }
}

extension View {
    /// Routes every contact on this view to the core pointer stage (see `NvScenePointerForwarder`).
    @ViewBuilder
    func nvScenePointerInput(_ forwarder: NvScenePointerForwarder) -> some View {
        #if os(tvOS)
        self
        #else
        let hovering = self.onContinuousHover(coordinateSpace: .local) { phase in
            switch phase {
            case .active(let p): forwarder.hover(p)
            case .ended: forwarder.hover(nil)
            }
        }
        if #available(iOS 18, macOS 15, visionOS 1, watchOS 11, *) {
            hovering.gesture(
                SpatialEventGesture(coordinateSpace: .local)
                    .onChanged { events in Self.forward(events, forwarder, final: false) }
                    .onEnded { events in Self.forward(events, forwarder, final: true) }
            )
        } else {
            #if canImport(UIKit) && !os(watchOS)
            hovering.overlay(NvPointerForwardingView(forwarder: forwarder))
            #elseif canImport(AppKit)
            hovering.overlay(NvPointerForwardingView(forwarder: forwarder))
            #else
            hovering.gesture(
                DragGesture(minimumDistance: 0, coordinateSpace: .local)
                    .onChanged { forwarder.sample(0, kind: .touch, at: $0.location) }
                    .onEnded { forwarder.sample(0, kind: .touch, at: $0.location, ended: true) }
            )
            #endif
        }
        #endif
    }

    #if !os(tvOS)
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
    #endif
}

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
            self.forwarder = forwarder
            super.init(frame: .zero)
            isMultipleTouchEnabled = true
            backgroundColor = .clear
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("init(coder:) is unavailable") }

        private func forward(_ touches: Set<UITouch>, ended: Bool = false, cancelled: Bool = false) {
            for t in touches {
                let kind: NvScenePointerForwarder.Kind = switch t.type {
                case .pencil: .pen
                case .indirectPointer: .mouse
                default: .touch
                }
                let pressure = t.maximumPossibleForce > 0 ? t.force / t.maximumPossibleForce : nil
                forwarder.sample(ObjectIdentifier(t), kind: kind, at: t.location(in: self), ended: ended,
                                 cancelled: cancelled, pressure: kind == .mouse ? nil : pressure)
            }
        }

        override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) { forward(touches) }
        override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) { forward(touches) }
        override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) { forward(touches, ended: true) }
        override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
            forward(touches, cancelled: true)
        }
    }
}
#elseif canImport(AppKit)
/// AppKit fallback (macOS 13-14): every mouse button as raw samples.
struct NvPointerForwardingView: NSViewRepresentable {
    let forwarder: NvScenePointerForwarder

    func makeNSView(context: Context) -> View { View(forwarder) }
    func updateNSView(_ view: View, context: Context) { view.forwarder = forwarder }
    static func dismantleNSView(_ view: View, coordinator: ()) { view.forwarder.cancelAll() }

    final class View: NSView {
        var forwarder: NvScenePointerForwarder

        init(_ forwarder: NvScenePointerForwarder) {
            self.forwarder = forwarder
            super.init(frame: .zero)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("init(coder:) is unavailable") }

        override var isFlipped: Bool { true }

        private func forward(_ e: NSEvent, ended: Bool = false) {
            let button = e.buttonNumber == 1 ? 2 : (e.buttonNumber == 2 ? 1 : 0)
            forwarder.sample(e.buttonNumber, kind: .mouse, at: convert(e.locationInWindow, from: nil), ended: ended,
                             button: button)
        }

        override func mouseDown(with e: NSEvent) { forward(e) }
        override func mouseDragged(with e: NSEvent) { forward(e) }
        override func mouseUp(with e: NSEvent) { forward(e, ended: true) }
        override func rightMouseDown(with e: NSEvent) { forward(e) }
        override func rightMouseDragged(with e: NSEvent) { forward(e) }
        override func rightMouseUp(with e: NSEvent) { forward(e, ended: true) }
        override func otherMouseDown(with e: NSEvent) { forward(e) }
        override func otherMouseDragged(with e: NSEvent) { forward(e) }
        override func otherMouseUp(with e: NSEvent) { forward(e, ended: true) }
    }
}
#endif
