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
    static let nullHandle = -10
}

private final class WeakWebViewContainerBox {
    weak var view: WebViewContainerView?

    init(_ view: WebViewContainerView) {
        self.view = view
    }
}

private final class PendingWebViewEval {
    let sessionId: Int
    private let result: FlutterResult
    private var completed = false

    init(sessionId: Int, result: @escaping FlutterResult) {
        self.sessionId = sessionId
        self.result = result
    }

    func completeOnce(_ value: Any?) {
        guard !completed else { return }
        completed = true
        result(value)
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
    private var containers: [Int: WeakWebViewContainerBox] = [:]
    private var pendingEvals: [Int64: PendingWebViewEval] = [:]
    private var nextAnonymousEvalKey: Int64 = -1
    private var cancelTombstones: [Int64] = []
    private var detached = false

    var activeChannel: FlutterMethodChannel? { detached ? nil : channel }

    private static func makeDefaultWebView(_ config: WKWebViewConfiguration) -> WKWebView {
        #if os(macOS)
        return ScrollControlledWebView(frame: .zero, configuration: config)
        #else
        return WKWebView(frame: .zero, configuration: config)
        #endif
    }

    public override convenience init() {
        self.init(channel: nil, webViewFactory: Self.makeDefaultWebView)
    }

    init(
        channel: FlutterMethodChannel?,
        webViewFactory: @escaping (WKWebViewConfiguration) -> WKWebView = NvWebViewFlutterPlugin.makeDefaultWebView
    ) {
        self.channel = channel
        self.webViewFactory = webViewFactory
        super.init()
    }

    deinit {
        if Thread.isMainThread {
            detachAll()
        } else {
            let ownedChannel = channel
            let ownedSessions = Array(sessions.values)
            let ownedPending = Array(pendingEvals.values)
            DispatchQueue.main.async {
                ownedChannel?.setMethodCallHandler(nil)
                for pending in ownedPending {
                    pending.completeOnce(Self.makeError(WebViewModStatus.cancelled, "plugin detached"))
                }
                for session in ownedSessions {
                    session.teardown()
                }
            }
        }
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
    var trackedContainerCount: Int { containers.count }

    func sessionWebView(for sessionId: Int) -> WKWebView? {
        sessions[sessionId]?.webView
    }

    func session(for sessionId: Int) -> WebViewSession? {
        sessions[sessionId]
    }

    func registerContainer(_ container: WebViewContainerView, sessionId: Int, scrollable: Bool) {
        runOnMain {
            guard !self.detached, sessionId > 0 else { return }
            self.containers[sessionId] = WeakWebViewContainerBox(container)
            if let session = self.sessions[sessionId], !session.destroyed {
                if let previous = session.mountedContainer, previous !== container {
                    previous.detachWebView()
                }
                let effectiveScrollable = session.scrollableExplicitlySet ? session.scrollable : scrollable
                session.scrollable = effectiveScrollable
                session.mountedContainer = container
                container.mount(webView: session.webView, scrollable: effectiveScrollable)
            }
        }
    }

    func unregisterContainer(_ container: WebViewContainerView, sessionId: Int) {
        if let box = containers[sessionId], box.view == nil || box.view === container {
            containers.removeValue(forKey: sessionId)
        }
        if let session = sessions[sessionId], session.mountedContainer === container {
            session.mountedContainer = nil
        }
    }

    func pruneContainer(sessionId: Int) {
        if let box = containers[sessionId], box.view == nil {
            containers.removeValue(forKey: sessionId)
        }
    }

    private func liveContainer(for sessionId: Int) -> WebViewContainerView? {
        guard let box = containers[sessionId] else { return nil }
        if let view = box.view {
            return view
        }
        containers.removeValue(forKey: sessionId)
        return nil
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
            result(Self.makeError(WebViewModStatus.nullHandle, "WebView plugin detached"))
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
                session.scrollableExplicitlySet = true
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
            let viewId = Self.int64Arg(args, "viewId")
            let hasScrollable = args["scrollable"] != nil
            let scrollable = Self.boolArg(args, "scrollable", defaultValue: true)
            if let session = sessions[sid], !session.destroyed {
                if viewId != 0 {
                    session.activeViewId = viewId
                }
                if hasScrollable {
                    session.scrollable = scrollable
                    session.scrollableExplicitlySet = true
                }
                if let container = liveContainer(for: sid) {
                    if let previous = session.mountedContainer, previous !== container {
                        previous.detachWebView()
                    }
                    session.mountedContainer = container
                    container.mount(webView: session.webView, scrollable: session.scrollable)
                }
            }
            result(nil)
        case "detachView":
            let sid = Self.intArg(args, "sessionId")
            let viewId = Self.int64Arg(args, "viewId")
            if let session = sessions[sid] {
                if viewId != 0, let active = session.activeViewId, active != viewId {
                    result(nil)
                    return
                }
                session.activeViewId = nil
                if let container = session.mountedContainer {
                    container.detachWebView()
                    session.mountedContainer = nil
                }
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
        let rawPartition = args["dataPartition"]
        var validatedPartition: String?
        if let rawPartition, !(rawPartition is NSNull) {
            guard let partStr = rawPartition as? String,
                  Self.validateDataPartition(partStr) != nil
            else {
                result(Self.makeError(WebViewModStatus.invalidArg, "invalid WebView dataPartition"))
                return
            }
            validatedPartition = partStr
        }
        let ephemeral = Self.boolArg(args, "ephemeral", defaultValue: false)
        destroySession(sid)

        let session = WebViewSession(
            sessionId: sid,
            allowsBackForward: Self.boolArg(args, "allowsBackForward", defaultValue: true),
            javascriptEnabled: Self.boolArg(args, "javascriptEnabled", defaultValue: true),
            userAgent: args["userAgent"] as? String,
            dataPartition: validatedPartition,
            ephemeral: ephemeral,
            plugin: self,
            webViewFactory: webViewFactory
        )
        sessions[sid] = session
        if let container = liveContainer(for: sid) {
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
        guard message.utf8.count <= NvWebviewPolicy.webviewMaxMessageBytes else {
            result(
                Self.makeError(
                    WebViewModStatus.invalidArg,
                    "WebView message exceeds \(NvWebviewPolicy.webviewMaxMessageBytes) UTF-8 bytes"
                )
            )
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

        if reqId > 0, let idx = cancelTombstones.firstIndex(of: reqId) {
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

        let trackingKey: Int64
        if reqId > 0 {
            trackingKey = reqId
        } else {
            trackingKey = nextAnonymousEvalKey
            nextAnonymousEvalKey = nextAnonymousEvalKey == Int64.min ? -1 : nextAnonymousEvalKey - 1
        }
        let entry = PendingWebViewEval(sessionId: sid, result: result)
        if let superseded = pendingEvals.removeValue(forKey: trackingKey) {
            superseded.completeOnce(Self.makeError(WebViewModStatus.cancelled, "superseded evaluateScript"))
        }
        pendingEvals[trackingKey] = entry

        session.webView.evaluateJavaScript(script) { [weak self, weak session] value, error in
            DispatchQueue.main.async {
                guard let self else {
                    entry.completeOnce(Self.makeError(WebViewModStatus.cancelled, "plugin detached"))
                    return
                }
                guard self.pendingEvals[trackingKey] === entry else { return }
                self.pendingEvals.removeValue(forKey: trackingKey)
                if self.detached || session == nil || session?.destroyed == true {
                    entry.completeOnce(Self.makeError(WebViewModStatus.cancelled, "session destroyed"))
                    return
                }
                if let error {
                    entry.completeOnce(Self.makeError(WebViewModStatus.internalError, error.localizedDescription))
                } else {
                    entry.completeOnce(Self.stringifyJsValue(value))
                }
            }
        }
    }

    private func cancelEvaluateScript(requestId: Int64) {
        guard requestId > 0 else { return }
        if let pending = pendingEvals.removeValue(forKey: requestId) {
            pending.completeOnce(Self.makeError(WebViewModStatus.cancelled, "evaluateScript cancelled"))
        } else if !cancelTombstones.contains(requestId) {
            cancelTombstones.append(requestId)
            if cancelTombstones.count > Self.maxCancelTombstones {
                cancelTombstones.removeFirst()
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
            pending.completeOnce(Self.makeError(WebViewModStatus.cancelled, "session destroyed"))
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
            pending.completeOnce(Self.makeError(WebViewModStatus.cancelled, "plugin detached"))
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

    /// Validates `raw` against single-source `NvWebviewPolicy` rules matching `webview/src/policy.rs`
    /// and `UrlPolicy.kt`.
    static func validateNavigationUrl(_ raw: String) -> String? {
        guard raw.utf8.count <= NvWebviewPolicy.webviewMaxUrlBytes else { return nil }
        let trimmed = String(raw.drop(while: { $0 == " " }))
        guard !trimmed.isEmpty, !trimmed.hasPrefix("//") else { return nil }
        let bytes = Array(trimmed.utf8)
        for byte in bytes where byte < 0x20 || byte == 0x7F {
            return nil
        }
        if trimmed.caseInsensitiveCompare("about:blank") == .orderedSame {
            return trimmed
        }
        guard let colonIdx = bytes.firstIndex(of: 0x3A) else { return nil }
        let scheme = String(decoding: bytes[..<colonIdx], as: UTF8.self).lowercased()
        guard (scheme == "https" || scheme == "http"),
              bytes.count > colonIdx + 3,
              bytes[colonIdx + 1] == 0x2F,
              bytes[colonIdx + 2] == 0x2F
        else {
            return nil
        }
        var authLen = 0
        for byte in bytes[(colonIdx + 3)...] {
            if byte == 0x2F || byte == 0x3F || byte == 0x23 { break }
            if byte == 0x20 { return nil }
            authLen += 1
        }
        return authLen > 0 ? trimmed : nil
    }

    static func validateDataPartition(_ raw: String) -> String? {
        WebViewSession.validateDataPartition(raw)
    }

    static func clampMessageBody(_ body: String, maxBytes: Int = NvWebviewPolicy.webviewMaxMessageBytes) -> String {
        guard maxBytes > 0, !body.isEmpty else { return "" }
        guard body.utf8.count > maxBytes else { return body }
        var used = 0
        let scalars = body.unicodeScalars
        var idx = scalars.startIndex
        while idx < scalars.endIndex {
            let scalarLen = scalars[idx].utf8.count
            if used + scalarLen > maxBytes { break }
            used += scalarLen
            idx = scalars.index(after: idx)
        }
        return String(scalars[..<idx])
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
