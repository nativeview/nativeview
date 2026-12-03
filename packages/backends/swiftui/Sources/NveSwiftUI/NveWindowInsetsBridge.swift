import CoreGraphics
import Foundation
import NveHost
import SwiftUI

#if canImport(UIKit) && !os(watchOS) && !os(tvOS)
import UIKit
#endif

/// Resolved keyboard inset fields matching the canonical 8-byte `NVE_EVENT_WINDOW_KEYBOARD_INSETS` wire format.
public struct NveKeyboardInsetsPayload: Equatable, Sendable {
    public let height: Float
    public let animationDurationMs: UInt16
    public let flags: UInt16

    public init(height: Float, animationDurationMs: UInt16, flags: UInt16) {
        self.height = height
        self.animationDurationMs = animationDurationMs
        self.flags = flags
    }
}

/// Pure, cross-platform docked-keyboard geometry & little-endian ABI payload encoder
/// (shared between UIKit runtime observers and macOS `swift test` unit tests).
public enum NveWindowInsetsGeometry {
    private static func sanitize(_ v: Float) -> Float {
        v.isFinite && v > 0 ? v : 0
    }

    private static func clampDurationMs(_ seconds: Double) -> UInt16 {
        guard seconds.isFinite, seconds > 0 else { return 0 }
        let ms = (seconds * 1000.0).rounded()
        return ms >= Double(UInt16.max) ? UInt16.max : UInt16(ms)
    }

    /// Computes docked keyboard overlap inside `viewBounds`, rejecting floating/undocked iPad keyboards.
    public static func computeKeyboard(
        viewBounds: CGRect,
        keyboardFrameInView: CGRect,
        isHide: Bool,
        animationDurationSeconds: Double,
        interactiveDismiss: Bool = true
    ) -> NveKeyboardInsetsPayload {
        let durMs = clampDurationMs(animationDurationSeconds)
        let interactiveBit: UInt16 = interactiveDismiss ? UInt16(nveKeyboardInsetFlagInteractiveDismiss) : 0
        guard !isHide, !viewBounds.isNull, !viewBounds.isEmpty,
              !keyboardFrameInView.isNull, !keyboardFrameInView.isEmpty
        else {
            return NveKeyboardInsetsPayload(height: 0, animationDurationMs: durMs, flags: interactiveBit)
        }

        let overlap = viewBounds.intersection(keyboardFrameInView)
        guard !overlap.isNull, !overlap.isEmpty, overlap.height > 0.5 else {
            return NveKeyboardInsetsPayload(height: 0, animationDurationMs: durMs, flags: interactiveBit)
        }

        let touchesBottom = keyboardFrameInView.maxY >= viewBounds.maxY - 2.0
        let narrowFloating = viewBounds.width > 500.0 && overlap.width < viewBounds.width * 0.75
        guard touchesBottom, !narrowFloating else {
            return NveKeyboardInsetsPayload(height: 0, animationDurationMs: durMs, flags: interactiveBit)
        }

        let height = sanitize(Float(viewBounds.maxY - overlap.minY))
        guard height > 0.5 else {
            return NveKeyboardInsetsPayload(height: 0, animationDurationMs: durMs, flags: interactiveBit)
        }
        return NveKeyboardInsetsPayload(
            height: height,
            animationDurationMs: durMs,
            flags: UInt16(nveKeyboardInsetFlagVisible) | interactiveBit
        )
    }

    /// Encodes `NveKeyboardInsetsPayload` into the canonical 8-byte little-endian wire payload.
    public static func encodeKeyboardLE(_ payload: NveKeyboardInsetsPayload) -> Data {
        var bytes = Data(capacity: Int(nveWindowKeyboardInsetsBytes))
        var hBits = sanitize(payload.height).bitPattern.littleEndian
        var dur = payload.animationDurationMs.littleEndian
        var fl = payload.flags.littleEndian
        withUnsafeBytes(of: &hBits) { bytes.append(contentsOf: $0) }
        withUnsafeBytes(of: &dur) { bytes.append(contentsOf: $0) }
        withUnsafeBytes(of: &fl) { bytes.append(contentsOf: $0) }
        return bytes
    }

    /// Encodes `(top, right, bottom, left)` into the canonical 16-byte little-endian `SafeAreaInsets` payload.
    public static func encodeSafeAreaLE(top: Float, right: Float, bottom: Float, left: Float) -> Data {
        var bytes = Data(capacity: Int(nveWindowSafeAreaInsetsBytes))
        for raw in [top, right, bottom, left] {
            var bits = sanitize(raw).bitPattern.littleEndian
            withUnsafeBytes(of: &bits) { bytes.append(contentsOf: $0) }
        }
        return bytes
    }
}

/// Zero-recomposition SwiftUI bridge pushing UIKit `KeyboardInsets` and `SafeAreaInsets` directly
/// into `NveSurfaceController.pushHostEvent` (`NVE_SERVICE_WINDOW`) without mutating SwiftUI state.
internal struct NveWindowInsetsBridge: View {
    let controller: NveSurfaceController

    var body: some View {
        #if canImport(UIKit) && !os(watchOS) && !os(tvOS)
        NveUIKitWindowInsetsRepresentable(controller: controller)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        #else
        EmptyView()
        #endif
    }
}

#if canImport(UIKit) && !os(watchOS) && !os(tvOS)

private final class NveUIKitWindowInsetsHostView: UIView {
    weak var controller: NveSurfaceController?
    private var lastKeyboardPayload: Data?
    private var lastKeyboardHeight: Float = 0
    private var lastSafeAreaPayload: Data?
    private var observersInstalled = false

    init(controller: NveSurfaceController) {
        self.controller = controller
        super.init(frame: .zero)
        isUserInteractionEnabled = false
        backgroundColor = .clear
        keyboardLayoutGuide.followsUndockedKeyboard = false
        installObservers()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    deinit {
        removeObservers()
    }

    private func installObservers() {
        guard !observersInstalled else { return }
        observersInstalled = true
        let nc = NotificationCenter.default
        nc.addObserver(self, selector: #selector(onKeyboardChange(_:)), name: UIResponder.keyboardWillChangeFrameNotification, object: nil)
        nc.addObserver(self, selector: #selector(onKeyboardChange(_:)), name: UIResponder.keyboardDidChangeFrameNotification, object: nil)
        nc.addObserver(self, selector: #selector(onKeyboardHide(_:)), name: UIResponder.keyboardWillHideNotification, object: nil)
    }

    func removeObservers() {
        guard observersInstalled else { return }
        observersInstalled = false
        NotificationCenter.default.removeObserver(self)
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil {
            pushSafeArea(safeAreaInsets)
        }
    }

    override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        pushSafeArea(safeAreaInsets)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        pushSafeArea(safeAreaInsets)
        syncInteractiveGuide()
    }

    @objc private func onKeyboardChange(_ note: Notification) {
        processKeyboardNotification(note, isHide: false)
    }

    @objc private func onKeyboardHide(_ note: Notification) {
        processKeyboardNotification(note, isHide: true)
    }

    private func processKeyboardNotification(_ note: Notification, isHide: Bool) {
        guard let window else { return }
        let info = note.userInfo
        let localEnd: CGRect
        if isHide {
            localEnd = .zero
        } else {
            guard let screenEnd = (info?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue else {
                return
            }
            let windowEnd = window.convert(screenEnd, from: nil)
            localEnd = convert(windowEnd, from: window)
        }
        let dur = (info?[UIResponder.keyboardAnimationDurationUserInfoKey] as? NSNumber)?.doubleValue ?? 0
        let payload = NveWindowInsetsGeometry.computeKeyboard(
            viewBounds: bounds,
            keyboardFrameInView: localEnd,
            isHide: isHide,
            animationDurationSeconds: dur,
            interactiveDismiss: true
        )
        pushKeyboard(payload)
    }

    private func syncInteractiveGuide() {
        guard window != nil else { return }
        let guideFrame = keyboardLayoutGuide.layoutFrame
        guard !guideFrame.isEmpty else { return }
        let payload = NveWindowInsetsGeometry.computeKeyboard(
            viewBounds: bounds,
            keyboardFrameInView: guideFrame,
            isHide: false,
            animationDurationSeconds: 0,
            interactiveDismiss: true
        )
        if payload.height > Float(safeAreaInsets.bottom) + 1.0,
           lastKeyboardPayload == nil || abs(payload.height - lastKeyboardHeight) > 0.5
        {
            pushKeyboard(payload)
        }
    }

    private func pushKeyboard(_ payload: NveKeyboardInsetsPayload) {
        guard let controller else { return }
        let data = NveWindowInsetsGeometry.encodeKeyboardLE(payload)
        guard data != lastKeyboardPayload else { return }
        lastKeyboardPayload = data
        lastKeyboardHeight = payload.height
        controller.pushHostEvent(
            serviceId: nveServiceWindow,
            eventId: nveEventWindowKeyboardInsets,
            payload: data
        )
    }

    private func pushSafeArea(_ insets: UIEdgeInsets) {
        guard let controller else { return }
        let data = NveWindowInsetsGeometry.encodeSafeAreaLE(
            top: Float(insets.top),
            right: Float(insets.right),
            bottom: Float(insets.bottom),
            left: Float(insets.left)
        )
        guard data != lastSafeAreaPayload else { return }
        lastSafeAreaPayload = data
        controller.pushHostEvent(
            serviceId: nveServiceWindow,
            eventId: nveEventWindowSafeAreaInsets,
            payload: data
        )
    }
}

private struct NveUIKitWindowInsetsRepresentable: UIViewRepresentable {
    let controller: NveSurfaceController

    func makeUIView(context: Context) -> NveUIKitWindowInsetsHostView {
        NveUIKitWindowInsetsHostView(controller: controller)
    }

    func updateUIView(_ uiView: NveUIKitWindowInsetsHostView, context: Context) {
        uiView.controller = controller
    }

    static func dismantleUIView(_ uiView: NveUIKitWindowInsetsHostView, coordinator: ()) {
        uiView.removeObservers()
    }
}

#endif
