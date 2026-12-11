import CommonCrypto
import Foundation
import WebKit

#if os(iOS)
import Flutter
import UIKit
#elseif os(macOS)
import AppKit
import FlutterMacOS
#endif

private final class WeakScriptMessageProxy: NSObject, WKScriptMessageHandler {
    weak var owner: WebViewSession?

    init(owner: WebViewSession) {
        self.owner = owner
    }

    func userContentController(
        _ userContentController: WKUserContentController,
        didReceive message: WKScriptMessage
    ) {
        owner?.handleScriptMessage(message)
    }
}

final class WebViewSession: NSObject, WKNavigationDelegate {
    let sessionId: Int
    let webView: WKWebView
    let contentController: WKUserContentController
    var allowsBackForward: Bool
    let javascriptEnabled: Bool
    let dataPartition: String?
    let ephemeral: Bool
    var lastRequestedUrl: String = ""
    var scrollable: Bool = true
    var scrollableExplicitlySet: Bool = false
    var activeViewId: Int64?
    var destroyed: Bool = false
    weak var mountedContainer: WebViewContainerView?
    weak var plugin: NvWebViewFlutterPlugin?
    private var progressObservation: NSKeyValueObservation?

    static func validateDataPartition(_ raw: String) -> String? {
        let bytes = Array(raw.utf8)
        guard !bytes.isEmpty, bytes.count <= NvWebviewPolicy.webviewMaxDataPartitionBytes else {
            return nil
        }
        if bytes.count == 1 && bytes[0] == 0x2E { return nil }
        var prevDot = false
        for byte in bytes {
            let isAlnum = (byte >= 0x41 && byte <= 0x5A)
                || (byte >= 0x61 && byte <= 0x7A)
                || (byte >= 0x30 && byte <= 0x39)
            guard isAlnum || byte == 0x2E || byte == 0x5F || byte == 0x2D else { return nil }
            if byte == 0x2E {
                if prevDot { return nil }
                prevDot = true
            } else {
                prevDot = false
            }
        }
        return raw
    }

    private static func partitionUuid(for partition: String) -> UUID {
        let prefix = "nv.webview.partition.v1:"
        var input = Data(prefix.utf8)
        input.append(contentsOf: partition.utf8)
        var digest = [UInt8](repeating: 0, count: Int(CC_SHA256_DIGEST_LENGTH))
        input.withUnsafeBytes { raw in
            _ = CC_SHA256(raw.baseAddress, CC_LONG(raw.count), &digest)
        }
        // RFC 9562 version 8 (custom) / variant 1 UUID derived from SHA-256 bytes.
        digest[6] = (digest[6] & 0x0F) | 0x80
        digest[8] = (digest[8] & 0x3F) | 0x80
        let tuple: uuid_t = (
            digest[0], digest[1], digest[2], digest[3],
            digest[4], digest[5], digest[6], digest[7],
            digest[8], digest[9], digest[10], digest[11],
            digest[12], digest[13], digest[14], digest[15]
        )
        return UUID(uuid: tuple)
    }

    init(
        sessionId: Int,
        allowsBackForward: Bool,
        javascriptEnabled: Bool,
        userAgent: String?,
        dataPartition: String?,
        ephemeral: Bool,
        plugin: NvWebViewFlutterPlugin,
        webViewFactory: (WKWebViewConfiguration) -> WKWebView
    ) {
        self.sessionId = sessionId
        self.allowsBackForward = allowsBackForward
        self.javascriptEnabled = javascriptEnabled
        self.dataPartition = dataPartition
        self.ephemeral = ephemeral
        self.plugin = plugin

        let config = WKWebViewConfiguration()
        if ephemeral {
            config.websiteDataStore = .nonPersistent()
        } else if let dataPartition {
            if #available(iOS 17.0, macOS 14.0, *) {
                config.websiteDataStore = WKWebsiteDataStore(forIdentifier: Self.partitionUuid(for: dataPartition))
            } else {
                // Never fall back to .default(), which would leak cookies across partitions.
                config.websiteDataStore = .nonPersistent()
            }
        }
        let ucc = WKUserContentController()
        config.userContentController = ucc
        let prefs = WKWebpagePreferences()
        prefs.allowsContentJavaScript = javascriptEnabled
        config.defaultWebpagePreferences = prefs
        self.contentController = ucc
        self.webView = webViewFactory(config)
        super.init()

        let proxy = WeakScriptMessageProxy(owner: self)
        ucc.add(proxy, name: NvWebViewFlutterPlugin.jsHandlerName)
        webView.navigationDelegate = self
        webView.allowsBackForwardNavigationGestures = allowsBackForward
        if let ua = userAgent, !ua.isEmpty {
            webView.customUserAgent = ua
        }
        progressObservation = webView.observe(\.estimatedProgress, options: [.new]) { [weak self] wv, _ in
            guard let self, !self.destroyed else { return }
            let raw = wv.estimatedProgress
            let clamped = raw.isFinite ? min(max(raw, 0.0), 1.0) : 0.0
            let bps = Int((clamped * 10_000.0).rounded())
            self.plugin?.emitToFlutter(
                "onProgressChanged",
                arguments: ["sessionId": self.sessionId, "progressBps": bps]
            )
        }
    }

    deinit {
        progressObservation?.invalidate()
        guard !destroyed else { return }
        let ucc = contentController
        let wv = webView
        let handlerName = NvWebViewFlutterPlugin.jsHandlerName
        if Thread.isMainThread {
            ucc.removeScriptMessageHandler(forName: handlerName)
            wv.navigationDelegate = nil
            wv.stopLoading()
            wv.removeFromSuperview()
        } else {
            DispatchQueue.main.async {
                ucc.removeScriptMessageHandler(forName: handlerName)
                wv.navigationDelegate = nil
                wv.stopLoading()
                wv.removeFromSuperview()
            }
        }
    }

    func handleScriptMessage(_ message: WKScriptMessage) {
        handleScriptMessageBody(message.body)
    }

    func handleScriptMessageBody(_ rawBody: Any) {
        guard !destroyed, javascriptEnabled else { return }
        let rawText: String
        if let text = rawBody as? String {
            rawText = text
        } else {
            rawText = NvWebViewFlutterPlugin.stringifyJsValue(rawBody)
        }
        let body = NvWebViewFlutterPlugin.clampMessageBody(rawText)
        plugin?.emitToFlutter(
            "onScriptMessage",
            arguments: ["sessionId": sessionId, "body": body]
        )
    }

    func teardown() {
        guard !destroyed else { return }
        destroyed = true
        activeViewId = nil
        progressObservation?.invalidate()
        progressObservation = nil
        contentController.removeScriptMessageHandler(forName: NvWebViewFlutterPlugin.jsHandlerName)
        webView.navigationDelegate = nil
        webView.stopLoading()
        mountedContainer?.detachWebView()
        mountedContainer = nil
        webView.removeFromSuperview()
    }

    // MARK: WKNavigationDelegate

    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationAction: WKNavigationAction,
        decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
        decidePolicy(forUrl: navigationAction.request.url?.absoluteString ?? "", decisionHandler: decisionHandler)
    }

    func decidePolicy(forUrl urlString: String, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard !destroyed else {
            decisionHandler(.cancel)
            return
        }
        guard NvWebViewFlutterPlugin.validateNavigationUrl(urlString) != nil else {
            decisionHandler(.cancel)
            return
        }
        guard let channel = plugin?.activeChannel else {
            decisionHandler(.allow)
            return
        }
        channel.invokeMethod(
            "shouldAllowNavigation",
            arguments: ["sessionId": sessionId, "url": urlString]
        ) { [weak self] reply in
            DispatchQueue.main.async {
                guard let self, !self.destroyed else {
                    decisionHandler(.cancel)
                    return
                }
                if let allowed = reply as? Bool {
                    decisionHandler(allowed ? .allow : .cancel)
                } else if (reply as AnyObject?) === FlutterMethodNotImplemented {
                    decisionHandler(.allow)
                } else {
                    decisionHandler(.cancel)
                }
            }
        }
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        guard !destroyed else { return }
        let url = (webView.url?.absoluteString).flatMap { $0.isEmpty ? nil : $0 } ?? lastRequestedUrl
        if !url.isEmpty { lastRequestedUrl = url }
        plugin?.emitToFlutter(
            "onNavigationStarted",
            arguments: ["sessionId": sessionId, "url": url]
        )
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        guard !destroyed else { return }
        let url = (webView.url?.absoluteString).flatMap { $0.isEmpty ? nil : $0 } ?? lastRequestedUrl
        if !url.isEmpty { lastRequestedUrl = url }
        plugin?.emitToFlutter(
            "onNavigationFinished",
            arguments: [
                "sessionId": sessionId,
                "url": url,
                "canGoBack": allowsBackForward && webView.canGoBack,
                "canGoForward": allowsBackForward && webView.canGoForward,
            ]
        )
    }

    func webView(
        _ webView: WKWebView,
        didFailProvisionalNavigation navigation: WKNavigation!,
        withError error: Error
    ) {
        reportNavigationError(error)
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        reportNavigationError(error)
    }

    private func reportNavigationError(_ error: Error) {
        guard !destroyed else { return }
        let nsError = error as NSError
        if nsError.domain == NSURLErrorDomain && nsError.code == NSURLErrorCancelled {
            return
        }
        plugin?.emitToFlutter(
            "onNavigationError",
            arguments: [
                "sessionId": sessionId,
                "code": nsError.code,
                "message": nsError.localizedDescription,
                "isMainFrame": true,
            ]
        )
    }
}
