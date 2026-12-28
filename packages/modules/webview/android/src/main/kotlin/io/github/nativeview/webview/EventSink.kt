package io.github.nativeview.webview

import io.github.nativeview.hybrid.WebViewHostBridge

/** Sink receiving host-originated WebView lifecycle and script-message events. */
interface WebViewEventSink {
    fun onLoadStart(surfaceToken: Long, sessionId: Int, url: String)
    fun onLoadEnd(surfaceToken: Long, sessionId: Int, url: String, canGoBack: Boolean, canGoForward: Boolean)
    fun onError(surfaceToken: Long, sessionId: Int, code: Int, message: String)
    fun onMessage(surfaceToken: Long, sessionId: Int, body: String)
}

/** Default [WebViewEventSink] forwarding events through generated [WebViewHostBridge] JNI emitters. */
class NativeWebViewEventSink(
    private val sinkFnPtr: Long,
    private val sinkCtxPtr: Long
) : WebViewEventSink {
    override fun onLoadStart(surfaceToken: Long, sessionId: Int, url: String) {
        if (sinkFnPtr == 0L) return
        WebViewHostBridge.emitLoadStart(sinkFnPtr, sinkCtxPtr, surfaceToken, sessionId, url)
    }

    override fun onLoadEnd(
        surfaceToken: Long,
        sessionId: Int,
        url: String,
        canGoBack: Boolean,
        canGoForward: Boolean
    ) {
        if (sinkFnPtr == 0L) return
        WebViewHostBridge.emitLoadEnd(sinkFnPtr, sinkCtxPtr, surfaceToken, sessionId, url, canGoBack, canGoForward)
    }

    override fun onError(surfaceToken: Long, sessionId: Int, code: Int, message: String) {
        if (sinkFnPtr == 0L) return
        WebViewHostBridge.emitError(sinkFnPtr, sinkCtxPtr, surfaceToken, sessionId, code, message)
    }

    override fun onMessage(surfaceToken: Long, sessionId: Int, body: String) {
        if (sinkFnPtr == 0L) return
        WebViewHostBridge.emitMessage(sinkFnPtr, sinkCtxPtr, surfaceToken, sessionId, body)
    }
}
