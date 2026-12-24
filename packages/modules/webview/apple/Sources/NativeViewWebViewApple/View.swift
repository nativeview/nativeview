#if canImport(SwiftUI)
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewWebViewAppleCore
import SwiftUI

#if os(macOS)
import AppKit
public typealias NvWebViewPlatformBaseView = NSView
#elseif canImport(UIKit) && !os(tvOS) && !os(watchOS)
import UIKit
public typealias NvWebViewPlatformBaseView = UIView
#endif

/// Typed presentation properties for ``NvWebView`` and `nv.web_view` (`NvWebviewTables.WebView`).
public struct NvWebViewProps: Equatable, Sendable {
    public let sessionId: UInt32
    public let scrollable: Bool
    public let initialUrl: String

    public init(sessionId: UInt32 = 0, scrollable: Bool = true, initialUrl: String = "") {
        self.sessionId = sessionId
        self.scrollable = scrollable
        self.initialUrl = initialUrl
    }
}

#if !os(tvOS) && !os(watchOS)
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

@MainActor
private func nvMakeWebViewHost(
    props: NvWebViewProps,
    cornerRadius: CGFloat,
    registry: OpaquePointer
) -> NvWebViewHostView {
    let view = NvWebViewHostView(frame: .zero, registry: registry)
    view.apply(sessionId: props.sessionId, scrollEnabled: props.scrollable, cornerRadius: cornerRadius)
    return view
}

@MainActor
private func nvDismantleWebViewHost(_ view: NvWebViewHostView) {
    view.detachSession()
    view.removeFromSuperview()
}

#if os(macOS)
private struct NvPlatformWebViewRepresentable: NSViewRepresentable {
    let props: NvWebViewProps
    let cornerRadius: CGFloat
    let registry: OpaquePointer

    func makeNSView(context: Context) -> NvWebViewHostView {
        nvMakeWebViewHost(props: props, cornerRadius: cornerRadius, registry: registry)
    }

    func updateNSView(_ nsView: NvWebViewHostView, context: Context) {
        nsView.apply(sessionId: props.sessionId, scrollEnabled: props.scrollable, cornerRadius: cornerRadius)
    }

    static func dismantleNSView(_ nsView: NvWebViewHostView, coordinator: ()) {
        nvDismantleWebViewHost(nsView)
    }
}
#elseif canImport(UIKit)
private struct NvPlatformWebViewRepresentable: UIViewRepresentable {
    let props: NvWebViewProps
    let cornerRadius: CGFloat
    let registry: OpaquePointer

    func makeUIView(context: Context) -> NvWebViewHostView {
        nvMakeWebViewHost(props: props, cornerRadius: cornerRadius, registry: registry)
    }

    func updateUIView(_ uiView: NvWebViewHostView, context: Context) {
        uiView.apply(sessionId: props.sessionId, scrollEnabled: props.scrollable, cornerRadius: cornerRadius)
    }

    static func dismantleUIView(_ uiView: NvWebViewHostView, coordinator: ()) {
        nvDismantleWebViewHost(uiView)
    }
}
#endif
#endif

/// Standalone SwiftUI WebView backed by `WKWebView` (`NativeViewWebViewAppleCore`).
///
/// Mount directly in any SwiftUI hierarchy with a session handle created by `WebViewClient` or
/// `AppleWebViewHost`—no `NvSurfaceController` or `NvSceneView` required.
public struct NvWebView: View {
    public let props: NvWebViewProps
    public let cornerRadius: CGFloat
    private let registry: OpaquePointer

    public init(
        sessionId: UInt32 = 0,
        scrollable: Bool = true,
        initialUrl: String = "",
        cornerRadius: CGFloat = 0,
        registry: OpaquePointer? = nil
    ) {
        self.props = NvWebViewProps(
            sessionId: sessionId,
            scrollable: scrollable,
            initialUrl: initialUrl
        )
        self.cornerRadius = cornerRadius
        self.registry = registry ?? nv_webview_apple_registry_shared()
    }

    public init(
        props: NvWebViewProps,
        cornerRadius: CGFloat = 0,
        registry: OpaquePointer? = nil
    ) {
        self.props = props
        self.cornerRadius = cornerRadius
        self.registry = registry ?? nv_webview_apple_registry_shared()
    }

    public var body: some View {
        #if os(tvOS) || os(watchOS)
        RoundedRectangle(cornerRadius: cornerRadius)
            .fill(Color(.sRGB, red: 0.96, green: 0.97, blue: 0.98, opacity: 1.0))
        #else
        NvPlatformWebViewRepresentable(
            props: props,
            cornerRadius: cornerRadius,
            registry: registry
        )
        #endif
    }
}
#endif
