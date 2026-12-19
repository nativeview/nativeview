package io.github.nativeview.webview

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvLocalEventHub
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.WebViewDirectConstants

/**
 * Registers lazy default [AndroidWebViewHost] + [NvLocalEventHub] factories on [NvServiceRegistry]
 * via `androidx.startup` so `WebViewClient()` and its event flows work with zero setup.
 */
class WebViewInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        val hub = NvLocalEventHub()
        val sink = object : WebViewEventSink {
            override fun onLoadStart(surfaceToken: Long, sessionId: Int, url: String) {
                val w = WireCodec.Writer()
                w.putU32(sessionId); w.putStr(url)
                hub.emit(WebViewDirectConstants.SERVICE_ID, WebViewDirectConstants.EVENT_LOAD_START, 0, w.toByteArray())
            }

            override fun onLoadEnd(
                surfaceToken: Long,
                sessionId: Int,
                url: String,
                canGoBack: Boolean,
                canGoForward: Boolean,
            ) {
                val w = WireCodec.Writer()
                w.putU32(sessionId); w.putStr(url); w.putBool(canGoBack); w.putBool(canGoForward)
                hub.emit(WebViewDirectConstants.SERVICE_ID, WebViewDirectConstants.EVENT_LOAD_END, 0, w.toByteArray())
            }

            override fun onError(surfaceToken: Long, sessionId: Int, code: Int, message: String) {
                val w = WireCodec.Writer()
                w.putU32(sessionId); w.putI32(code); w.putStr(message)
                hub.emit(WebViewDirectConstants.SERVICE_ID, WebViewDirectConstants.EVENT_ERROR, 0, w.toByteArray())
            }

            override fun onMessage(surfaceToken: Long, sessionId: Int, body: String) {
                val w = WireCodec.Writer()
                w.putU32(sessionId); w.putStr(body)
                hub.emit(WebViewDirectConstants.SERVICE_ID, WebViewDirectConstants.EVENT_MESSAGE, 0, w.toByteArray())
            }
        }
        NvServiceRegistry.registerDefaultProviderFactory(WebViewDirectConstants.SERVICE_ID) {
            AndroidWebViewHost(context = appCtx, eventSink = sink)
        }
        NvServiceRegistry.registerDefaultEventTransportFactory(WebViewDirectConstants.SERVICE_ID) {
            hub
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
