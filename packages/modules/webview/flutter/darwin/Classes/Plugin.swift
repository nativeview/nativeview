import Foundation
import WebKit

#if os(iOS)
import Flutter
import UIKit
#elseif os(macOS)
import AppKit
import FlutterMacOS
#endif

private enum WebViewModStatus {
    static let permissionDenied = -3
    static let invalidArg = -4
    static let notFound = -5
    static let cancelled = -6
    static let internalError = -8
}

private final class PendingWebViewEval {
    let sessionId: Int
    let result: FlutterResult

    init(sessionId: Int, result: @escaping FlutterResult) {
        self.sessionId = sessionId
        self.result = result
    }
}

/// Native Darwin (iOS & macOS) Flutter plugin bridging `FlutterWebViewChannelBackend`
/// (`io.github.nativeview.webview/flutter`) and `io.github.nativeview.webview/platform_view`
/// to real `WKWebView` sessions.
@objc(NvWebViewFlutterPlugin)
public final class NvWebViewFlutterPlugin: NSObject, FlutterPlugin {
    public static let channelName = "io.github.nativeview.webview/flutter"
    public static let platformViewType = "io.github.nativeview.webview/platform_view"
    static let jsHandlerName = "nv"
    private static let maxCancelTombstones = 256

    private var channel: FlutterMethodChannel?
    private let webViewFactory: (WKWebViewConfiguration) -> WKWebView
    private var sessions: [Int: WebViewSession] = [:]
    private var containers: [Int: WebViewContainerView] = [:]
    private var pendingEvals: [Int64: PendingWebViewEval] = [:]
    private var cancelTombstones: [Int64] = []
    private var detached = false

    var activeChannel: FlutterMethodChannel? { detached ? nil : channel }

    public override convenience init() {
        self.init(channel: nil, webViewFactory: { WKWebView(frame: .zero, configuration: $0) })
    }

    init(
        channel: FlutterMethodChannel?,
        webViewFactory: @escaping (WKWebViewConfiguration) -> WKWebView = {
            WKWebView(frame: .zero, configuration: $0)
        }
    ) {
        self.channel = channel
        self.webViewFactory = webViewFactory
        super.init()
    }

    deinit {
        if Thread.isMainThread {
            detachAll()
        }
    }

    static func fallbackPlaceholder() -> NvWebViewFlutterPlugin {
        NvWebViewFlutterPlugin(channel: nil)
    }

    public static func register(with registrar: FlutterPluginRegistrar) {
        #if os(iOS)
        let messenger = registrar.messenger()
        #elseif os(macOS)
        let messenger = registrar.messenger
        #endif
        let channel = FlutterMethodChannel(name: channelName, binaryMessenger: messenger)
        let instance = NvWebViewFlutterPlugin(channel: channel)
        registrar.addMethodCallDelegate(instance, channel: channel)
        registrar.register(WebViewPlatformViewFactory(plugin: instance), withId: platformViewType)
        registrar.publish(instance)
    }

    #if os(iOS)
    public func detachFromEngine(for registrar: FlutterPluginRegistrar) {
        runOnMain { self.detachAll() }
    }
    #endif

    public func detach() {
        runOnMain { self.detachAll() }
    }

    var sessionCount: Int { sessions.count }

    func sessionWebView(for sessionId: Int) -> WKWebView? {
        sessions[sessionId]?.webView
    }

    func registerContainer(_ container: WebViewContainerView, sessionId: Int, scrollable: Bool) {
        runOnMain {
            guard !self.detached, sessionId > 0 else { return }
            self.containers[sessionId] = container
            if let session = self.sessions[sessionId], !session.destroyed {
                session.mountedContainer = container
                session.scrollable = scrollable
                container.mount(webView: session.webView, scrollable: scrollable)
            }
        }
    }

    func unregisterContainer(_ container: WebViewContainerView, sessionId: Int) {
        if containers[sessionId] === container {
            containers.removeValue(forKey: sessionId)
        }
        if let session = sessions[sessionId], session.mountedContainer === container {
            session.mountedContainer = nil
        }
    }

    func unregisterContainerByAddress(sessionId: Int) {
        if let session = sessions[sessionId], session.mountedContainer == nil {
            containers.removeValue(forKey: sessionId)
        }
    }

    func emitToFlutter(_ method: String, arguments: [String: Any]) {
        runOnMain {
            guard !self.detached else { return }
            self.channel?.invokeMethod(method, arguments: arguments)
        }
    }

    public func handle(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
        runOnMain {
            self.handleOnMain(call, result: result)
        }
    }

    private func handleOnMain(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
        if detached {
            result(Self.makeError(WebViewModStatus.notFound, "WebView plugin detached"))
            return
        }
        let args = call.arguments as? [String: Any] ?? [:]
        switch call.method {
        case "capabilities":
            result([
                "supported": true,
                "supportsEvaluateScript": true,
                "supportsPostMessage": true,
                "supportsHistoryQuery": true,
                "supportsLoadHtml": true,
            ])
        case "createSession":
            handleCreateSession(args, result: result)
        case "destroySession":
            let sid = Self.intArg(args, "sessionId")
            destroySession(sid)
            result(nil)
        case "navigate":
            handleNavigate(args, result: result)
        case "loadHtml":
            handleLoadHtml(args, result: result)
        case "reload":
            withSession(args, result: result) { $0.webView.reload() }
        case "stopLoading":
            withSession(args, result: result) { $0.webView.stopLoading() }
        case "goBack":
            handleHistoryStep(args, forward: false, result: result)
        case "goForward":
            handleHistoryStep(args, forward: true, result: result)
        case "setAllowsBackForward":
            let enabled = Self.boolArg(args, "enabled", defaultValue: true)
            withSession(args, result: result) { session in
                session.allowsBackForward = enabled
                session.webView.allowsBackForwardNavigationGestures = enabled
            }
        case "setScrollable":
            let scrollable = Self.boolArg(args, "scrollable", defaultValue: true)
            withSession(args, result: result) { session in
                session.scrollable = scrollable
                session.mountedContainer?.applyScrollable(scrollable)
            }
        case "postMessage":
            handlePostMessage(args, result: result)
        case "evaluateScript":
            handleEvaluateScript(args, result: result)
        case "cancelEvaluateScript":
            let reqId = Self.int64Arg(args, "requestId")
            cancelEvaluateScript(requestId: reqId)
            result(nil)
        case "attachView":
            let sid = Self.intArg(args, "sessionId")
            let scrollable = Self.boolArg(args, "scrollable", defaultValue: true)
            if let session = sessions[sid], !session.destroyed {
                session.scrollable = scrollable
                if let container = containers[sid] {
                    session.mountedContainer = container
                    container.mount(webView: session.webView, scrollable: scrollable)
                }
            }
            result(nil)
        case "detachView":
            let sid = Self.intArg(args, "sessionId")
            if let session = sessions[sid], let container = session.mountedContainer {
                container.detachWebView()
                session.mountedContainer = nil
            }
            result(nil)
        default:
            result(FlutterMethodNotImplemented)
        }
    }

    private func handleCreateSession(_ args: [String: Any], result: @escaping FlutterResult) {
        let sid = Self.intArg(args, "sessionId")
        guard sid > 0 else {
            result(Self.makeError(WebViewModStatus.invalidArg, "sessionId must be positive"))
            return
        }
        let initialUrl = args["initialUrl"] as? String ?? ""
        var validatedInitial: URL?
        var trimmedInitial = ""
        if !initialUrl.isEmpty {
            guard let safe = Self.validateNavigationUrl(initialUrl), let parsed = URL(string: safe) else {
                result(Self.makeError(WebViewModStatus.invalidArg, "blocked initial WebView URL"))
                return
            }
            trimmedInitial = safe
            validatedInitial = parsed
        }
        destroySession(sid)

        let session = WebViewSession(
            sessionId: sid,
            allowsBackForward: Self.boolArg(args, "allowsBackForward", defaultValue: true),
            javascriptEnabled: Self.boolArg(args, "javascriptEnabled", defaultValue: true),
            userAgent: args["userAgent"] as? String,
            plugin: self,
            webViewFactory: webViewFactory
        )
        sessions[sid] = session
        if let container = containers[sid] {
            session.mountedContainer = container
            session.scrollable = container.currentScrollable
            container.mount(webView: session.webView, scrollable: container.currentScrollable)
        }
        if let url = validatedInitial {
            session.lastRequestedUrl = trimmedInitial
            session.webView.load(URLRequest(url: url))
        }
        result(nil)
    }

    private func handleNavigate(_ args: [String: Any], result: @escaping FlutterResult) {
        let rawUrl = args["url"] as? String ?? ""
        guard let safe = Self.validateNavigationUrl(rawUrl), let url = URL(string: safe) else {
            result(Self.makeError(WebViewModStatus.invalidArg, "blocked WebView URL"))
            return
        }
        withSession(args, result: result) { session in
            session.lastRequestedUrl = safe
            session.webView.load(URLRequest(url: url))
        }
    }

    private func handleLoadHtml(_ args: [String: Any], result: @escaping FlutterResult) {
        let html = args["html"] as? String ?? ""
        let rawBase = args["baseUrl"] as? String
        var baseUrl: URL?
        var effectiveBase = "about:blank"
        if let rawBase, !rawBase.isEmpty {
            guard let safe = Self.validateNavigationUrl(rawBase), let parsed = URL(string: safe) else {
                result(Self.makeError(WebViewModStatus.invalidArg, "blocked WebView baseUrl"))
                return
            }
            baseUrl = parsed
            effectiveBase = safe
        }
        withSession(args, result: result) { session in
            session.lastRequestedUrl = effectiveBase
            session.webView.loadHTMLString(html, baseURL: baseUrl)
        }
    }

    private func handleHistoryStep(_ args: [String: Any], forward: Bool, result: @escaping FlutterResult) {
        let sid = Self.intArg(args, "sessionId")
        guard let session = sessions[sid], !session.destroyed else {
            result(Self.makeError(WebViewModStatus.notFound, "unknown WebView session \(sid)"))
            return
        }
        guard session.allowsBackForward else {
            result(Self.makeError(WebViewModStatus.permissionDenied, "back/forward navigation disabled"))
            return
        }
        if forward {
            if session.webView.canGoForward { session.webView.goForward() }
        } else {
            if session.webView.canGoBack { session.webView.goBack() }
        }
        result(nil)
    }

    private func handlePostMessage(_ args: [String: Any], result: @escaping FlutterResult) {
        let sid = Self.intArg(args, "sessionId")
        let message = args["message"] as? String ?? ""
        guard let session = sessions[sid], !session.destroyed else {
            result(Self.makeError(WebViewModStatus.notFound, "unknown WebView session \(sid)"))
            return
        }
        guard session.javascriptEnabled else {
            result(Self.makeError(WebViewModStatus.permissionDenied, "JavaScript disabled"))
            return
        }
        guard let jsonLiteral = Self.jsonStringLiteral(message) else {
            result(Self.makeError(WebViewModStatus.internalError, "failed to encode script message"))
            return
        }
        let js = "window.dispatchEvent(new MessageEvent('message',{data:\(jsonLiteral)}));"
        session.webView.evaluateJavaScript(js, completionHandler: nil)
        result(nil)
    }

    private func handleEvaluateScript(_ args: [String: Any], result: @escaping FlutterResult) {
        let sid = Self.intArg(args, "sessionId")
        let script = args["script"] as? String ?? ""
        let reqId = Self.int64Arg(args, "requestId")

        if reqId != 0, let idx = cancelTombstones.firstIndex(of: reqId) {
            cancelTombstones.remove(at: idx)
            result(Self.makeError(WebViewModStatus.cancelled, "evaluateScript cancelled"))
            return
        }
        guard let session = sessions[sid], !session.destroyed else {
            result(Self.makeError(WebViewModStatus.notFound, "unknown WebView session \(sid)"))
            return
        }
        guard session.javascriptEnabled else {
            result(Self.makeError(WebViewModStatus.permissionDenied, "JavaScript disabled"))
            return
        }

        let entry = PendingWebViewEval(sessionId: sid, result: result)
        if reqId != 0 {
            if let superseded = pendingEvals.removeValue(forKey: reqId) {
                superseded.result(Self.makeError(WebViewModStatus.cancelled, "superseded evaluateScript"))
            }
            pendingEvals[reqId] = entry
        }

        session.webView.evaluateJavaScript(script) { [weak self] value, error in
            DispatchQueue.main.async {
                guard let self else { return }
                if reqId != 0 {
                    guard self.pendingEvals[reqId] === entry else { return }
                    self.pendingEvals.removeValue(forKey: reqId)
                }
                if let error {
                    entry.result(Self.makeError(WebViewModStatus.internalError, error.localizedDescription))
                } else {
                    entry.result(Self.stringifyJsValue(value))
                }
            }
        }
    }

    private func cancelEvaluateScript(requestId: Int64) {
        guard requestId != 0 else { return }
        if let pending = pendingEvals.removeValue(forKey: requestId) {
            pending.result(Self.makeError(WebViewModStatus.cancelled, "evaluateScript cancelled"))
        } else {
            if !cancelTombstones.contains(requestId) {
                cancelTombstones.append(requestId)
                if cancelTombstones.count > Self.maxCancelTombstones {
                    cancelTombstones.removeFirst()
                }
            }
        }
    }

    private func destroySession(_ sessionId: Int) {
        if let existing = sessions.removeValue(forKey: sessionId) {
            existing.teardown()
        }
        let cancelled = pendingEvals.filter { $0.value.sessionId == sessionId }
        for (reqId, pending) in cancelled {
            pendingEvals.removeValue(forKey: reqId)
            pending.result(Self.makeError(WebViewModStatus.cancelled, "session destroyed"))
        }
    }

    private func detachAll() {
        detached = true
        channel?.setMethodCallHandler(nil)
        channel = nil
        let allPending = Array(pendingEvals.values)
        pendingEvals.removeAll()
        cancelTombstones.removeAll()
        for pending in allPending {
            pending.result(Self.makeError(WebViewModStatus.cancelled, "plugin detached"))
        }
        for session in sessions.values {
            session.teardown()
        }
        sessions.removeAll()
        containers.removeAll()
    }

    private func withSession(
        _ args: [String: Any],
        result: @escaping FlutterResult,
        body: (WebViewSession) -> Void
    ) {
        let sid = Self.intArg(args, "sessionId")
        guard let session = sessions[sid], !session.destroyed else {
            result(Self.makeError(WebViewModStatus.notFound, "unknown WebView session \(sid)"))
            return
        }
        body(session)
        result(nil)
    }

    private func runOnMain(_ work: @escaping () -> Void) {
        if Thread.isMainThread {
            work()
        } else {
            DispatchQueue.main.async(execute: work)
        }
    }

    static func validateNavigationUrl(_ raw: String) -> String? {
        guard !raw.isEmpty else { return nil }
        let trimmed = String(raw.drop(while: { $0 == " " }))
        guard !trimmed.isEmpty, !trimmed.hasPrefix("//") else { return nil }
        for byte in trimmed.utf8 where byte < 0x20 || byte == 0x7F {
            return nil
        }
        if trimmed.caseInsensitiveCompare("about:blank") == .orderedSame {
            return trimmed
        }
        guard let components = URLComponents(string: trimmed),
              let scheme = components.scheme?.lowercased(),
              scheme == "https" || scheme == "http",
              let host = components.host, !host.isEmpty
        else {
            return nil
        }
        return trimmed
    }

    static func jsonStringLiteral(_ value: String) -> String? {
        guard let data = try? JSONSerialization.data(withJSONObject: [value], options: []),
              data.count >= 2,
              let wrapped = String(data: data, encoding: .utf8)
        else {
            return nil
        }
        return String(wrapped.dropFirst().dropLast())
    }

    static func stringifyJsValue(_ value: Any?) -> String {
        guard let value else { return "undefined" }
        if value is NSNull { return "null" }
        if let str = value as? String { return str }
        if let num = value as? NSNumber {
            if CFGetTypeID(num) == CFBooleanGetTypeID() {
                return num.boolValue ? "true" : "false"
            }
            return num.stringValue
        }
        if JSONSerialization.isValidJSONObject(value),
           let data = try? JSONSerialization.data(withJSONObject: value, options: []),
           let json = String(data: data, encoding: .utf8) {
            return json
        }
        return String(describing: value)
    }

    private static func makeError(_ status: Int, _ message: String) -> FlutterError {
        FlutterError(code: "NV_\(status)", message: message, details: nil)
    }

    private static func intArg(_ args: [String: Any], _ key: String) -> Int {
        (args[key] as? NSNumber)?.intValue ?? 0
    }

    private static func int64Arg(_ args: [String: Any], _ key: String) -> Int64 {
        (args[key] as? NSNumber)?.int64Value ?? 0
    }

    private static func boolArg(_ args: [String: Any], _ key: String, defaultValue: Bool) -> Bool {
        (args[key] as? NSNumber)?.boolValue ?? defaultValue
    }
}
