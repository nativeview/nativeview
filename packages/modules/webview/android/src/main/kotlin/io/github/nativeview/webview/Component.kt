package io.github.nativeview.webview

import android.content.Context
import android.view.View
import android.widget.FrameLayout
import io.github.nativeview.android.NvAndroidNativeViewComponent
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.hybrid.WebViewConfig
import io.github.nativeview.webview.generated.NvWebviewTables

/**
 * Android Views [NvAndroidNativeViewComponent] for `nv.web_view` ([NvWebviewTables.WebView.KEY]).
 *
 * Mounts a [FrameLayout] container and binds the session's `android.webkit.WebView` owned by
 * [AndroidWebViewHost] (`session_id > 0`), or lazily creates a component-owned bootstrap session
 * when `session_id == 0` and `initial_url` passes [UrlPolicy.validateUrl]. Host-owned sessions are
 * only detached on unmount/clear (never destroyed); component-owned bootstrap sessions are closed
 * cleanly when rebound or unmounted.
 */
class NvWebViewAndroidComponent(
    private val webViewHost: AndroidWebViewHost
) : NvAndroidNativeViewComponent {
    private val nodes = HashMap<Int, BoundNode>()

    private class BoundNode(
        val container: FrameLayout,
        var boundSessionId: Int = 0,
        var ownsSession: Boolean = false,
        var bootstrapUrl: String = "",
        var scrollable: Boolean = true
    )

    override fun tableKey(): Key64 = NvWebviewTables.WebView.KEY

    override fun subtag(scene: SceneReader, table: TableReader, nodeIndex: Int): Int = 1

    override fun mount(
        context: Context,
        nodeId: Int,
        subtag: Int,
        scene: SceneReader,
        table: TableReader,
        host: FrameHost,
        density: Float
    ): View {
        val container = FrameLayout(context)
        val node = BoundNode(container)
        nodes.put(nodeId, node)?.let { releaseNode(it) }
        applyRow(node, nodeId, scene, table)
        return container
    }

    override fun sync(
        view: View,
        nodeId: Int,
        scene: SceneReader,
        table: TableReader,
        host: FrameHost,
        density: Float,
        full: Boolean
    ) {
        val node = nodes[nodeId] ?: return
        if (node.container !== view) return
        applyRow(node, nodeId, scene, table)
    }

    override fun unmount(view: View, nodeId: Int) {
        val node = nodes[nodeId] ?: return
        if (node.container !== view) return
        nodes.remove(nodeId)
        releaseNode(node)
    }

    override fun clear() {
        val live = ArrayList(nodes.values)
        nodes.clear()
        for (node in live) releaseNode(node)
    }

    override fun focus(view: View): Boolean {
        val node = nodes.values.firstOrNull { it.container === view }
        val wv = node?.takeIf { it.boundSessionId > 0 }?.let { webViewHost.sessionWebView(it.boundSessionId) }
        return (wv ?: view).requestFocus()
    }

    override fun blur(view: View): Boolean {
        val node = nodes.values.firstOrNull { it.container === view }
        val wv = node?.takeIf { it.boundSessionId > 0 }?.let { webViewHost.sessionWebView(it.boundSessionId) }
        wv?.clearFocus()
        view.clearFocus()
        return true
    }

    /** Number of currently mounted `nv.web_view` nodes (tests, diagnostics). */
    fun liveViews(): Int = nodes.size

    private fun applyRow(node: BoundNode, nodeId: Int, scene: SceneReader, table: TableReader) {
        val index = scene.resolve(nodeId)
        val row = if (index <= 0) -1 else scene.rowOf(table, index)
        val sessionId = if (row < 0) 0 else table.u32(row, NvWebviewTables.WebView.SESSION_ID)
        val scrollable = if (row < 0) true else table.bool(row, NvWebviewTables.WebView.SCROLLABLE)
        val initialUrl = if (row < 0) "" else scene.text(table, row, NvWebviewTables.WebView.INITIAL_URL)

        if (sessionId > 0) {
            if (node.ownsSession || node.boundSessionId != sessionId) {
                releaseBinding(node)
                if (webViewHost.attachSessionView(sessionId, node.container, scrollable)) {
                    node.boundSessionId = sessionId
                    node.ownsSession = false
                    node.bootstrapUrl = ""
                    node.scrollable = scrollable
                }
            } else if (node.scrollable != scrollable) {
                webViewHost.setSessionScrollable(sessionId, node.container, scrollable)
                node.scrollable = scrollable
            }
            return
        }

        // Unmanaged bootstrap path (`session_id == 0` with safe `initial_url`).
        val safeBootstrap = UrlPolicy.validateUrl(initialUrl) ?: ""
        if (safeBootstrap.isEmpty()) {
            releaseBinding(node)
            node.scrollable = scrollable
            return
        }

        if (!node.ownsSession || node.boundSessionId <= 0) {
            releaseBinding(node)
            val created = webViewHost.createSession(
                0L,
                WebViewConfig(
                    initialUrl = safeBootstrap,
                    allowsBackForward = true,
                    javascriptEnabled = true,
                    userAgent = null
                )
            )
            if (webViewHost.attachSessionView(created, node.container, scrollable)) {
                node.boundSessionId = created
                node.ownsSession = true
                node.bootstrapUrl = safeBootstrap
                node.scrollable = scrollable
            } else {
                webViewHost.closeSession(0L, created)
            }
        } else {
            if (node.bootstrapUrl != safeBootstrap) {
                webViewHost.navigate(0L, node.boundSessionId, safeBootstrap)
                node.bootstrapUrl = safeBootstrap
            }
            if (node.scrollable != scrollable) {
                webViewHost.setSessionScrollable(node.boundSessionId, node.container, scrollable)
                node.scrollable = scrollable
            }
        }
    }

    private fun releaseBinding(node: BoundNode) {
        val sid = node.boundSessionId
        if (sid <= 0) return
        webViewHost.detachSessionView(sid, node.container)
        if (node.ownsSession) {
            try {
                webViewHost.closeSession(0L, sid)
            } catch (_: Throwable) {
                // Already torn down.
            }
        }
        node.boundSessionId = 0
        node.ownsSession = false
        node.bootstrapUrl = ""
    }

    private fun releaseNode(node: BoundNode) {
        releaseBinding(node)
        node.container.removeAllViews()
    }
}
