import CoreGraphics
import Foundation
import NativeViewHost
import SwiftUI

#if canImport(UIKit) && !os(watchOS) && !os(tvOS)
import UIKit
#elseif canImport(AppKit)
import AppKit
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

    /// Returns `true` when `next` is identical to `previous` or is a `DidShow`/`DidHide` settle
    /// update with unchanged `(height, flags)` whose `animationDurationMs` dropped to `0`.
    public static func isRedundantKeyboardUpdate(previous: Data?, next: Data) -> Bool {
        guard let p = previous, p.count == Int(nvWindowKeyboardInsetsBytes), next.count == Int(nvWindowKeyboardInsetsBytes) else { return false }
        return p == next || (next[4] == 0 && next[5] == 0 && p[0..<4] == next[0..<4] && p[6..<8] == next[6..<8])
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
        #elseif canImport(AppKit)
        NvAppKitWindowInsetsRepresentable(controller: controller)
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
    private var showInFlight = false
    private var interactiveGuideActive = false
    private var lastSafeAreaPayload: Data?
    private var lastCutoutPayload: Data?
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
        for name in [UIResponder.keyboardWillShowNotification, UIResponder.keyboardDidShowNotification,
                     UIResponder.keyboardWillChangeFrameNotification, UIResponder.keyboardDidChangeFrameNotification] {
            nc.addObserver(self, selector: #selector(onKeyboardChange(_:)), name: name, object: nil)
        }
        for name in [UIResponder.keyboardWillHideNotification, UIResponder.keyboardDidHideNotification] {
            nc.addObserver(self, selector: #selector(onKeyboardHide(_:)), name: name, object: nil)
        }
    }

    func setAccessoryDismissPadding(_ padding: CGFloat) {
        if #available(iOS 17.0, *) {
            let clamped: CGFloat = padding.isFinite && padding > 0 ? padding : 0
            keyboardLayoutGuide.keyboardDismissPadding = clamped
        }
    }

    func removeObservers() {
        guard observersInstalled else { return }
        observersInstalled = false
        NotificationCenter.default.removeObserver(self)
    }

    override func didMoveToWindow() { super.didMoveToWindow(); if window != nil { pushSafeArea(safeAreaInsets); pushDisplayCutout() } }
    override func safeAreaInsetsDidChange() { super.safeAreaInsetsDidChange(); pushSafeArea(safeAreaInsets); pushDisplayCutout() }
    override func layoutSubviews() { super.layoutSubviews(); pushSafeArea(safeAreaInsets); pushDisplayCutout(); syncInteractiveGuide() }
    @objc private func onKeyboardChange(_ note: Notification) { processKeyboardNotification(note, isHide: false) }
    @objc private func onKeyboardHide(_ note: Notification) { processKeyboardNotification(note, isHide: true) }

    private func processKeyboardNotification(_ note: Notification, isHide: Bool) {
        guard let window else { return }
        let info = note.userInfo
        if let isLocal = (info?[UIResponder.keyboardIsLocalUserInfoKey] as? NSNumber)?.boolValue, !isLocal { return }
        let localEnd: CGRect, effectiveHide: Bool
        if !isHide, let screenEnd = (info?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue,
           !screenEnd.isNull, !screenEnd.isEmpty, screenEnd.width > 0, screenEnd.height > 0 {
            localEnd = convert(window.convert(screenEnd, from: nil), from: window); effectiveHide = false
        } else { localEnd = .zero; effectiveHide = true }
        if effectiveHide { showInFlight = false; interactiveGuideActive = false }
        else if note.name == UIResponder.keyboardWillShowNotification { showInFlight = true; interactiveGuideActive = false }
        else if note.name == UIResponder.keyboardDidShowNotification || note.name == UIResponder.keyboardDidChangeFrameNotification { showInFlight = false }
        let dur = (info?[UIResponder.keyboardAnimationDurationUserInfoKey] as? NSNumber)?.doubleValue ?? 0
        pushKeyboard(NvWindowInsetsGeometry.computeKeyboard(viewBounds: bounds, keyboardFrameInView: localEnd, isHide: effectiveHide, animationDurationSeconds: dur, interactiveDismiss: true))
    }

    private func syncInteractiveGuide() {
        guard window != nil, !showInFlight else { return }
        let guideFrame = keyboardLayoutGuide.layoutFrame
        guard !guideFrame.isNull, !guideFrame.isEmpty else {
            if interactiveGuideActive && lastKeyboardHeight > 0 {
                interactiveGuideActive = false
                pushKeyboard(NvKeyboardInsetsPayload(height: 0, animationDurationMs: 0, flags: UInt16(nvKeyboardInsetFlagInteractiveDismiss)))
            }
            return
        }
        let payload = NvWindowInsetsGeometry.computeKeyboard(viewBounds: bounds, keyboardFrameInView: guideFrame, isHide: false, animationDurationSeconds: 0, interactiveDismiss: true)
        if payload.height > Float(safeAreaInsets.bottom) + 1.0 {
            interactiveGuideActive = true
            if lastKeyboardPayload == nil || abs(payload.height - lastKeyboardHeight) > 0.5 { pushKeyboard(payload) }
        }
    }

    private func pushKeyboard(_ payload: NvKeyboardInsetsPayload) {
        guard let controller else { return }
        let data = NvWindowInsetsGeometry.encodeKeyboardLE(payload)
        guard !NvWindowInsetsGeometry.isRedundantKeyboardUpdate(previous: lastKeyboardPayload, next: data) else { return }
        lastKeyboardPayload = data; lastKeyboardHeight = payload.height
        controller.pushHostEvent(serviceId: nvServiceWindow, eventId: nvEventWindowKeyboardInsets, payload: data)
    }

    private func pushSafeArea(_ insets: UIEdgeInsets) {
        guard let controller else { return }
        let data = NvWindowInsetsGeometry.encodeSafeAreaLE(top: Float(insets.top), right: Float(insets.right), bottom: Float(insets.bottom), left: Float(insets.left))
        guard data != lastSafeAreaPayload else { return }
        lastSafeAreaPayload = data
        controller.pushHostEvent(serviceId: nvServiceWindow, eventId: nvEventWindowSafeAreaInsets, payload: data)
    }

    private func pushDisplayCutout() {
        guard let controller else { return }
        let bytes = NvDisplayCutout.encodeIOS(
            viewWidth: Float(bounds.width), viewHeight: Float(bounds.height),
            safeTop: Float(safeAreaInsets.top), safeRight: Float(safeAreaInsets.right),
            safeBottom: Float(safeAreaInsets.bottom), safeLeft: Float(safeAreaInsets.left),
            isPhone: UIDevice.current.userInterfaceIdiom == .phone)
        let data = Data(bytes)
        guard data != lastCutoutPayload else { return }
        lastCutoutPayload = data
        controller.pushHostEvent(serviceId: nvServiceWindow, eventId: nvEventWindowDisplayCutout, payload: data)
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

#elseif canImport(AppKit)

private final class NvAppKitWindowInsetsHostView: NSView {
    weak var controller: NvSurfaceController?
    private var lastCutoutPayload: Data?

    init(controller: NvSurfaceController) {
        self.controller = controller
        super.init(frame: .zero)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    deinit { NotificationCenter.default.removeObserver(self) }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        let nc = NotificationCenter.default
        nc.removeObserver(self)
        if let win = window {
            for name in [NSWindow.didChangeScreenNotification, NSWindow.didResizeNotification, NSWindow.didMoveNotification] {
                nc.addObserver(self, selector: #selector(syncCutout), name: name, object: win)
            }
            syncCutout()
        }
    }

    override func layout() { super.layout(); syncCutout() }

    @objc private func syncCutout() {
        guard let controller, let win = window else { return }
        let screen = win.screen
        var auxL = NSRect.zero, auxR = NSRect.zero, safeTop: CGFloat = 0
        if #available(macOS 12.0, *), let screen {
            auxL = screen.auxiliaryTopLeftArea ?? .zero
            auxR = screen.auxiliaryTopRightArea ?? .zero
            safeTop = screen.safeAreaInsets.top
        }
        let inScreen = win.convertToScreen(convert(bounds, to: nil))
        let bytes = NvDisplayCutout.encodeMacOSNotch(
            screenMaxY: Float(screen?.frame.maxY ?? 0),
            auxLeftMaxX: Float(auxL.maxX), auxRightMinX: Float(auxR.minX),
            auxHeight: Float(auxL.height), safeTop: Float(safeTop),
            viewInScreenMinX: Float(inScreen.minX), viewInScreenMaxY: Float(inScreen.maxY),
            viewWidth: Float(inScreen.width), viewHeight: Float(inScreen.height))
        let data = Data(bytes)
        guard data != lastCutoutPayload else { return }
        lastCutoutPayload = data
        controller.pushHostEvent(serviceId: nvServiceWindow, eventId: nvEventWindowDisplayCutout, payload: data)
    }
}

private struct NvAppKitWindowInsetsRepresentable: NSViewRepresentable {
    let controller: NvSurfaceController
    func makeNSView(context: Context) -> NvAppKitWindowInsetsHostView { NvAppKitWindowInsetsHostView(controller: controller) }
    func updateNSView(_ nsView: NvAppKitWindowInsetsHostView, context: Context) { nsView.controller = controller }
}

#endif
