import CNvAbi
import Foundation
import NativeViewHost
import NativeViewWebViewApple

/// Testable SwiftUI controller exercising `AppleWebViewHost` (`WKWebView`), live wire-decoded
/// push events, navigation history, script evaluation, and single-source URL-policy enforcement.
@MainActor
public final class WebViewShowcaseController: ObservableObject {
    nonisolated public static let activeSurfaceId: UInt32 = 1
    private static let maxEventLogEntries = 80

    @Published public var urlInput: String = NavigationPreset.all[0].url
    @Published public var messageInput: String = DemoDocuments.defaultMessage
    @Published public var scriptInput: String = DemoDocuments.defaultScript
    @Published public var allowsBackForward: Bool = true
    @Published public var scrollable: Bool = true

    @Published public private(set) var capabilities: WebViewCapabilities?
    @Published public private(set) var sessionId: UInt32 = 0
    @Published public private(set) var navigationState: WebViewNavigationState?
    @Published public private(set) var currentUrl: String = ""
    @Published public private(set) var lastEvalResult: String?
    @Published public private(set) var isEvaluating: Bool = false
    @Published public private(set) var postedMessageCount: Int = 0
    @Published public private(set) var receivedMessageCount: Int = 0
    @Published public private(set) var lastPageMessage: String?
    @Published public private(set) var lastOperation: String = "Idle"
    @Published public private(set) var lastError: String?
    @Published public private(set) var events: [LogEventEntry] = []

    nonisolated private let host: AppleWebViewHost
    nonisolated private let sinkBridge = EventSinkBridge()
    nonisolated private let activeSurface = NvSurfaceToken(surface_id: activeSurfaceId, reload_gen: 1)
    private var nextEvalRequestId: UInt64 = 1
    private var pendingEvalRequestId: UInt64?
    private var nextEventId: Int = 1

    public init(isolated: Bool = true, autoStartDemo: Bool = false) {
        self.host = AppleWebViewHost(isolated: isolated)

        let onPush: @Sendable (DecodedWebViewPushEvent) -> Void = { [weak self] event in
            if Thread.isMainThread {
                MainActor.assumeIsolated {
                    self?.handlePushEvent(event)
                }
            } else {
                Task { @MainActor [weak self] in
                    self?.handlePushEvent(event)
                }
            }
        }
        sinkBridge.setHandler(onPush)
        let ctx = Unmanaged.passUnretained(sinkBridge).toOpaque()
        host.setEventSink(NvDirectEventSink(sink_ctx: ctx, emit_fn: webViewSinkTrampoline))

        queryCapabilities()
        if autoStartDemo {
            createSession(initialUrl: "")
            loadDemoHtml()
        }
    }

    deinit {
        sinkBridge.setHandler(nil)
        host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        host.onSurfaceTeardown(surface: activeSurface)
    }

    /// Underlying registry pointer passed to `WebViewSurfaceRepresentable`.
    public var registryRef: OpaquePointer { host.registryRef }

    /// Queries native WebView capabilities (`AppleWebViewHost.capabilities`).
    public func queryCapabilities() {
        do {
            let caps = try host.capabilities(surface: activeSurface)
            capabilities = caps
            lastError = nil
            lastOperation = "Queried capabilities"
            appendLog(
                kind: .control,
                summary: "capabilities",
                detail: "supported=\(caps.supported) eval=\(caps.supportsEvaluateScript) postMsg=\(caps.supportsPostMessage) history=\(caps.supportsHistoryQuery) loadHtml=\(caps.supportsLoadHtml)"
            )
        } catch {
            recordError(action: "capabilities", error: error)
        }
    }

    /// Creates a new `WKWebView` session; keeps any existing session alive if `initialUrl` is rejected.
    @discardableResult
    public func createSession(
        initialUrl: String? = nil,
        allowsBackForward: Bool? = nil,
        javascriptEnabled: Bool = true
    ) -> UInt32? {
        let targetUrl = initialUrl ?? urlInput
        let allowBF = allowsBackForward ?? self.allowsBackForward
        let config = WebViewConfig(
            initialUrl: targetUrl,
            allowsBackForward: allowBF,
            javascriptEnabled: javascriptEnabled,
            userAgent: nil
        )
        do {
            let created = try host.createSession(surface: activeSurface, config: config)
            if let reqId = pendingEvalRequestId {
                host.cancel(surface: activeSurface, requestId: reqId)
                pendingEvalRequestId = nil
                isEvaluating = false
            }
            if sessionId != 0 {
                try? host.closeSession(surface: activeSurface, sessionId: sessionId)
            }
            sessionId = created
            self.allowsBackForward = allowBF
            lastEvalResult = nil
            lastError = nil
            lastOperation = "Created session #\(created)"
            appendLog(
                kind: .control,
                summary: "createSession",
                detail: "session #\(created) initialUrl=\(targetUrl.isEmpty ? "(empty)" : targetUrl)"
            )
            refreshNavigationState(recordLog: false)
            return created
        } catch {
            recordError(action: "createSession", error: error)
            return nil
        }
    }

    /// Loads the offline interactive HTML document into the active session.
    public func loadDemoHtml(secondary: Bool = false) {
        guard ensureActiveSession(for: "loadHtml") else { return }
        let html = secondary ? DemoDocuments.secondaryHtml : DemoDocuments.interactiveHtml
        let baseUrl = secondary
            ? "\(DemoDocuments.defaultBaseUrl)/secondary"
            : DemoDocuments.defaultBaseUrl
        do {
            try host.loadHtml(surface: activeSurface, sessionId: sessionId, html: html, baseUrl: baseUrl)
            lastError = nil
            lastOperation = secondary ? "Loaded secondary HTML" : "Loaded interactive HTML"
            appendLog(kind: .control, summary: "loadHtml", detail: "session #\(sessionId) base=\(baseUrl)")
            refreshNavigationState(recordLog: false)
        } catch {
            recordError(action: "loadHtml", error: error)
        }
    }

    /// Navigates the active session to `url` (validated by single-source URL policy).
    public func navigate(_ url: String? = nil) {
        guard ensureActiveSession(for: "navigate") else { return }
        let target = url ?? urlInput
        do {
            try host.navigate(surface: activeSurface, sessionId: sessionId, url: target)
            lastError = nil
            lastOperation = "Navigated to \(target)"
            appendLog(kind: .control, summary: "navigate", detail: target)
            refreshNavigationState(recordLog: false)
        } catch {
            recordError(action: "navigate", error: error)
        }
    }

    /// Reloads the active session's current page.
    public func reload() {
        guard ensureActiveSession(for: "reload") else { return }
        do {
            try host.reload(surface: activeSurface, sessionId: sessionId)
            lastError = nil
            lastOperation = "Reloaded session #\(sessionId)"
            appendLog(kind: .control, summary: "reload", detail: "session #\(sessionId)")
            refreshNavigationState(recordLog: false)
        } catch {
            recordError(action: "reload", error: error)
        }
    }

    /// Stops any in-flight navigation on the active session.
    public func stopLoading() {
        guard ensureActiveSession(for: "stopLoading") else { return }
        do {
            try host.stopLoading(surface: activeSurface, sessionId: sessionId)
            lastError = nil
            lastOperation = "Stopped loading"
            appendLog(kind: .control, summary: "stopLoading", detail: "session #\(sessionId)")
            refreshNavigationState(recordLog: false)
        } catch {
            recordError(action: "stopLoading", error: error)
        }
    }

    /// Steps backward in history (`AppleWebViewHost.goBack`).
    public func goBack() {
        guard ensureActiveSession(for: "goBack") else { return }
        do {
            try host.goBack(surface: activeSurface, sessionId: sessionId)
            lastError = nil
            lastOperation = "Went back"
            appendLog(kind: .control, summary: "goBack", detail: "session #\(sessionId)")
            refreshNavigationState(recordLog: false)
        } catch {
            recordError(action: "goBack", error: error)
        }
    }

    /// Steps forward in history (`AppleWebViewHost.goForward`).
    public func goForward() {
        guard ensureActiveSession(for: "goForward") else { return }
        do {
            try host.goForward(surface: activeSurface, sessionId: sessionId)
            lastError = nil
            lastOperation = "Went forward"
            appendLog(kind: .control, summary: "goForward", detail: "session #\(sessionId)")
            refreshNavigationState(recordLog: false)
        } catch {
            recordError(action: "goForward", error: error)
        }
    }

    /// Enables or disables back/forward history navigation on the active session.
    public func setAllowsBackForward(_ enabled: Bool) {
        if sessionId == 0 {
            allowsBackForward = enabled
            lastError = nil
            lastOperation = "allowsBackForward = \(enabled)"
            return
        }
        do {
            try host.setAllowsBackForward(surface: activeSurface, sessionId: sessionId, enabled: enabled)
            allowsBackForward = enabled
            lastError = nil
            lastOperation = "allowsBackForward = \(enabled)"
            appendLog(kind: .control, summary: "setAllowsBackForward", detail: "enabled=\(enabled)")
            refreshNavigationState(recordLog: false)
        } catch {
            recordError(action: "setAllowsBackForward", error: error)
        }
    }

    /// Refreshes `navigationState` and `currentUrl` from the active session.
    public func refreshNavigationState(recordLog: Bool = true) {
        guard sessionId != 0 else {
            navigationState = nil
            currentUrl = ""
            return
        }
        do {
            let state = try host.navigationState(surface: activeSurface, sessionId: sessionId)
            let url = try host.currentUrl(surface: activeSurface, sessionId: sessionId)
            navigationState = state
            currentUrl = url
            if recordLog {
                lastError = nil
                lastOperation = "Refreshed state"
                appendLog(
                    kind: .control,
                    summary: "navigationState",
                    detail: "url=\(url) progress=\(state.progressBps)bps back=\(state.canGoBack) fwd=\(state.canGoForward) attached=\(state.attached)"
                )
            }
        } catch {
            recordError(action: "navigationState", error: error)
        }
    }

    /// Posts a UTF-8 message into the hosted document via `window` `MessageEvent`.
    public func postMessage(_ message: String? = nil) {
        guard ensureActiveSession(for: "postMessage") else { return }
        let body = message ?? messageInput
        do {
            try host.postMessage(surface: activeSurface, sessionId: sessionId, message: body)
            postedMessageCount += 1
            lastError = nil
            lastOperation = "Posted message"
            appendLog(kind: .control, summary: "postMessage", detail: body)
        } catch {
            recordError(action: "postMessage", error: error)
        }
    }

    /// Evaluates JavaScript asynchronously in the active session and records the stringified result.
    public func evaluateScript(_ script: String? = nil) {
        guard ensureActiveSession(for: "evaluateScript") else { return }
        let code = script ?? scriptInput
        let targetSession = sessionId
        if let prevReq = pendingEvalRequestId {
            host.cancel(surface: activeSurface, requestId: prevReq)
        }
        let reqId = nextEvalRequestId
        nextEvalRequestId += 1
        pendingEvalRequestId = reqId
        isEvaluating = true
        lastOperation = "Evaluating script..."

        host.evaluateScript(
            surface: activeSurface,
            requestId: reqId,
            sessionId: targetSession,
            script: code
        ) { [weak self] result in
            Task { @MainActor [weak self] in
                guard let self, self.sessionId == targetSession, self.pendingEvalRequestId == reqId else {
                    return
                }
                self.pendingEvalRequestId = nil
                self.isEvaluating = false
                switch result {
                case let .success(value):
                    self.lastEvalResult = value
                    self.lastError = nil
                    self.lastOperation = "Evaluated script"
                    self.appendLog(kind: .control, summary: "evaluateScript", detail: "\(code) => \(value)")
                case let .failure(error):
                    self.recordError(action: "evaluateScript", error: error)
                }
            }
        }
    }

    /// Closes the active session and detaches the embedded `WKWebView`.
    public func closeSession() {
        guard ensureActiveSession(for: "closeSession") else { return }
        let closingId = sessionId
        if let reqId = pendingEvalRequestId {
            host.cancel(surface: activeSurface, requestId: reqId)
            pendingEvalRequestId = nil
            isEvaluating = false
        }
        do {
            try host.closeSession(surface: activeSurface, sessionId: closingId)
            sessionId = 0
            navigationState = nil
            currentUrl = ""
            lastEvalResult = nil
            lastError = nil
            lastOperation = "Closed session #\(closingId)"
            appendLog(kind: .control, summary: "closeSession", detail: "session #\(closingId)")
        } catch {
            recordError(action: "closeSession", error: error)
        }
    }

    /// Runs a security/URL-policy rejection probe against `navigate` without disturbing the active page.
    public func runSecurityProbe(_ probe: SecurityProbe) {
        if sessionId == 0 {
            _ = createSession(initialUrl: probe.candidateUrl)
            return
        }
        do {
            try host.navigate(surface: activeSurface, sessionId: sessionId, url: probe.candidateUrl)
            lastError = "Unexpectedly allowed \(probe.label)"
        } catch {
            recordError(action: "probe(\(probe.label))", error: error)
        }
    }

    /// Clears the showcase event log.
    public func clearEvents() {
        events.removeAll()
        lastError = nil
        lastOperation = "Cleared event log"
    }

    private func ensureActiveSession(for action: String) -> Bool {
        guard sessionId != 0 else {
            recordError(action: action, error: DirectError.status(ModStatus.notFound.rawValue))
            return false
        }
        return true
    }

    private func handlePushEvent(_ event: DecodedWebViewPushEvent) {
        switch event {
        case let .loadStart(ev):
            appendLog(kind: .loadStart, summary: "loadStart #\(ev.sessionId)", detail: ev.url)
            if ev.sessionId == sessionId {
                currentUrl = ev.url
                refreshNavigationState(recordLog: false)
            }
        case let .loadEnd(ev):
            appendLog(
                kind: .loadEnd,
                summary: "loadEnd #\(ev.sessionId)",
                detail: "\(ev.url) (back=\(ev.canGoBack), fwd=\(ev.canGoForward))"
            )
            if ev.sessionId == sessionId {
                currentUrl = ev.url
                refreshNavigationState(recordLog: false)
            }
        case let .error(ev):
            appendLog(
                kind: .error,
                summary: "error #\(ev.sessionId) (\(ev.code))",
                detail: ev.message
            )
            if ev.sessionId == sessionId {
                lastError = "Navigation error \(ev.code): \(ev.message)"
                refreshNavigationState(recordLog: false)
            }
        case let .message(ev):
            receivedMessageCount += 1
            lastPageMessage = ev.body
            appendLog(kind: .message, summary: "message #\(ev.sessionId)", detail: ev.body)
        }
    }

    private func recordError(action: String, error: Error) {
        let formatted = formatWebViewError(error)
        lastError = "\(action): \(formatted)"
        lastOperation = "\(action) rejected"
        appendLog(kind: .rejected, summary: action, detail: formatted)
    }

    private func appendLog(kind: LogEventKind, summary: String, detail: String) {
        let entry = LogEventEntry(id: nextEventId, kind: kind, summary: summary, detail: detail)
        nextEventId += 1
        events.insert(entry, at: 0)
        if events.count > Self.maxEventLogEntries {
            events.removeLast(events.count - Self.maxEventLogEntries)
        }
    }
}
