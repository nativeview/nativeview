#if canImport(AppKit)
import AppKit
public typealias NvWebViewPlatformBaseView = NSView
#elseif canImport(UIKit)
import UIKit
public typealias NvWebViewPlatformBaseView = UIView
#endif
import NativeViewHost
import NativeViewWebViewAppleCore
import SwiftUI

/// Platform host container mounting a `NativeViewWebViewAppleCore` session's live `WKWebView`
/// with strict 1-to-1 mount lock semantics, layer corner-radius clipping, and safe registry lifetime.
@MainActor
public final class NvWebViewHostView: NvWebViewPlatformBaseView {
    private let registryBox: NvOpaqueHandle
    public private(set) var nvSessionId: UInt32 = 0
    public private(set) var nvScrollEnabled: Bool = true
    public private(set) var nvAttached: Bool = false
    public private(set) var nvCornerRadius: CGFloat = 0

    public init(frame: CGRect, registry: OpaquePointer? = nil) {
        let reg = registry ?? nv_webview_apple_registry_shared()
        self.registryBox = NvOpaqueHandle(reg)
        nv_webview_apple_registry_retain(reg)
        super.init(frame: frame)
        #if os(macOS)
        wantsLayer = true
        #endif
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is unavailable")
    }

    deinit {
        nv_webview_apple_registry_release(registryBox.raw)
    }

    #if os(macOS)
    public override var isFlipped: Bool { true }

    public override func layout() {
        super.layout()
        for sub in subviews where sub.frame != bounds {
            sub.frame = bounds
        }
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        retryAttachIfNeeded()
    }
    #else
    public override func layoutSubviews() {
        super.layoutSubviews()
        for sub in subviews where sub.frame != bounds {
            sub.frame = bounds
        }
    }

    public override func didMoveToWindow() {
        super.didMoveToWindow()
        retryAttachIfNeeded()
    }
    #endif

    private func retryAttachIfNeeded() {
        guard window != nil, nvSessionId != 0, !nvAttached || subviews.isEmpty else { return }
        nvAttached = nv_webview_apple_attach_view(registryBox.raw, nvSessionId, self, nvScrollEnabled)
    }

    public func apply(sessionId: UInt32, scrollEnabled: Bool, cornerRadius: CGFloat) {
        if nvAttached && !subviews.isEmpty
            && nvSessionId == sessionId && nvScrollEnabled == scrollEnabled && nvCornerRadius == cornerRadius
        {
            return
        }
        nvScrollEnabled = scrollEnabled
        nvCornerRadius = cornerRadius
        #if os(macOS)
        wantsLayer = true
        layer?.cornerRadius = cornerRadius
        layer?.masksToBounds = cornerRadius > 0
        #else
        layer.cornerRadius = cornerRadius
        layer.masksToBounds = cornerRadius > 0
        #endif

        if nvSessionId != 0 && nvSessionId != sessionId {
            nv_webview_apple_detach_view(registryBox.raw, nvSessionId, self)
            nvAttached = false
        }
        nvSessionId = sessionId
        guard sessionId != 0 else {
            nvAttached = false
            return
        }
        nvAttached = nv_webview_apple_attach_view(registryBox.raw, sessionId, self, scrollEnabled)
    }

    public func detachSession() {
        if nvSessionId != 0 {
            nv_webview_apple_detach_view(registryBox.raw, nvSessionId, self)
            nvSessionId = 0
        }
        nvAttached = false
    }
}

/// SwiftUI view embedding a live `WKWebView` session through `NativeViewWebViewAppleCore`
/// with 1-to-1 mount lock semantics and clean dismantle detachment.
public struct WebViewSurfaceRepresentable {
    public let registry: OpaquePointer
    public let sessionId: UInt32
    public let scrollable: Bool
    public let cornerRadius: CGFloat

    public init(
        registry: OpaquePointer,
        sessionId: UInt32,
        scrollable: Bool = true,
        cornerRadius: CGFloat = 10
    ) {
        self.registry = registry
        self.sessionId = sessionId
        self.scrollable = scrollable
        self.cornerRadius = cornerRadius
    }

    @MainActor
    private func makeView() -> NvWebViewHostView {
        let hostView = NvWebViewHostView(frame: .zero, registry: registry)
        sync(hostView)
        return hostView
    }

    @MainActor
    private func sync(_ hostView: NvWebViewHostView) {
        hostView.apply(sessionId: sessionId, scrollEnabled: scrollable, cornerRadius: cornerRadius)
    }
}

#if canImport(AppKit)
extension WebViewSurfaceRepresentable: NSViewRepresentable {
    public func makeNSView(context _: Context) -> NvWebViewHostView { makeView() }

    public func updateNSView(_ nsView: NvWebViewHostView, context _: Context) {
        sync(nsView)
    }

    public static func dismantleNSView(_ nsView: NvWebViewHostView, coordinator _: ()) {
        nsView.detachSession()
    }
}
#elseif canImport(UIKit)
extension WebViewSurfaceRepresentable: UIViewRepresentable {
    public func makeUIView(context _: Context) -> NvWebViewHostView { makeView() }

    public func updateUIView(_ uiView: NvWebViewHostView, context _: Context) {
        sync(uiView)
    }

    public static func dismantleUIView(_ uiView: NvWebViewHostView, coordinator _: ()) {
        uiView.detachSession()
    }
}
#endif
