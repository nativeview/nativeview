package io.github.nativeview.webview

import android.content.Context
import android.widget.FrameLayout
import io.github.nativeview.hybrid.WebViewConfig

/**
 * Standalone Android `FrameLayout` view binding a live `android.webkit.WebView` session owned by
 * [AndroidWebViewHost] (or lazily creating an unmanaged bootstrap session for `initialUrl`).
 *
 * Mount directly in any Android View hierarchy without `NvAndroidNativeViewComponent` or
 * `SceneReader`.
 */
class NvWebView(
    context: Context,
    private val host: AndroidWebViewHost,
) : FrameLayout(context) {
    var boundSessionId: Int = 0
        private set
    var scrollable: Boolean = true
        private set
    private var ownsSession: Boolean = false
    private var bootstrapUrl: String = ""

    fun present(sessionId: Int = 0, scrollable: Boolean = true, initialUrl: String = "") {
        if (sessionId > 0) {
            if (ownsSession || boundSessionId != sessionId) {
                releaseBinding()
                if (host.attachSessionView(sessionId, this, scrollable)) {
                    boundSessionId = sessionId
                    ownsSession = false
                    bootstrapUrl = ""
                    this.scrollable = scrollable
                }
            } else if (this.scrollable != scrollable) {
                host.setSessionScrollable(sessionId, this, scrollable)
                this.scrollable = scrollable
            }
            return
        }

        val safeBootstrap = UrlPolicy.validateUrl(initialUrl) ?: ""
        if (safeBootstrap.isEmpty()) {
            releaseBinding()
            this.scrollable = scrollable
            return
        }

        if (!ownsSession || boundSessionId <= 0) {
            releaseBinding()
            val created = host.createSession(
                0L,
                WebViewConfig(
                    initialUrl = safeBootstrap,
                    allowsBackForward = true,
                    javascriptEnabled = true,
                    userAgent = null,
                ),
            )
            if (host.attachSessionView(created, this, scrollable)) {
                boundSessionId = created
                ownsSession = true
                bootstrapUrl = safeBootstrap
                this.scrollable = scrollable
            } else {
                host.closeSession(0L, created)
            }
        } else {
            if (bootstrapUrl != safeBootstrap) {
                host.navigate(0L, boundSessionId, safeBootstrap)
                bootstrapUrl = safeBootstrap
            }
            if (this.scrollable != scrollable) {
                host.setSessionScrollable(boundSessionId, this, scrollable)
                this.scrollable = scrollable
            }
        }
    }

    fun detachAndCleanup() {
        releaseBinding()
        removeAllViews()
    }

    override fun onDetachedFromWindow() {
        releaseBinding()
        super.onDetachedFromWindow()
    }

    private fun releaseBinding() {
        val sid = boundSessionId
        if (sid <= 0) return
        host.detachSessionView(sid, this)
        if (ownsSession) {
            try {
                host.closeSession(0L, sid)
            } catch (_: Throwable) {
                // Already torn down.
            }
        }
        boundSessionId = 0
        ownsSession = false
        bootstrapUrl = ""
    }
}
