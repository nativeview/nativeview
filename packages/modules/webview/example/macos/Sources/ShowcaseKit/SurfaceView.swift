import AppKit
import NativeViewWebViewSwiftUI
import SwiftUI

/// SwiftUI view embedding a live `WKWebView` session through `NativeViewWebViewSwiftUI`'s
/// `NvWebViewHostView` with 1-to-1 mount lock semantics and clean dismantle detachment.
public struct WebViewSurfaceRepresentable: NSViewRepresentable {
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

    public func makeNSView(context _: Context) -> NvWebViewHostView {
        let hostView = NvWebViewHostView(frame: .zero, registry: registry)
        hostView.apply(sessionId: sessionId, scrollEnabled: scrollable, cornerRadius: cornerRadius)
        return hostView
    }

    public func updateNSView(_ nsView: NvWebViewHostView, context _: Context) {
        nsView.apply(sessionId: sessionId, scrollEnabled: scrollable, cornerRadius: cornerRadius)
    }

    public static func dismantleNSView(_ nsView: NvWebViewHostView, coordinator _: ()) {
        nsView.detachSession()
    }
}
