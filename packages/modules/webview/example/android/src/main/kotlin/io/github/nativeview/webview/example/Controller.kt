package io.github.nativeview.webview.example

import android.os.Handler
import android.os.Looper
import android.webkit.WebView
import android.widget.FrameLayout
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.WebViewCapabilities
import io.github.nativeview.hybrid.WebViewConfig
import io.github.nativeview.hybrid.WebViewNavigationState
import io.github.nativeview.showcase.formatDirectError
import io.github.nativeview.showcase.statusName
import io.github.nativeview.webview.AndroidWebViewHost
import io.github.nativeview.webview.UrlPolicy
import io.github.nativeview.webview.WebViewEventSink

class ShowcaseController(
    private val host: AndroidWebViewHost,
    private val surfaceToken: Long = DEFAULT_SURFACE_TOKEN,
) : WebViewEventSink {
    var capabilities: WebViewCapabilities? = null
        private set

    var activeSessionId: Int = 0
        private set

    var javascriptEnabled: Boolean = true
        private set

    var domStorageEnabled: Boolean = true
        private set

    var customUserAgentEnabled: Boolean = false
        private set

    var customUserAgent: String = Presets.CUSTOM_USER_AGENT
        private set

    var allowsBackForward: Boolean = true
        private set

    var scrollable: Boolean = true
        private set

    var currentUrl: String = ""
        private set

    var pageTitle: String = ""
        private set

    var navState: WebViewNavigationState = WebViewNavigationState()
        private set

    var lastEvalRequestId: Long = 0L
        private set

    var pendingEvalRequestId: Long = 0L
        private set

    var lastEvalStatusCode: Int? = null
        private set

    var lastEvalResult: String? = null
        private set

    var lastInboundMessage: String? = null
        private set

    var lastOperation: String = "Ready"
        private set

    var lastError: String? = null
        private set

    var lastErrorStatusCode: Int? = null
        private set

    val lastErrorStatus: Int?
        get() = lastErrorStatusCode

    var operationCount: Int = 0
        private set

    @Volatile
    var isShutdown: Boolean = false
        private set

    private val mainHandler = Handler(Looper.getMainLooper())
    private var stageContainer: FrameLayout? = null
    private var nextEvalRequestId: Long = 1L
    private var nextLogId: Int = 1
    private val history = ArrayDeque<String>(MAX_HISTORY)

    val logEntries: List<String>
        get() = history.toList()

    var onChanged: (() -> Unit)? = null

    init {
        host.setEventSink(this)
    }

    fun attachStage(container: FrameLayout) {
        stageContainer = container
        val sid = activeSessionId
        if (sid > 0) {
            host.attachSessionView(sid, container, scrollable)
            refreshSnapshotInternal()
            notifyChanged()
        }
    }

    fun queryCapabilities() {
        try {
            val caps = host.capabilities(surfaceToken)
            capabilities = caps
            clearError()
            operationCount += 1
            record(
                "Capabilities: supported=${caps.supported} eval=${caps.supportsEvaluateScript} " +
                    "msg=${caps.supportsPostMessage} history=${caps.supportsHistoryQuery} html=${caps.supportsLoadHtml}"
            )
        } catch (e: WireCodec.DirectException) {
            recordFailure("Capabilities Failed", e)
        } catch (e: Exception) {
            recordFailure("Capabilities Failed", e)
        }
        notifyChanged()
    }

    fun createSession(initialUrl: String = "", loadDefaultHtml: Boolean = false) {
        if (isShutdown) return
        try {
            if (initialUrl.isNotEmpty() && UrlPolicy.validateUrl(initialUrl) == null) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "invalid initial URL",
                )
            }
            val existing = activeSessionId
            if (existing > 0) {
                activeSessionId = 0
                pendingEvalRequestId = 0L
                currentUrl = ""
                pageTitle = ""
                navState = WebViewNavigationState()
                stageContainer?.let { host.detachSessionView(existing, it) }
                host.closeSession(surfaceToken, existing)
            }

            val ua = if (customUserAgentEnabled) customUserAgent.trim().ifEmpty { null } else null
            val sid = host.createSession(
                surfaceToken,
                WebViewConfig(
                    initialUrl = initialUrl,
                    allowsBackForward = allowsBackForward,
                    javascriptEnabled = javascriptEnabled,
                    userAgent = ua,
                ),
            )
            activeSessionId = sid
            applyDomStorageSetting(sid)
            stageContainer?.let { host.attachSessionView(sid, it, scrollable) }
            if (loadDefaultHtml) {
                host.loadHtml(surfaceToken, sid, Presets.interactiveHtml, Presets.DEFAULT_BASE_URL)
            }
            clearError()
            operationCount += 1
            record("Created session #$sid (js=$javascriptEnabled, dom=$domStorageEnabled, ua=${ua ?: "default"})")
            refreshSnapshotInternal()
        } catch (e: WireCodec.DirectException) {
            if (activeSessionId <= 0) {
                currentUrl = ""
                pageTitle = ""
                navState = WebViewNavigationState()
            }
            recordFailure("Create Session Failed", e)
        } catch (e: Exception) {
            if (activeSessionId <= 0) {
                currentUrl = ""
                pageTitle = ""
                navState = WebViewNavigationState()
            }
            recordFailure("Create Session Failed", e)
        }
        notifyChanged()
    }

    fun closeSession() {
        val sid = activeSessionId
        if (sid <= 0) {
            record("Close Session skipped (no active session)")
            notifyChanged()
            return
        }
        activeSessionId = 0
        pendingEvalRequestId = 0L
        currentUrl = ""
        pageTitle = ""
        navState = WebViewNavigationState()
        try {
            stageContainer?.let { host.detachSessionView(sid, it) }
            host.closeSession(surfaceToken, sid)
            clearError()
            operationCount += 1
            record("Closed session #$sid")
        } catch (e: WireCodec.DirectException) {
            recordFailure("Close Session Failed", e)
        } catch (e: Exception) {
            recordFailure("Close Session Failed", e)
        }
        notifyChanged()
    }

    fun setJavascriptEnabled(enabled: Boolean) {
        javascriptEnabled = enabled
        record("Config: javascriptEnabled=$enabled (recreate session to apply)")
        notifyChanged()
    }

    fun setDomStorageEnabled(enabled: Boolean) {
        domStorageEnabled = enabled
        val sid = activeSessionId
        if (sid > 0) {
            applyDomStorageSetting(sid)
        }
        record("Config: domStorageEnabled=$enabled")
        notifyChanged()
    }

    fun setCustomUserAgent(enabled: Boolean, userAgent: String = customUserAgent) {
        customUserAgentEnabled = enabled
        customUserAgent = userAgent
        record("Config: customUA=${if (enabled) userAgent else "default"} (recreate session to apply)")
        notifyChanged()
    }

    fun setAllowsBackForward(enabled: Boolean) {
        allowsBackForward = enabled
        val sid = activeSessionId
        if (sid <= 0) {
            record("Config: allowsBackForward=$enabled")
            notifyChanged()
            return
        }
        try {
            host.setAllowsBackForward(surfaceToken, sid, enabled)
            clearError()
            operationCount += 1
            record("Set allowsBackForward=$enabled on session #$sid")
            refreshSnapshotInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Set allowsBackForward Failed", e)
        } catch (e: Exception) {
            recordFailure("Set allowsBackForward Failed", e)
        }
        notifyChanged()
    }

    fun setScrollable(enabled: Boolean) {
        scrollable = enabled
        val sid = activeSessionId
        val stage = stageContainer
        if (sid > 0 && stage != null) {
            host.setSessionScrollable(sid, stage, enabled)
        }
        record("Set scrollable=$enabled")
        notifyChanged()
    }

    fun navigate(url: String) {
        val sid = requireActiveSession("Navigate") ?: return
        try {
            host.navigate(surfaceToken, sid, url)
            clearError()
            operationCount += 1
            record("Navigated #$sid -> $url")
            refreshSnapshotInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Navigate Rejected", e)
        } catch (e: Exception) {
            recordFailure("Navigate Rejected", e)
        }
        notifyChanged()
    }

    fun loadHtml(html: String, baseUrl: String? = Presets.DEFAULT_BASE_URL, label: String = "Inline HTML") {
        val sid = requireActiveSession("Load HTML") ?: return
        try {
            host.loadHtml(surfaceToken, sid, html, baseUrl)
            clearError()
            operationCount += 1
            record("Loaded $label into #$sid (base=${baseUrl ?: "about:blank"})")
            refreshSnapshotInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Load HTML Rejected", e)
        } catch (e: Exception) {
            recordFailure("Load HTML Rejected", e)
        }
        notifyChanged()
    }

    fun goBack() {
        val sid = requireActiveSession("Go Back") ?: return
        try {
            host.goBack(surfaceToken, sid)
            clearError()
            operationCount += 1
            record("Go Back on #$sid")
            refreshSnapshotInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Go Back Rejected", e)
        } catch (e: Exception) {
            recordFailure("Go Back Rejected", e)
        }
        notifyChanged()
    }

    fun goForward() {
        val sid = requireActiveSession("Go Forward") ?: return
        try {
            host.goForward(surfaceToken, sid)
            clearError()
            operationCount += 1
            record("Go Forward on #$sid")
            refreshSnapshotInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Go Forward Rejected", e)
        } catch (e: Exception) {
            recordFailure("Go Forward Rejected", e)
        }
        notifyChanged()
    }

    fun reload() {
        val sid = requireActiveSession("Reload") ?: return
        try {
            host.reload(surfaceToken, sid)
            clearError()
            operationCount += 1
            record("Reloaded #$sid")
            refreshSnapshotInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Reload Failed", e)
        } catch (e: Exception) {
            recordFailure("Reload Failed", e)
        }
        notifyChanged()
    }

    fun stopLoading() {
        val sid = requireActiveSession("Stop Loading") ?: return
        try {
            host.stopLoading(surfaceToken, sid)
            clearError()
            operationCount += 1
            record("Stopped loading #$sid")
            refreshSnapshotInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Stop Loading Failed", e)
        } catch (e: Exception) {
            recordFailure("Stop Loading Failed", e)
        }
        notifyChanged()
    }

    fun postMessage(message: String) {
        val sid = requireActiveSession("Post Message") ?: return
        try {
            host.postMessage(surfaceToken, sid, message)
            clearError()
            operationCount += 1
            record("Posted message to #$sid (${message.toByteArray(Charsets.UTF_8).size} B)")
        } catch (e: WireCodec.DirectException) {
            recordFailure("Post Message Rejected", e)
        } catch (e: Exception) {
            recordFailure("Post Message Rejected", e)
        }
        notifyChanged()
    }

    fun evaluateScript(script: String): Long {
        val sid = requireActiveSession("Evaluate Script") ?: return 0L
        val reqId = nextEvalRequestId++
        lastEvalRequestId = reqId
        pendingEvalRequestId = reqId
        clearError()
        operationCount += 1
        record("Eval #$reqId dispatched on session #$sid")
        host.evaluateScript(surfaceToken, reqId, sid, script) { statusCode, result ->
            if (pendingEvalRequestId == reqId) {
                pendingEvalRequestId = 0L
            }
            lastEvalStatusCode = statusCode
            lastEvalResult = result
            val status = statusName(statusCode)
            if (statusCode == WireCodec.ModStatus.OK.code) {
                lastOperation = "Eval #$reqId -> $result"
                appendLog("#${nextLogId++} OK: Eval #$reqId ($status) => ${result ?: "<null>"}")
            } else {
                lastErrorStatusCode = statusCode
                lastError = "$status (eval #$reqId)"
                lastOperation = "Eval #$reqId -> $status"
                appendLog("#${nextLogId++} ERR: Eval #$reqId -> $status")
            }
            notifyChanged()
        }
        notifyChanged()
        return reqId
    }

    fun cancelPendingEval(): Boolean {
        val reqId = pendingEvalRequestId
        if (reqId <= 0L) {
            val preCancelId = nextEvalRequestId++
            host.cancel(surfaceToken, preCancelId)
            val sid = activeSessionId
            if (sid > 0) {
                lastEvalRequestId = preCancelId
                host.evaluateScript(surfaceToken, preCancelId, sid, "1 + 1") { statusCode, result ->
                    lastEvalStatusCode = statusCode
                    lastEvalResult = result
                    lastErrorStatusCode = statusCode
                    lastError = "${statusName(statusCode)} (pre-cancelled eval #$preCancelId)"
                    lastOperation = "Pre-cancelled eval #$preCancelId"
                    appendLog("#${nextLogId++} ERR: Pre-cancelled eval #$preCancelId -> ${statusName(statusCode)}")
                    notifyChanged()
                }
            } else {
                record("Pre-cancelled request #$preCancelId (no active session)")
                notifyChanged()
            }
            return false
        }
        host.cancel(surfaceToken, reqId)
        return true
    }

    fun cancelEval(requestId: Long) {
        host.cancel(surfaceToken, requestId)
    }

    fun runPolicyProbe(probe: PolicyProbe) {
        when (probe) {
            PolicyProbe.JavascriptScheme -> navigate("javascript:alert(1)")
            PolicyProbe.FileScheme -> navigate("file:///etc/passwd")
            PolicyProbe.DataScheme -> navigate("data:text/html,<script>alert(1)</script>")
            PolicyProbe.EmbeddedNulUrl -> navigate("https://example.com/\u0000bad")
            PolicyProbe.ControlCharsUrl -> navigate("https://example.com/\r\nX-Injected: 1")
            PolicyProbe.MissingAuthorityUrl -> navigate("https:///missing-host")
            PolicyProbe.OversizedUrl -> navigate(Presets.oversizedUrl('u'))
            PolicyProbe.UnsafeHtmlBaseUrl -> loadHtml("<p>Unsafe base</p>", "file:///etc/passwd", "Unsafe HTML Base")
            PolicyProbe.OversizedHtmlBaseUrl -> loadHtml("<p>Oversized base</p>", Presets.oversizedUrl('h'), "Oversized HTML Base")
            PolicyProbe.OversizedMessage -> postMessage(Presets.oversizedMessage('m'))
            PolicyProbe.UnsafeInitialUrl -> probeUnsafeInitialUrl()
        }
    }

    fun refreshSnapshot() {
        refreshSnapshotInternal()
        notifyChanged()
    }

    fun clearLog() {
        history.clear()
        clearError()
        notifyChanged()
    }

    fun activeWebView(): WebView? =
        activeSessionId.takeIf { it > 0 }?.let { host.sessionWebView(it) }

    fun shutdown() {
        if (isShutdown) return
        isShutdown = true
        val sid = activeSessionId
        if (sid > 0) {
            stageContainer?.let { host.detachSessionView(sid, it) }
        }
        activeSessionId = 0
        pendingEvalRequestId = 0L
        stageContainer?.removeAllViews()
        stageContainer = null
        onChanged = null
        host.close()
    }

    override fun onLoadStart(surfaceToken: Long, sessionId: Int, url: String) {
        if (isShutdown) return
        if (sessionId == activeSessionId) {
            currentUrl = url
            refreshSnapshotInternal()
        }
        appendLog("#${nextLogId++} EVT: loadStart #$sessionId $url")
        notifyChanged()
    }

    override fun onLoadEnd(
        surfaceToken: Long,
        sessionId: Int,
        url: String,
        canGoBack: Boolean,
        canGoForward: Boolean,
    ) {
        if (isShutdown) return
        if (sessionId == activeSessionId) {
            currentUrl = url
            refreshSnapshotInternal()
        }
        appendLog("#${nextLogId++} EVT: loadEnd #$sessionId $url (back=$canGoBack, fwd=$canGoForward)")
        notifyChanged()
    }

    override fun onError(surfaceToken: Long, sessionId: Int, code: Int, message: String) {
        if (isShutdown) return
        lastErrorStatusCode = code
        lastError = "EVENT($code): $message"
        if (sessionId == activeSessionId) {
            refreshSnapshotInternal()
        }
        appendLog("#${nextLogId++} EVT: error #$sessionId code=$code $message")
        notifyChanged()
    }

    override fun onMessage(surfaceToken: Long, sessionId: Int, body: String) {
        if (isShutdown) return
        val deliver = Runnable {
            if (isShutdown || sessionId != activeSessionId) return@Runnable
            lastInboundMessage = body
            appendLog("#${nextLogId++} EVT: message #$sessionId $body")
            notifyChanged()
        }
        if (Looper.myLooper() === Looper.getMainLooper()) {
            deliver.run()
        } else {
            mainHandler.post(deliver)
        }
    }

    private fun probeUnsafeInitialUrl() {
        try {
            val leaked = host.createSession(
                surfaceToken,
                WebViewConfig(initialUrl = "javascript:alert(1)"),
            )
            host.closeSession(surfaceToken, leaked)
            record("Unexpectedly accepted unsafe initial URL")
        } catch (e: WireCodec.DirectException) {
            recordFailure("Unsafe Initial URL Rejected", e)
        } catch (e: Exception) {
            recordFailure("Unsafe Initial URL Rejected", e)
        }
        notifyChanged()
    }

    private fun applyDomStorageSetting(sessionId: Int) {
        host.sessionWebView(sessionId)?.settings?.domStorageEnabled = domStorageEnabled
    }

    private fun requireActiveSession(action: String): Int? {
        val sid = activeSessionId
        if (sid <= 0) {
            lastErrorStatusCode = WireCodec.ModStatus.NOT_FOUND.code
            lastError = "NOT_FOUND: no active session for $action"
            lastOperation = "$action Failed"
            appendLog("#${nextLogId++} ERR: $action -> no active session")
            notifyChanged()
            return null
        }
        return sid
    }

    private fun refreshSnapshotInternal() {
        val sid = activeSessionId
        if (sid <= 0) {
            currentUrl = ""
            pageTitle = ""
            navState = WebViewNavigationState()
            return
        }
        try {
            currentUrl = host.currentUrl(surfaceToken, sid)
            navState = host.navigationState(surfaceToken, sid)
            pageTitle = host.sessionWebView(sid)?.title?.takeIf { it.isNotBlank() } ?: "<untitled>"
        } catch (_: WireCodec.DirectException) {
            // Session was torn down concurrently.
        } catch (_: Exception) {
            // Session was torn down concurrently.
        }
    }

    private fun clearError() {
        lastError = null
        lastErrorStatusCode = null
    }

    private fun record(message: String) {
        lastOperation = message
        appendLog("#${nextLogId++} OK: $message")
    }

    private fun recordFailure(operation: String, error: Exception) {
        val formatted = formatDirectError(error)
        lastOperation = operation
        lastError = formatted
        lastErrorStatusCode = (error as? WireCodec.DirectException)?.statusCode()
        appendLog("#${nextLogId++} ERR: $operation -> $formatted")
    }

    private fun appendLog(line: String) {
        history.addFirst(line)
        while (history.size > MAX_HISTORY) {
            history.removeLast()
        }
    }

    private fun notifyChanged() {
        if (!isShutdown) {
            onChanged?.invoke()
        }
    }

    companion object {
        const val DEFAULT_SURFACE_TOKEN: Long = 1L
        const val MAX_HISTORY: Int = 60
    }
}
