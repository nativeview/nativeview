import Foundation
import WebKit

#if os(iOS)
import Flutter
import UIKit
public typealias NvWebViewNativeView = UIView
#elseif os(macOS)
import AppKit
import FlutterMacOS
public typealias NvWebViewNativeView = NSView

/// macOS `WKWebView` subclass that gates trackpad/mouse wheel scrolling cleanly when
/// `scrollable == false` and forwards blocked scroll events to `nextResponder` (e.g. a parent
/// Flutter scrollable).
final class ScrollControlledWebView: WKWebView {
    var scrollingEnabled: Bool = true

    override func scrollWheel(with event: NSEvent) {
        if scrollingEnabled {
            super.scrollWheel(with: event)
        } else {
            nextResponder?.scrollWheel(with: event)
        }
    }
}
#endif

/// PlatformView host container that mounts a session's `WKWebView` and detaches cleanly on
/// teardown without destroying the underlying Dart-managed session.
final class WebViewContainerView: NvWebViewNativeView {
    let sessionId: Int
    private weak var plugin: NvWebViewFlutterPlugin?
    private weak var mountedWebView: WKWebView?
    private var scrollable: Bool

    init(frame: CGRect, sessionId: Int, scrollable: Bool, plugin: NvWebViewFlutterPlugin?) {
        self.sessionId = sessionId
        self.scrollable = scrollable
        self.plugin = plugin
        super.init(frame: frame)
        #if os(iOS)
        clipsToBounds = true
        #elseif os(macOS)
        wantsLayer = true
        if #available(macOS 14.0, *) {
            clipsToBounds = true
        }
        layer?.masksToBounds = true
        #endif
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    deinit {
        let sid = sessionId
        let weakPlugin = plugin
        if Thread.isMainThread {
            detachWebView()
            weakPlugin?.unregisterContainer(self, sessionId: sid)
        } else {
            DispatchQueue.main.async {
                weakPlugin?.pruneContainer(sessionId: sid)
            }
        }
    }

    func mount(webView: WKWebView, scrollable: Bool) {
        self.scrollable = scrollable
        if mountedWebView !== webView {
            if let existing = mountedWebView, existing.superview === self {
                existing.removeFromSuperview()
            }
            if webView.superview !== self {
                webView.removeFromSuperview()
                webView.frame = bounds
                #if os(iOS)
                webView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
                #elseif os(macOS)
                webView.autoresizingMask = [.width, .height]
                #endif
                addSubview(webView)
            }
            mountedWebView = webView
        }
        applyScrollable(scrollable)
    }

    func applyScrollable(_ enabled: Bool) {
        scrollable = enabled
        guard let webView = mountedWebView else { return }
        #if os(iOS)
        webView.scrollView.isScrollEnabled = enabled
        webView.scrollView.bounces = enabled
        #elseif os(macOS)
        if let controlled = webView as? ScrollControlledWebView {
            controlled.scrollingEnabled = enabled
        }
        #endif
    }

    func detachWebView() {
        if let existing = mountedWebView, existing.superview === self {
            existing.removeFromSuperview()
        }
        mountedWebView = nil
    }

    var currentScrollable: Bool { scrollable }

    #if os(iOS)
    override func willMove(toWindow newWindow: UIWindow?) {
        super.willMove(toWindow: newWindow)
        if newWindow == nil, window != nil {
            detachWebView()
            plugin?.unregisterContainer(self, sessionId: sessionId)
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        mountedWebView?.frame = bounds
    }
    #elseif os(macOS)
    override func viewWillMove(toWindow newWindow: NSWindow?) {
        super.viewWillMove(toWindow: newWindow)
        if newWindow == nil, window != nil {
            detachWebView()
            plugin?.unregisterContainer(self, sessionId: sessionId)
        }
    }

    override func scrollWheel(with event: NSEvent) {
        if scrollable {
            super.scrollWheel(with: event)
        } else {
            nextResponder?.scrollWheel(with: event)
        }
    }

    override func layout() {
        super.layout()
        mountedWebView?.frame = bounds
    }
    #endif
}

#if os(iOS)
final class WebViewPlatformViewWrapper: NSObject, FlutterPlatformView {
    private let container: WebViewContainerView

    init(container: WebViewContainerView) {
        self.container = container
        super.init()
    }

    func view() -> UIView {
        container
    }
}
#endif

/// `FlutterPlatformViewFactory` registered under `io.github.nativeview.webview/platform_view`.
final class WebViewPlatformViewFactory: NSObject, FlutterPlatformViewFactory {
    private weak var plugin: NvWebViewFlutterPlugin?

    init(plugin: NvWebViewFlutterPlugin) {
        self.plugin = plugin
        super.init()
    }

    #if os(iOS)
    func createArgsCodec() -> FlutterMessageCodec & NSObjectProtocol {
        FlutterStandardMessageCodec.sharedInstance()
    }

    func create(
        withFrame frame: CGRect,
        viewIdentifier viewId: Int64,
        arguments args: Any?
    ) -> FlutterPlatformView {
        let container = makeContainer(frame: frame, arguments: args)
        return WebViewPlatformViewWrapper(container: container)
    }
    #elseif os(macOS)
    func createArgsCodec() -> (FlutterMessageCodec & NSObjectProtocol)? {
        FlutterStandardMessageCodec.sharedInstance()
    }

    func create(withViewIdentifier viewId: Int64, arguments args: Any?) -> NSView {
        makeContainer(frame: .zero, arguments: args)
    }
    #endif

    private func makeContainer(frame: CGRect, arguments args: Any?) -> WebViewContainerView {
        let params = args as? [String: Any] ?? [:]
        let sid = (params["sessionId"] as? NSNumber)?.intValue ?? 0
        let scrollable = (params["scrollable"] as? NSNumber)?.boolValue ?? true
        let owner = plugin
        let container = WebViewContainerView(
            frame: frame,
            sessionId: sid,
            scrollable: scrollable,
            plugin: owner
        )
        owner?.registerContainer(container, sessionId: sid, scrollable: scrollable)
        return container
    }
}
