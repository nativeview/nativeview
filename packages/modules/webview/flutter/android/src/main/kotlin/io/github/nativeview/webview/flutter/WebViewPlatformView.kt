package io.github.nativeview.webview.flutter

import android.content.Context
import android.view.View
import android.view.ViewGroup
import android.webkit.WebView
import android.widget.FrameLayout
import io.flutter.plugin.common.StandardMessageCodec
import io.flutter.plugin.platform.PlatformView
import io.flutter.plugin.platform.PlatformViewFactory

/**
 * Flutter [PlatformView] container hosting a session's live `android.webkit.WebView` without
 * owning the Dart-managed session lifecycle.
 */
internal class WebViewPlatformView(
    context: Context,
    private val sessionId: Int,
    initialScrollable: Boolean,
    private val plugin: NvWebViewFlutterPlugin,
) : PlatformView {

    val container: FrameLayout = FrameLayout(context)
    var scrollable: Boolean = initialScrollable
        private set
    private var mountedWebView: WebView? = null
    private var disposed: Boolean = false

    init {
        plugin.registerPlatformView(sessionId, this)
    }

    override fun getView(): View = container

    fun attachWebView(webView: WebView, enabledScroll: Boolean) {
        if (disposed) return
        scrollable = enabledScroll
        if (mountedWebView !== webView) {
            mountedWebView?.let { old ->
                if (old.parent === container) container.removeView(old)
            }
            (webView.parent as? ViewGroup)?.removeView(webView)
            container.addView(
                webView,
                FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT,
                ),
            )
            mountedWebView = webView
        }
    }

    fun detachWebView() {
        val current = mountedWebView ?: return
        if (current.parent === container) {
            container.removeView(current)
        }
        mountedWebView = null
    }

    override fun dispose() {
        if (disposed) return
        disposed = true
        detachWebView()
        plugin.unregisterPlatformView(sessionId, this)
    }
}

/** [PlatformViewFactory] registered under `io.github.nativeview.webview/platform_view`. */
internal class WebViewPlatformViewFactory(
    private val plugin: NvWebViewFlutterPlugin,
) : PlatformViewFactory(StandardMessageCodec.INSTANCE) {

    @Suppress("UNCHECKED_CAST")
    override fun create(context: Context, viewId: Int, args: Any?): PlatformView {
        val params = args as? Map<String, Any?> ?: emptyMap()
        val sessionId = (params["sessionId"] as? Number)?.toInt() ?: 0
        val scrollable = (params["scrollable"] as? Boolean) ?: true
        return WebViewPlatformView(context, sessionId, scrollable, plugin)
    }
}
