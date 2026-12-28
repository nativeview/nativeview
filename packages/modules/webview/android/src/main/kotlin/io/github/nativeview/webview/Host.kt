package io.github.nativeview.webview

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.os.Handler
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.WebViewProvider
import io.github.nativeview.hybrid.WebViewCapabilities
import io.github.nativeview.hybrid.WebViewConfig
import io.github.nativeview.hybrid.WebViewNavigationState
import java.util.ArrayDeque
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicReference

/**
 * Real Android `android.webkit.WebView` host implementing generated [WebViewProvider].
 *
 * Enforces single-source [UrlPolicy] on all navigation entrypoints (`createSession`, `navigate`,
 * `loadHtml`, and `WebViewClient.shouldOverrideUrlLoading`), surface-scoped ownership and teardown,
 * race-free async `evaluateScript` cancellation, and bounded `window.nvWebView.postMessage` events.
 */
class AndroidWebViewHost(
    context: Context,
    @Volatile private var eventSink: WebViewEventSink? = null,
    private val profileBinder: WebViewProfileBinder = AndroidWebViewProfileBinder,
    private val webViewFactory: (Context) -> WebView = { WebView(it) }
) : WebViewProvider, AutoCloseable {
    private val appContext: Context = context.applicationContext ?: context
    private val mainHandler = Handler(Looper.getMainLooper())
    private val sessions = LinkedHashMap<Int, Session>()
    private var nextSessionId = 1

    private val evalLock = Any()
    private val pendingEvals = ConcurrentHashMap<Long, PendingEval>()
    private val cancelTombstones = ArrayDeque<Long>()

    init {
        if (isMainThread()) {
            WebViewProfileIsolation.sweepOrphanedEphemeralProfiles(profileBinder)
        } else {
            mainHandler.post { WebViewProfileIsolation.sweepOrphanedEphemeralProfiles(profileBinder) }
        }
    }

    private class PendingEval(
        val sessionId: Int,
        val onDone: (Int, String?) -> Unit
    )

    private class Session(
        val sessionId: Int,
        val ownerSurfaceToken: Long,
        var allowsBackForward: Boolean,
        val javascriptEnabled: Boolean,
        val webView: WebView,
        val proxy: ProxyLease,
        val dataPartition: String? = null,
        val ephemeral: Boolean = false,
        val ephemeralProfileName: String? = null,
        private val onProfileCleanup: ((String) -> Unit)? = null
    ) {
        @Volatile var lastRequestedUrl: String = ""
        @Volatile var isLoading: Boolean = false
        @Volatile var progressBps: Int = 0
        @Volatile var cleanedUp: Boolean = false
        var mountedContainer: FrameLayout? = null
        var scrollable: Boolean = true

        fun matchesSurface(surfaceToken: Long): Boolean =
            surfaceToken == 0L || ownerSurfaceToken == 0L || ownerSurfaceToken == surfaceToken

        @SuppressLint("ClickableViewAccessibility")
        fun applyScrollable(enabled: Boolean) {
            scrollable = enabled
            webView.isVerticalScrollBarEnabled = enabled
            webView.isHorizontalScrollBarEnabled = enabled
            webView.overScrollMode = if (enabled) View.OVER_SCROLL_IF_CONTENT_SCROLLS else View.OVER_SCROLL_NEVER
            webView.setOnTouchListener(
                if (enabled) null
                else View.OnTouchListener { _, ev -> ev.actionMasked == MotionEvent.ACTION_MOVE }
            )
        }

        fun teardown() {
            if (cleanedUp) return
            cleanedUp = true
            isLoading = false
            webView.setOnTouchListener(null)
            webView.removeJavascriptInterface(JS_BRIDGE_NAME)
            webView.webViewClient = WebViewClient()
            webView.webChromeClient = null
            webView.stopLoading()
            (webView.parent as? ViewGroup)?.removeView(webView)
            mountedContainer = null
            webView.destroy()
            proxy.release()
            if (ephemeralProfileName != null) {
                onProfileCleanup?.invoke(ephemeralProfileName)
            }
        }
    }

    private inner class JsBridge(private val session: Session) {
        @JavascriptInterface
        fun postMessage(body: String?) {
            if (session.cleanedUp || !session.javascriptEnabled) return
            val clamped = UrlPolicy.clampMessageBody(body ?: "")
            val deliver = Runnable {
                if (session.cleanedUp || !session.javascriptEnabled) return@Runnable
                if (sessions[session.sessionId] !== session) return@Runnable
                eventSink?.onMessage(session.ownerSurfaceToken, session.sessionId, clamped)
            }
            if (isMainThread()) {
                deliver.run()
            } else {
                mainHandler.post(deliver)
            }
        }
    }

    fun setEventSink(sink: WebViewEventSink?) {
        eventSink = sink
    }

    fun sessionCount(): Int = runOnMainSync { sessions.size }

    override fun capabilities(surfaceToken: Long): WebViewCapabilities = WebViewCapabilities(
        supported = true,
        supportsEvaluateScript = true,
        supportsPostMessage = true,
        supportsHistoryQuery = true,
        supportsLoadHtml = true
    )

    @SuppressLint("SetJavaScriptEnabled", "AddJavascriptInterface")
    override fun createSession(surfaceToken: Long, config: WebViewConfig): Int {
        val trimmedInitial = if (config.initialUrl.isEmpty()) {
            null
        } else {
            UrlPolicy.validateUrl(config.initialUrl)
                ?: throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "invalid initial URL")
        }
        val route = ProxyLease.parse(config.dataPartition, config.ephemeral)
        val validatedPartition = if (route != null) route.lastPathSegment else if (config.dataPartition == null) {
            null
        } else {
            UrlPolicy.validateDataPartition(config.dataPartition)
                ?: throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "invalid WebView data_partition")
        }
        return runOnMainSync {
            WebViewProfileIsolation.prepareIsolation(profileBinder, validatedPartition, config.ephemeral)
            var sid = nextSessionId
            while (sid <= 0 || sessions.containsKey(sid)) {
                sid = if (sid == Int.MAX_VALUE) 1 else sid + 1
            }
            nextSessionId = if (sid == Int.MAX_VALUE) 1 else sid + 1

            val wv = webViewFactory(appContext)
            val ephemeralProfileName = WebViewProfileIsolation.bindProfile(
                profileBinder, wv, validatedPartition, config.ephemeral
            )
            wv.settings.apply {
                javaScriptEnabled = config.javascriptEnabled
                domStorageEnabled = true
                allowFileAccess = false
                allowContentAccess = false
                if (config.userAgent != null) {
                    userAgentString = config.userAgent
                }
            }
            var sessionRef: Session? = null
            val teardownThis: () -> Unit = {
                val target = sessionRef
                if (target != null && !target.cleanedUp) {
                    sessions.remove(sid)
                    target.teardown()
                    cancelPendingForSession(sid)
                }
            }
            val proxy = try {
                ProxyLease.acquire(
                    view = wv,
                    route = route,
                    javascriptEnabled = config.javascriptEnabled,
                    onPreempt = if (route != null) teardownThis else null,
                    onDeferredFailure = { message ->
                        if (surfaceToken != 0L) {
                            eventSink?.onError(surfaceToken, sid, WireCodec.ModStatus.UNSUPPORTED.code, message)
                        }
                        teardownThis()
                    },
                )
            } catch (error: Throwable) {
                wv.destroy()
                ephemeralProfileName?.let { WebViewProfileIsolation.releaseEphemeralProfile(profileBinder, it) }
                throw error
            }
            val session = Session(
                sessionId = sid,
                ownerSurfaceToken = surfaceToken,
                allowsBackForward = config.allowsBackForward,
                javascriptEnabled = config.javascriptEnabled,
                webView = wv, proxy = proxy,
                dataPartition = validatedPartition,
                ephemeral = config.ephemeral,
                ephemeralProfileName = ephemeralProfileName,
                onProfileCleanup = ephemeralProfileName?.let {
                    { name -> WebViewProfileIsolation.releaseEphemeralProfile(profileBinder, name) }
                }
            )
            sessionRef = session
            wv.addJavascriptInterface(JsBridge(session), JS_BRIDGE_NAME)
            wv.webViewClient = createWebViewClient(session)
            wv.webChromeClient = createWebChromeClient(session)
            sessions[sid] = session

            if (trimmedInitial != null) {
                session.lastRequestedUrl = trimmedInitial
                proxy.whenReady { wv.loadUrl(trimmedInitial) }
            }
            sid
        }
    }

    override fun closeSession(surfaceToken: Long, sessionId: Int) {
        val removed = runOnMainSync {
            val s = sessions[sessionId]
            if (s == null || !s.matchesSurface(surfaceToken)) {
                null
            } else {
                sessions.remove(sessionId)
                s.teardown()
                s
            }
        }
        if (removed == null) {
            throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "unknown WebView session $sessionId")
        }
        cancelPendingForSession(sessionId)
    }

    override fun navigate(surfaceToken: Long, sessionId: Int, url: String) {
        val trimmed = UrlPolicy.validateUrl(url)
            ?: throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "blocked WebView URL")
        runOnMainSync {
            val s = requireSession(surfaceToken, sessionId)
            s.lastRequestedUrl = trimmed
            s.proxy.whenReady { s.webView.loadUrl(trimmed) }
        }
    }

    override fun loadHtml(surfaceToken: Long, sessionId: Int, html: String, baseUrl: String?) {
        val trimmedBase = if (baseUrl.isNullOrEmpty()) {
            null
        } else {
            UrlPolicy.validateUrl(baseUrl)
                ?: throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "blocked WebView baseUrl")
        }
        runOnMainSync {
            val s = requireSession(surfaceToken, sessionId)
            s.lastRequestedUrl = trimmedBase ?: "about:blank"
            s.proxy.whenReady { s.webView.loadDataWithBaseURL(trimmedBase, html, "text/html", "UTF-8", null) }
        }
    }

    override fun reload(surfaceToken: Long, sessionId: Int) {
        runOnMainSync {
            val s = requireSession(surfaceToken, sessionId)
            if (s.proxy.canNavigate()) s.webView.reload()
        }
    }

    override fun stopLoading(surfaceToken: Long, sessionId: Int) {
        runOnMainSync {
            val s = requireSession(surfaceToken, sessionId)
            s.isLoading = false
            s.webView.stopLoading()
        }
    }

    override fun goBack(surfaceToken: Long, sessionId: Int) {
        runOnMainSync {
            val s = requireSession(surfaceToken, sessionId)
            if (!s.allowsBackForward) {
                throw DirectException(WireCodec.ModStatus.PERMISSION_DENIED.code, "back/forward disabled")
            }
            if (s.proxy.canNavigate() && s.webView.canGoBack()) s.webView.goBack()
        }
    }

    override fun goForward(surfaceToken: Long, sessionId: Int) {
        runOnMainSync {
            val s = requireSession(surfaceToken, sessionId)
            if (!s.allowsBackForward) {
                throw DirectException(WireCodec.ModStatus.PERMISSION_DENIED.code, "back/forward disabled")
            }
            if (s.proxy.canNavigate() && s.webView.canGoForward()) s.webView.goForward()
        }
    }

    override fun setAllowsBackForward(surfaceToken: Long, sessionId: Int, enabled: Boolean) {
        runOnMainSync {
            requireSession(surfaceToken, sessionId).allowsBackForward = enabled
        }
    }

    override fun navigationState(surfaceToken: Long, sessionId: Int): WebViewNavigationState = runOnMainSync {
        val s = requireSession(surfaceToken, sessionId)
        WebViewNavigationState(
            progressBps = s.progressBps,
            canGoBack = s.allowsBackForward && s.webView.canGoBack(),
            canGoForward = s.allowsBackForward && s.webView.canGoForward(),
            isLoading = s.isLoading,
            attached = s.mountedContainer != null
        )
    }

    override fun currentUrl(surfaceToken: Long, sessionId: Int): String = runOnMainSync {
        val s = requireSession(surfaceToken, sessionId)
        val live = s.webView.url
        if (!live.isNullOrEmpty()) live else s.lastRequestedUrl
    }

    override fun postMessage(surfaceToken: Long, sessionId: Int, message: String) {
        UrlPolicy.validateMessageBody(message)
        val js = "window.dispatchEvent(new MessageEvent('message',{data:${UrlPolicy.jsonStringLiteral(message)}}));"
        runOnMainSync {
            val s = requireSession(surfaceToken, sessionId)
            if (!s.javascriptEnabled) {
                throw DirectException(WireCodec.ModStatus.PERMISSION_DENIED.code, "JavaScript disabled")
            }
            s.webView.evaluateJavascript(js, null)
        }
    }

    override fun evaluateScript(
        surfaceToken: Long,
        requestId: Long,
        sessionId: Int,
        script: String,
        onDone: (Int, String?) -> Unit
    ) {
        val entry = PendingEval(sessionId, onDone)
        var preCancelled = false
        var superseded: PendingEval? = null
        synchronized(evalLock) {
            if (cancelTombstones.remove(requestId)) {
                preCancelled = true
            } else {
                superseded = pendingEvals.put(requestId, entry)
            }
        }
        if (preCancelled) {
            onDone(WireCodec.ModStatus.CANCELLED.code, null)
            return
        }
        superseded?.onDone?.invoke(WireCodec.ModStatus.CANCELLED.code, null)

        val dispatch = Runnable {
            if (pendingEvals[requestId] !== entry) return@Runnable
            val s = sessions[sessionId]
            val errCode = when {
                s == null || s.cleanedUp || !s.matchesSurface(surfaceToken) -> WireCodec.ModStatus.NOT_FOUND.code
                !s.javascriptEnabled -> WireCodec.ModStatus.PERMISSION_DENIED.code
                else -> WireCodec.ModStatus.OK.code
            }
            if (errCode != WireCodec.ModStatus.OK.code) {
                if (pendingEvals.remove(requestId, entry)) {
                    onDone(errCode, null)
                }
                return@Runnable
            }
            s!!.webView.evaluateJavascript(script) { raw ->
                if (pendingEvals.remove(requestId, entry)) {
                    onDone(WireCodec.ModStatus.OK.code, UrlPolicy.decodeJsEvalResult(raw))
                }
            }
        }
        if (isMainThread()) dispatch.run() else mainHandler.post(dispatch)
    }

    override fun cancel(surfaceToken: Long, requestId: Long) {
        val removed: PendingEval?
        synchronized(evalLock) {
            removed = pendingEvals.remove(requestId)
            if (removed == null) {
                cancelTombstones.addLast(requestId)
                while (cancelTombstones.size > MAX_CANCEL_TOMBSTONES) {
                    cancelTombstones.removeFirst()
                }
            }
        }
        removed?.onDone?.invoke(WireCodec.ModStatus.CANCELLED.code, null)
    }

    override fun onSurfaceTeardown(surfaceToken: Long) {
        if (surfaceToken == 0L) return
        val closedIds = runOnMainSync {
            val ids = ArrayList<Int>()
            val it = sessions.entries.iterator()
            while (it.hasNext()) {
                val (sid, s) = it.next()
                if (s.ownerSurfaceToken == surfaceToken) {
                    ids.add(sid)
                    it.remove()
                    s.teardown()
                }
            }
            ids
        }
        for (sid in closedIds) cancelPendingForSession(sid)
    }

    /** Attaches [sessionId]'s live [WebView] into [container], applying [scrollable]. */
    fun attachSessionView(sessionId: Int, container: FrameLayout, scrollable: Boolean): Boolean {
        if (sessionId <= 0) return false
        return runOnMainSync {
            val s = sessions[sessionId]
            if (s == null || s.cleanedUp) return@runOnMainSync false
            val prev = s.mountedContainer
            if (prev != null && prev !== container) {
                if (prev.isAttachedToWindow) return@runOnMainSync false
                (s.webView.parent as? ViewGroup)?.removeView(s.webView)
                s.mountedContainer = null
            }
            s.mountedContainer = container
            s.applyScrollable(scrollable)
            if (s.webView.parent !== container) {
                (s.webView.parent as? ViewGroup)?.removeView(s.webView)
                container.addView(
                    s.webView,
                    FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT
                    )
                )
            }
            true
        }
    }

    /** Updates scrollability for [sessionId] when attached to [container]. */
    fun setSessionScrollable(sessionId: Int, container: FrameLayout, scrollable: Boolean) {
        if (sessionId <= 0) return
        runOnMainSync {
            val s = sessions[sessionId]
            if (s != null && !s.cleanedUp && s.mountedContainer === container) {
                s.applyScrollable(scrollable)
            }
        }
    }

    /** Detaches [sessionId]'s [WebView] from [container] without destroying the session. */
    fun detachSessionView(sessionId: Int, container: FrameLayout) {
        if (sessionId <= 0) return
        runOnMainSync {
            val s = sessions[sessionId]
            if (s == null || s.mountedContainer !== container) return@runOnMainSync
            (s.webView.parent as? ViewGroup)?.removeView(s.webView)
            s.mountedContainer = null
        }
    }

    /** Returns the attached [WebView] for [sessionId], if live (tests, focus delegation). */
    fun sessionWebView(sessionId: Int): WebView? = runOnMainSync {
        sessions[sessionId]?.takeIf { !it.cleanedUp }?.webView
    }

    /** Simulates an inbound page script message through the same bridge path (unit tests). */
    internal fun dispatchScriptMessageForTest(sessionId: Int, body: String?) {
        val s = runOnMainSync { sessions[sessionId] } ?: return
        JsBridge(s).postMessage(body)
    }

    /** Captures a [JsBridge] invoker on the main thread so tests can invoke it from a worker thread. */
    internal fun captureJsBridgeForTest(sessionId: Int): ((String?) -> Unit)? {
        val s = runOnMainSync { sessions[sessionId] } ?: return null
        val bridge = JsBridge(s)
        return { body -> bridge.postMessage(body) }
    }

    override fun close() {
        cancelAllPending()
        runOnMainSync {
            for (s in ArrayList(sessions.values)) s.teardown()
            sessions.clear()
        }
        eventSink = null
    }

    private fun requireSession(surfaceToken: Long, sessionId: Int): Session {
        val s = sessions[sessionId]
        if (s == null || s.cleanedUp || !s.matchesSurface(surfaceToken)) {
            throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "unknown WebView session $sessionId")
        }
        return s
    }

    private fun createWebViewClient(session: Session): WebViewClient = object : WebViewClient() {
        override fun onReceivedHttpAuthRequest(view: WebView, handler: android.webkit.HttpAuthHandler, host: String?, realm: String?) =
            session.proxy.authenticate(handler, host, realm)

        override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean {
            if (!session.proxy.canNavigate()) return true
            val url = request?.url?.toString() ?: return true
            return !UrlPolicy.isSafeUrl(url)
        }

        override fun onPageStarted(view: WebView?, url: String?, favicon: Bitmap?) {
            if (session.cleanedUp) return
            session.proxy.resetAuthAttempts()
            session.isLoading = true
            session.progressBps = 0
            val effective = url?.takeIf { it.isNotEmpty() } ?: session.lastRequestedUrl
            if (effective.isNotEmpty()) session.lastRequestedUrl = effective
            eventSink?.onLoadStart(session.ownerSurfaceToken, session.sessionId, effective)
        }

        override fun onPageFinished(view: WebView?, url: String?) {
            if (session.cleanedUp) return
            session.proxy.resetAuthAttempts()
            session.isLoading = false
            session.progressBps = 10_000
            val effective = url?.takeIf { it.isNotEmpty() } ?: session.lastRequestedUrl
            if (effective.isNotEmpty()) session.lastRequestedUrl = effective
            val canBack = session.allowsBackForward && (view?.canGoBack() == true)
            val canFwd = session.allowsBackForward && (view?.canGoForward() == true)
            eventSink?.onLoadEnd(session.ownerSurfaceToken, session.sessionId, effective, canBack, canFwd)
        }

        override fun onReceivedError(view: WebView?, request: WebResourceRequest?, error: WebResourceError?) {
            if (session.cleanedUp) return
            if (request != null && !request.isForMainFrame) return
            session.isLoading = false
            val code = error?.errorCode ?: WireCodec.ModStatus.INTERNAL_ERROR.code
            val msg = error?.description?.toString()?.takeIf { it.isNotEmpty() } ?: "WebView navigation failed"
            eventSink?.onError(session.ownerSurfaceToken, session.sessionId, code, msg)
        }

        override fun onReceivedHttpError(
            view: WebView?,
            request: WebResourceRequest?,
            errorResponse: WebResourceResponse?
        ) {
            if (session.cleanedUp) return
            if (request != null && !request.isForMainFrame) return
            val status = errorResponse?.statusCode ?: return
            if (status < 400) return
            val reason = errorResponse.reasonPhrase?.takeIf { it.isNotEmpty() } ?: "HTTP $status"
            eventSink?.onError(session.ownerSurfaceToken, session.sessionId, status, reason)
        }
    }
    private fun createWebChromeClient(session: Session): WebChromeClient = object : WebChromeClient() {
        override fun onPermissionRequest(request: android.webkit.PermissionRequest) = request.deny()
        override fun onProgressChanged(view: WebView?, newProgress: Int) {
            if (session.cleanedUp) return
            session.progressBps = newProgress.coerceIn(0, 100) * 100
        }
    }

    private fun cancelPendingForSession(sessionId: Int) {
        val toCancel = ArrayList<PendingEval>()
        synchronized(evalLock) {
            val it = pendingEvals.entries.iterator()
            while (it.hasNext()) {
                val entry = it.next().value
                if (entry.sessionId == sessionId) {
                    toCancel.add(entry)
                    it.remove()
                }
            }
        }
        for (entry in toCancel) entry.onDone(WireCodec.ModStatus.CANCELLED.code, null)
    }

    private fun cancelAllPending() {
        val toCancel: List<PendingEval>
        synchronized(evalLock) {
            toCancel = ArrayList(pendingEvals.values)
            pendingEvals.clear()
            cancelTombstones.clear()
        }
        for (entry in toCancel) entry.onDone(WireCodec.ModStatus.CANCELLED.code, null)
    }

    private fun isMainThread(): Boolean = Looper.myLooper() === Looper.getMainLooper()

    private fun <T> runOnMainSync(block: () -> T): T {
        if (isMainThread()) return block()
        val result = AtomicReference<T>()
        val error = AtomicReference<Throwable>()
        val latch = CountDownLatch(1)
        mainHandler.post {
            try {
                result.set(block())
            } catch (t: Throwable) {
                error.set(t)
            } finally {
                latch.countDown()
            }
        }
        try {
            latch.await()
        } catch (ie: InterruptedException) {
            Thread.currentThread().interrupt()
            throw DirectException(WireCodec.ModStatus.CANCELLED.code, "interrupted waiting for UI thread")
        }
        error.get()?.let { throw it }
        return result.get()
    }

    companion object {
        const val JS_BRIDGE_NAME: String = "nvWebView"
        private const val MAX_CANCEL_TOMBSTONES: Int = 256
    }
}
