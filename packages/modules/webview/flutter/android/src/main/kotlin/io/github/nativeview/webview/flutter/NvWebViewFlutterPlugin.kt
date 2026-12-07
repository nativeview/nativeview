package io.github.nativeview.webview.flutter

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
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.github.nativeview.host.WireCodec
import io.github.nativeview.webview.AndroidWebViewHost
import io.github.nativeview.webview.UrlPolicy
import java.util.LinkedHashSet

/**
 * Android Flutter plugin implementing `io.github.nativeview.webview/flutter` [MethodChannel] and
 * `io.github.nativeview.webview/platform_view` [io.flutter.plugin.platform.PlatformViewFactory]
 * over real `android.webkit.WebView` instances while delegating URL, message-size, and JS codecs
 * to single-source [UrlPolicy].
 */
class NvWebViewFlutterPlugin @JvmOverloads constructor(
    private val webViewFactory: (Context) -> WebView = { WebView(it) },
    private val mainHandler: Handler = Handler(Looper.getMainLooper()),
) : FlutterPlugin, MethodChannel.MethodCallHandler {

    private class PendingEval(
        val sessionId: Int,
        val result: MethodChannel.Result,
    )

    private class ManagedWebViewSession(
        val sessionId: Int,
        val webView: WebView,
        var allowsBackForward: Boolean,
        val javascriptEnabled: Boolean,
    ) {
        var lastRequestedUrl: String = ""
        var scrollable: Boolean = true
        var destroyed: Boolean = false
        var mountedView: WebViewPlatformView? = null

        @SuppressLint("ClickableViewAccessibility")
        fun configureScroll(enabled: Boolean) {
            scrollable = enabled
            webView.isVerticalScrollBarEnabled = enabled
            webView.isHorizontalScrollBarEnabled = enabled
            webView.overScrollMode = if (enabled) View.OVER_SCROLL_IF_CONTENT_SCROLLS else View.OVER_SCROLL_NEVER
            webView.setOnTouchListener(
                if (enabled) null
                else View.OnTouchListener { _, event -> event.actionMasked == MotionEvent.ACTION_MOVE },
            )
        }

        fun disposeWebView() {
            if (destroyed) return
            destroyed = true
            mountedView?.detachWebView()
            mountedView = null
            webView.setOnTouchListener(null)
            webView.removeJavascriptInterface(AndroidWebViewHost.JS_BRIDGE_NAME)
            webView.webViewClient = WebViewClient()
            webView.webChromeClient = null
            webView.stopLoading()
            (webView.parent as? ViewGroup)?.removeView(webView)
            webView.destroy()
        }
    }

    private inner class BridgeReceiver(private val session: ManagedWebViewSession) {
        @JavascriptInterface
        fun postMessage(body: String?) {
            if (session.destroyed || !session.javascriptEnabled) return
            val clamped = UrlPolicy.clampMessageBody(body ?: "")
            emitCallback("onScriptMessage", mapOf("sessionId" to session.sessionId, "body" to clamped))
        }
    }

    private var appContext: Context? = null
    private var channel: MethodChannel? = null
    private var detached: Boolean = false
    private val sessions = LinkedHashMap<Int, ManagedWebViewSession>()
    private val platformViews = LinkedHashMap<Int, WebViewPlatformView>()
    private val pendingEvals = LinkedHashMap<Long, PendingEval>()
    private val cancelTombstones = LinkedHashSet<Long>()

    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        detached = false
        appContext = binding.applicationContext
        val methodChannel = MethodChannel(binding.binaryMessenger, CHANNEL_NAME)
        methodChannel.setMethodCallHandler(this)
        channel = methodChannel
        binding.platformViewRegistry.registerViewFactory(
            PLATFORM_VIEW_TYPE,
            WebViewPlatformViewFactory(this),
        )
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        postOnMain {
            detached = true
            channel?.setMethodCallHandler(null)
            channel = null
            val pending = ArrayList(pendingEvals.values)
            pendingEvals.clear()
            cancelTombstones.clear()
            for (entry in pending) {
                entry.result.error("NV_${WireCodec.ModStatus.CANCELLED.code}", "WebView plugin detached", null)
            }
            for (session in ArrayList(sessions.values)) {
                session.disposeWebView()
            }
            sessions.clear()
            platformViews.clear()
            appContext = null
        }
    }

    internal fun registerPlatformView(sessionId: Int, view: WebViewPlatformView) {
        postOnMain {
            if (detached || sessionId <= 0) return@postOnMain
            platformViews[sessionId] = view
            val session = sessions[sessionId]
            if (session != null && !session.destroyed) {
                session.mountedView = view
                session.configureScroll(view.scrollable)
                view.attachWebView(session.webView, view.scrollable)
            }
        }
    }

    internal fun unregisterPlatformView(sessionId: Int, view: WebViewPlatformView) {
        postOnMain {
            if (platformViews[sessionId] === view) {
                platformViews.remove(sessionId)
            }
            val session = sessions[sessionId]
            if (session != null && session.mountedView === view) {
                session.mountedView = null
            }
        }
    }

    internal fun activeSessionCount(): Int = sessions.size

    internal fun webViewForSession(sessionId: Int): WebView? = sessions[sessionId]?.takeIf { !it.destroyed }?.webView

    internal fun dispatchScriptMessageForTest(sessionId: Int, body: String?) {
        val session = sessions[sessionId] ?: return
        BridgeReceiver(session).postMessage(body)
    }

    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        postOnMain {
            if (detached || appContext == null) {
                fail(result, WireCodec.ModStatus.NULL_HANDLE.code, "WebView plugin not attached")
                return@postOnMain
            }
            try {
                dispatchMethod(call, result)
            } catch (e: WireCodec.DirectException) {
                fail(result, e.statusCode(), e.message ?: "WebView error")
            } catch (t: Throwable) {
                fail(result, WireCodec.ModStatus.INTERNAL_ERROR.code, t.message ?: "WebView internal error")
            }
        }
    }

    private fun dispatchMethod(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "capabilities" -> result.success(
                mapOf(
                    "supported" to true,
                    "supportsEvaluateScript" to true,
                    "supportsPostMessage" to true,
                    "supportsHistoryQuery" to true,
                    "supportsLoadHtml" to true,
                ),
            )
            "createSession" -> handleCreateSession(call, result)
            "destroySession" -> {
                val sid = call.argument<Number>("sessionId")?.toInt() ?: 0
                teardownSession(sid)
                result.success(null)
            }
            "navigate" -> handleNavigate(call, result)
            "loadHtml" -> handleLoadHtml(call, result)
            "reload" -> {
                requireLiveSession(call).webView.reload()
                result.success(null)
            }
            "stopLoading" -> {
                requireLiveSession(call).webView.stopLoading()
                result.success(null)
            }
            "goBack" -> {
                val s = requireLiveSession(call)
                if (!s.allowsBackForward) {
                    throw WireCodec.DirectException(WireCodec.ModStatus.PERMISSION_DENIED.code, "back/forward disabled")
                }
                if (s.webView.canGoBack()) s.webView.goBack()
                result.success(null)
            }
            "goForward" -> {
                val s = requireLiveSession(call)
                if (!s.allowsBackForward) {
                    throw WireCodec.DirectException(WireCodec.ModStatus.PERMISSION_DENIED.code, "back/forward disabled")
                }
                if (s.webView.canGoForward()) s.webView.goForward()
                result.success(null)
            }
            "setAllowsBackForward" -> {
                requireLiveSession(call).allowsBackForward = call.argument<Boolean>("enabled") ?: true
                result.success(null)
            }
            "setScrollable" -> {
                val scrollable = call.argument<Boolean>("scrollable") ?: true
                val s = requireLiveSession(call)
                s.configureScroll(scrollable)
                result.success(null)
            }
            "postMessage" -> handlePostMessage(call, result)
            "evaluateScript" -> handleEvaluateScript(call, result)
            "cancelEvaluateScript" -> {
                val reqId = call.argument<Number>("requestId")?.toLong() ?: 0L
                cancelEval(reqId)
                result.success(null)
            }
            "attachView" -> {
                val sid = call.argument<Number>("sessionId")?.toInt() ?: 0
                val scrollable = call.argument<Boolean>("scrollable") ?: true
                val s = sessions[sid]
                if (s != null && !s.destroyed) {
                    s.configureScroll(scrollable)
                    platformViews[sid]?.let { view ->
                        s.mountedView = view
                        view.attachWebView(s.webView, scrollable)
                    }
                }
                result.success(null)
            }
            "detachView" -> {
                val sid = call.argument<Number>("sessionId")?.toInt() ?: 0
                sessions[sid]?.let { s ->
                    s.mountedView?.detachWebView()
                    s.mountedView = null
                }
                result.success(null)
            }
            else -> result.notImplemented()
        }
    }

    @SuppressLint("SetJavaScriptEnabled", "AddJavascriptInterface")
    private fun handleCreateSession(call: MethodCall, result: MethodChannel.Result) {
        val sid = call.argument<Number>("sessionId")?.toInt() ?: 0
        if (sid <= 0) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "sessionId must be positive")
        }
        val rawInitial = call.argument<String>("initialUrl") ?: ""
        val trimmedInitial = if (rawInitial.isEmpty()) {
            null
        } else {
            UrlPolicy.validateUrl(rawInitial)
                ?: throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "blocked initial WebView URL")
        }
        val allowsBackForward = call.argument<Boolean>("allowsBackForward") ?: true
        val javascriptEnabled = call.argument<Boolean>("javascriptEnabled") ?: true
        val userAgent = call.argument<String>("userAgent")

        teardownSession(sid)
        val ctx = appContext!!
        val wv = webViewFactory(ctx)
        wv.settings.apply {
            javaScriptEnabled = javascriptEnabled
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            if (!userAgent.isNullOrEmpty()) {
                userAgentString = userAgent
            }
        }

        val session = ManagedWebViewSession(
            sessionId = sid,
            webView = wv,
            allowsBackForward = allowsBackForward,
            javascriptEnabled = javascriptEnabled,
        )
        wv.addJavascriptInterface(BridgeReceiver(session), AndroidWebViewHost.JS_BRIDGE_NAME)
        wv.webViewClient = buildWebViewClient(session)
        wv.webChromeClient = buildWebChromeClient(session)
        sessions[sid] = session

        platformViews[sid]?.let { view ->
            session.mountedView = view
            session.configureScroll(view.scrollable)
            view.attachWebView(wv, view.scrollable)
        }
        if (trimmedInitial != null) {
            session.lastRequestedUrl = trimmedInitial
            wv.loadUrl(trimmedInitial)
        }
        result.success(null)
    }

    private fun handleNavigate(call: MethodCall, result: MethodChannel.Result) {
        val raw = call.argument<String>("url") ?: ""
        val safe = UrlPolicy.validateUrl(raw)
            ?: throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "blocked WebView URL")
        val s = requireLiveSession(call)
        s.lastRequestedUrl = safe
        s.webView.loadUrl(safe)
        result.success(null)
    }

    private fun handleLoadHtml(call: MethodCall, result: MethodChannel.Result) {
        val html = call.argument<String>("html") ?: ""
        val rawBase = call.argument<String>("baseUrl")
        val safeBase = if (rawBase.isNullOrEmpty()) {
            null
        } else {
            UrlPolicy.validateUrl(rawBase)
                ?: throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "blocked WebView baseUrl")
        }
        val s = requireLiveSession(call)
        s.lastRequestedUrl = safeBase ?: "about:blank"
        s.webView.loadDataWithBaseURL(safeBase, html, "text/html", "UTF-8", null)
        result.success(null)
    }

    private fun handlePostMessage(call: MethodCall, result: MethodChannel.Result) {
        val message = call.argument<String>("message") ?: ""
        UrlPolicy.validateMessageBody(message)
        val s = requireLiveSession(call)
        if (!s.javascriptEnabled) {
            throw WireCodec.DirectException(WireCodec.ModStatus.PERMISSION_DENIED.code, "JavaScript disabled")
        }
        val js = "window.dispatchEvent(new MessageEvent('message',{data:${UrlPolicy.jsonStringLiteral(message)}}));"
        s.webView.evaluateJavascript(js, null)
        result.success(null)
    }

    private fun handleEvaluateScript(call: MethodCall, result: MethodChannel.Result) {
        val sid = call.argument<Number>("sessionId")?.toInt() ?: 0
        val script = call.argument<String>("script") ?: ""
        val reqId = call.argument<Number>("requestId")?.toLong() ?: 0L

        if (reqId != 0L && cancelTombstones.remove(reqId)) {
            fail(result, WireCodec.ModStatus.CANCELLED.code, "evaluateScript cancelled")
            return
        }
        val s = sessions[sid]
        if (s == null || s.destroyed) {
            fail(result, WireCodec.ModStatus.NOT_FOUND.code, "unknown WebView session $sid")
            return
        }
        if (!s.javascriptEnabled) {
            fail(result, WireCodec.ModStatus.PERMISSION_DENIED.code, "JavaScript disabled")
            return
        }

        val entry = PendingEval(sid, result)
        if (reqId != 0L) {
            pendingEvals.put(reqId, entry)?.let { superseded ->
                fail(superseded.result, WireCodec.ModStatus.CANCELLED.code, "superseded evaluateScript")
            }
        }
        s.webView.evaluateJavascript(script) { raw ->
            postOnMain {
                if (reqId != 0L) {
                    if (pendingEvals[reqId] !== entry) return@postOnMain
                    pendingEvals.remove(reqId)
                }
                entry.result.success(UrlPolicy.decodeJsEvalResult(raw))
            }
        }
    }

    private fun cancelEval(requestId: Long) {
        if (requestId == 0L) return
        val pending = pendingEvals.remove(requestId)
        if (pending != null) {
            fail(pending.result, WireCodec.ModStatus.CANCELLED.code, "evaluateScript cancelled")
            return
        }
        cancelTombstones.add(requestId)
        while (cancelTombstones.size > MAX_CANCEL_TOMBSTONES) {
            val oldest = cancelTombstones.iterator().next()
            cancelTombstones.remove(oldest)
        }
    }

    private fun teardownSession(sessionId: Int) {
        sessions.remove(sessionId)?.disposeWebView()
        val it = pendingEvals.entries.iterator()
        val cancelled = ArrayList<PendingEval>()
        while (it.hasNext()) {
            val entry = it.next().value
            if (entry.sessionId == sessionId) {
                cancelled.add(entry)
                it.remove()
            }
        }
        for (entry in cancelled) {
            fail(entry.result, WireCodec.ModStatus.CANCELLED.code, "WebView session destroyed")
        }
    }

    private fun requireLiveSession(call: MethodCall): ManagedWebViewSession {
        val sid = call.argument<Number>("sessionId")?.toInt() ?: 0
        val s = sessions[sid]
        if (s == null || s.destroyed) {
            throw WireCodec.DirectException(WireCodec.ModStatus.NOT_FOUND.code, "unknown WebView session $sid")
        }
        return s
    }

    private fun buildWebViewClient(session: ManagedWebViewSession): WebViewClient = object : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean {
            val url = request?.url?.toString() ?: return true
            return !UrlPolicy.isSafeUrl(url)
        }

        override fun onPageStarted(view: WebView?, url: String?, favicon: Bitmap?) {
            if (session.destroyed) return
            val effective = url?.takeIf { it.isNotEmpty() } ?: session.lastRequestedUrl
            if (effective.isNotEmpty()) session.lastRequestedUrl = effective
            emitCallback("onNavigationStarted", mapOf("sessionId" to session.sessionId, "url" to effective))
        }

        override fun onPageFinished(view: WebView?, url: String?) {
            if (session.destroyed) return
            val effective = url?.takeIf { it.isNotEmpty() } ?: session.lastRequestedUrl
            if (effective.isNotEmpty()) session.lastRequestedUrl = effective
            val canBack = session.allowsBackForward && (view?.canGoBack() == true)
            val canFwd = session.allowsBackForward && (view?.canGoForward() == true)
            emitCallback(
                "onNavigationFinished",
                mapOf(
                    "sessionId" to session.sessionId,
                    "url" to effective,
                    "canGoBack" to canBack,
                    "canGoForward" to canFwd,
                ),
            )
        }

        override fun onReceivedError(view: WebView?, request: WebResourceRequest?, error: WebResourceError?) {
            if (session.destroyed) return
            val isMain = request?.isForMainFrame ?: true
            val code = error?.errorCode ?: WireCodec.ModStatus.INTERNAL_ERROR.code
            val message = error?.description?.toString()?.takeIf { it.isNotEmpty() } ?: "WebView navigation failed"
            emitCallback(
                "onNavigationError",
                mapOf(
                    "sessionId" to session.sessionId,
                    "code" to code,
                    "message" to message,
                    "isMainFrame" to isMain,
                ),
            )
        }

        override fun onReceivedHttpError(
            view: WebView?,
            request: WebResourceRequest?,
            errorResponse: WebResourceResponse?,
        ) {
            if (session.destroyed) return
            val status = errorResponse?.statusCode ?: return
            if (status < 400) return
            val isMain = request?.isForMainFrame ?: true
            val reason = errorResponse.reasonPhrase?.takeIf { it.isNotEmpty() } ?: "HTTP $status"
            emitCallback(
                "onNavigationError",
                mapOf(
                    "sessionId" to session.sessionId,
                    "code" to status,
                    "message" to reason,
                    "isMainFrame" to isMain,
                ),
            )
        }
    }

    private fun buildWebChromeClient(session: ManagedWebViewSession): WebChromeClient = object : WebChromeClient() {
        override fun onProgressChanged(view: WebView?, newProgress: Int) {
            if (session.destroyed) return
            val bps = newProgress.coerceIn(0, 100) * 100
            emitCallback("onProgressChanged", mapOf("sessionId" to session.sessionId, "progressBps" to bps))
        }
    }

    private fun emitCallback(method: String, args: Map<String, Any?>) {
        postOnMain {
            if (!detached) {
                channel?.invokeMethod(method, args)
            }
        }
    }

    private fun fail(result: MethodChannel.Result, status: Int, message: String) {
        result.error("NV_$status", message, null)
    }

    private fun postOnMain(action: () -> Unit) {
        if (Looper.myLooper() === mainHandler.looper) {
            action()
        } else {
            mainHandler.post(action)
        }
    }

    companion object {
        const val CHANNEL_NAME: String = "io.github.nativeview.webview/flutter"
        const val PLATFORM_VIEW_TYPE: String = "io.github.nativeview.webview/platform_view"
        private const val MAX_CANCEL_TOMBSTONES: Int = 256
    }
}
