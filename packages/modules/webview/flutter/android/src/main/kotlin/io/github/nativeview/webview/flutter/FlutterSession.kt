package io.github.nativeview.webview.flutter

import android.annotation.SuppressLint
import android.content.MutableContextWrapper
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.webkit.WebView
import android.webkit.WebViewClient
import io.github.nativeview.webview.AndroidWebViewHost
import io.github.nativeview.webview.ProxyLease

internal class ManagedWebViewSession(
    val sessionId: Int,
    val contextWrapper: MutableContextWrapper,
    val webView: WebView,
    val proxy: ProxyLease,
    var allowsBackForward: Boolean,
    val javascriptEnabled: Boolean,
    val dataPartition: String? = null,
    val ephemeral: Boolean = false,
    val ephemeralProfileName: String? = null,
    private val onProfileCleanup: ((String) -> Unit)? = null,
) {
    var lastRequestedUrl: String = ""
    var scrollable: Boolean = true
    var scrollableExplicitlySet: Boolean = false
    var activeViewId: Long? = null
    @Volatile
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
        activeViewId = null
        mountedView?.detachWebView()
        mountedView = null
        webView.setOnTouchListener(null)
        webView.removeJavascriptInterface(AndroidWebViewHost.JS_BRIDGE_NAME)
        webView.webViewClient = WebViewClient()
        webView.webChromeClient = null
        webView.stopLoading()
        (webView.parent as? ViewGroup)?.removeView(webView)
        webView.destroy()
        proxy.release()
        if (ephemeralProfileName != null) {
            onProfileCleanup?.invoke(ephemeralProfileName)
        }
    }
}
