#if canImport(AppKit)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif
import NativeViewWebViewApple
import NativeViewWebViewAppleCore
import SwiftUI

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
