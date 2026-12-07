import CoreGraphics
import Foundation
import NativeViewHost
import SwiftUI

#if canImport(UIKit) && !os(watchOS) && !os(tvOS)
import UIKit
#endif

/// Resolved keyboard inset fields matching the canonical 8-byte `NV_EVENT_WINDOW_KEYBOARD_INSETS` wire format.
public struct NvKeyboardInsetsPayload: Equatable, Sendable {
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
public enum NvWindowInsetsGeometry {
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
    ) -> NvKeyboardInsetsPayload {
        let durMs = clampDurationMs(animationDurationSeconds)
        let interactiveBit: UInt16 = interactiveDismiss ? UInt16(nvKeyboardInsetFlagInteractiveDismiss) : 0
        guard !isHide, !viewBounds.isNull, !viewBounds.isEmpty,
              !keyboardFrameInView.isNull, !keyboardFrameInView.isEmpty,
              keyboardFrameInView.width.isFinite, keyboardFrameInView.height.isFinite,
              keyboardFrameInView.width > 0, keyboardFrameInView.height > 0
        else {
            return NvKeyboardInsetsPayload(height: 0, animationDurationMs: durMs, flags: interactiveBit)
        }

        let overlap = viewBounds.intersection(keyboardFrameInView)
        guard !overlap.isNull, !overlap.isEmpty, overlap.height > 0.5 else {
            return NvKeyboardInsetsPayload(height: 0, animationDurationMs: durMs, flags: interactiveBit)
        }

        let touchesBottom = keyboardFrameInView.maxY >= viewBounds.maxY - 2.0
        let narrowFloating = viewBounds.width > 500.0 && overlap.width < viewBounds.width * 0.75
        guard touchesBottom, !narrowFloating else {
            return NvKeyboardInsetsPayload(height: 0, animationDurationMs: durMs, flags: interactiveBit)
        }

        let height = sanitize(Float(viewBounds.maxY - overlap.minY))
        guard height > 0.5 else {
            return NvKeyboardInsetsPayload(height: 0, animationDurationMs: durMs, flags: interactiveBit)
        }
        return NvKeyboardInsetsPayload(
            height: height,
            animationDurationMs: durMs,
            flags: UInt16(nvKeyboardInsetFlagVisible) | interactiveBit
        )
    }

    /// Encodes `NvKeyboardInsetsPayload` into the canonical 8-byte little-endian wire payload.
    public static func encodeKeyboardLE(_ payload: NvKeyboardInsetsPayload) -> Data {
        var bytes = Data(capacity: Int(nvWindowKeyboardInsetsBytes))
        let h = sanitize(payload.height)
        var hBits = h.bitPattern.littleEndian
        var dur = payload.animationDurationMs.littleEndian
        let effFlags: UInt16 = h > 0 ? payload.flags : (payload.flags & ~UInt16(nvKeyboardInsetFlagVisible))
        var fl = effFlags.littleEndian
        withUnsafeBytes(of: &hBits) { bytes.append(contentsOf: $0) }
        withUnsafeBytes(of: &dur) { bytes.append(contentsOf: $0) }
        withUnsafeBytes(of: &fl) { bytes.append(contentsOf: $0) }
        return bytes
    }

    /// Encodes `(top, right, bottom, left)` into the canonical 16-byte little-endian `SafeAreaInsets` payload.
    public static func encodeSafeAreaLE(top: Float, right: Float, bottom: Float, left: Float) -> Data {
        var bytes = Data(capacity: Int(nvWindowSafeAreaInsetsBytes))
        for raw in [top, right, bottom, left] {
            var bits = sanitize(raw).bitPattern.littleEndian
            withUnsafeBytes(of: &bits) { bytes.append(contentsOf: $0) }
        }
        return bytes
    }
}

/// Zero-recomposition SwiftUI bridge pushing UIKit `KeyboardInsets` and `SafeAreaInsets` directly
/// into `NvSurfaceController.pushHostEvent` (`NV_SERVICE_WINDOW`) without mutating SwiftUI state.
internal struct NvWindowInsetsBridge: View {
    let controller: NvSurfaceController

    var body: some View {
        #if canImport(UIKit) && !os(watchOS) && !os(tvOS)
        NvUIKitWindowInsetsRepresentable(controller: controller)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        #else
        EmptyView()
        #endif
    }
}

#if canImport(UIKit) && !os(watchOS) && !os(tvOS)

private final class NvUIKitWindowInsetsHostView: UIView {
    weak var controller: NvSurfaceController?
    private var lastKeyboardPayload: Data?
    private var lastKeyboardHeight: Float = 0
    private var lastSafeAreaPayload: Data?
    private var observersInstalled = false

    init(controller: NvSurfaceController) {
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
        nc.addObserver(self, selector: #selector(onKeyboardChange(_:)), name: UIResponder.keyboardWillShowNotification, object: nil)
        nc.addObserver(self, selector: #selector(onKeyboardChange(_:)), name: UIResponder.keyboardDidShowNotification, object: nil)
        nc.addObserver(self, selector: #selector(onKeyboardChange(_:)), name: UIResponder.keyboardWillChangeFrameNotification, object: nil)
        nc.addObserver(self, selector: #selector(onKeyboardChange(_:)), name: UIResponder.keyboardDidChangeFrameNotification, object: nil)
        nc.addObserver(self, selector: #selector(onKeyboardHide(_:)), name: UIResponder.keyboardWillHideNotification, object: nil)
        nc.addObserver(self, selector: #selector(onKeyboardHide(_:)), name: UIResponder.keyboardDidHideNotification, object: nil)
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
        let effectiveHide: Bool
        if isHide {
            localEnd = .zero
            effectiveHide = true
        } else if let screenEnd = (info?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue,
                  !screenEnd.isNull, !screenEnd.isEmpty, screenEnd.width > 0, screenEnd.height > 0 {
            let windowEnd = window.convert(screenEnd, from: nil)
            localEnd = convert(windowEnd, from: window)
            effectiveHide = false
        } else {
            // Treat missing/empty-frame keyboard show notifications as hide (RN #59559).
            localEnd = .zero
            effectiveHide = true
        }
        let dur = (info?[UIResponder.keyboardAnimationDurationUserInfoKey] as? NSNumber)?.doubleValue ?? 0
        let payload = NvWindowInsetsGeometry.computeKeyboard(
            viewBounds: bounds,
            keyboardFrameInView: localEnd,
            isHide: effectiveHide,
            animationDurationSeconds: dur,
            interactiveDismiss: true
        )
        pushKeyboard(payload)
    }

    private func syncInteractiveGuide() {
        guard window != nil else { return }
        let guideFrame = keyboardLayoutGuide.layoutFrame
        guard !guideFrame.isNull, !guideFrame.isEmpty else {
            if lastKeyboardHeight > 0 {
                pushKeyboard(NvKeyboardInsetsPayload(
                    height: 0,
                    animationDurationMs: 0,
                    flags: UInt16(nvKeyboardInsetFlagInteractiveDismiss)
                ))
            }
            return
        }
        let payload = NvWindowInsetsGeometry.computeKeyboard(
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

    private func pushKeyboard(_ payload: NvKeyboardInsetsPayload) {
        guard let controller else { return }
        let data = NvWindowInsetsGeometry.encodeKeyboardLE(payload)
        guard data != lastKeyboardPayload else { return }
        lastKeyboardPayload = data
        lastKeyboardHeight = payload.height
        controller.pushHostEvent(
            serviceId: nvServiceWindow,
            eventId: nvEventWindowKeyboardInsets,
            payload: data
        )
    }

    private func pushSafeArea(_ insets: UIEdgeInsets) {
        guard let controller else { return }
        let data = NvWindowInsetsGeometry.encodeSafeAreaLE(
            top: Float(insets.top),
            right: Float(insets.right),
            bottom: Float(insets.bottom),
            left: Float(insets.left)
        )
        guard data != lastSafeAreaPayload else { return }
        lastSafeAreaPayload = data
        controller.pushHostEvent(
            serviceId: nvServiceWindow,
            eventId: nvEventWindowSafeAreaInsets,
            payload: data
        )
    }
}

private struct NvUIKitWindowInsetsRepresentable: UIViewRepresentable {
    let controller: NvSurfaceController

    func makeUIView(context: Context) -> NvUIKitWindowInsetsHostView {
        NvUIKitWindowInsetsHostView(controller: controller)
    }

    func updateUIView(_ uiView: NvUIKitWindowInsetsHostView, context: Context) {
        uiView.controller = controller
    }

    static func dismantleUIView(_ uiView: NvUIKitWindowInsetsHostView, coordinator: ()) {
        uiView.removeObservers()
    }
}

#endif
