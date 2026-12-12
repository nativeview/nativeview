package io.github.nativeview.companion

import android.widget.FrameLayout
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import io.github.nativeview.camera.AndroidCameraHost
import io.github.nativeview.camera.CameraPreviewSpec
import io.github.nativeview.camera.NvCameraPreviewView
import io.github.nativeview.camera.generated.NvCameraTables
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.hybrid.VideoPlayerConfig
import io.github.nativeview.hybrid.WebViewConfig
import io.github.nativeview.video.AndroidVideoHost
import io.github.nativeview.video.VideoPlayerContainerView
import io.github.nativeview.video.generated.NvVideoTables
import io.github.nativeview.webview.AndroidWebViewHost
import io.github.nativeview.webview.generated.NvWebviewTables

@Immutable
internal data class CameraPreviewSnapshot(val spec: CameraPreviewSpec) : NvComponentSnapshot

/**
 * Jetpack Compose native-view component for `nv.camera.preview` backed by CameraX's
 * [NvCameraPreviewView] (`PreviewView`) and [AndroidCameraHost] (including Y-plane QR scanning).
 */
class CameraPreviewComposeComponent(
    private val host: AndroidCameraHost,
) : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvCameraTables.CameraPreview.KEY

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot? {
        val spec = CameraPreviewSpec.fromScene(scene, nodeIndex) ?: return null
        return CameraPreviewSnapshot(spec)
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        controller: NvSurfaceController,
        visible: Boolean,
        children: @Composable () -> Unit,
    ) {
        val snap = snapshot as? CameraPreviewSnapshot ?: return
        AndroidView(
            modifier = modifier,
            factory = { ctx -> NvCameraPreviewView(ctx) },
            update = { view ->
                if (visible) {
                    view.bind(host, snap.spec)
                } else {
                    view.unbind()
                }
            },
            onRelease = { view -> view.unbind() },
        )
    }
}

@Immutable
internal data class VideoPlayerSnapshot(
    val sessionId: Int,
    val fit: Int,
    val controls: Boolean,
    val posterUri: String,
    val initialSrc: String,
) : NvComponentSnapshot

private class VideoBootstrapHolder(private val host: AndroidVideoHost) {
    var sessionId: Int = 0
    var src: String = ""

    fun resolveSession(explicitId: Int, initialSrc: String): Int {
        if (explicitId != 0) {
            release()
            return explicitId
        }
        if (initialSrc.isEmpty()) {
            release()
            return 0
        }
        if (sessionId != 0 && src == initialSrc) return sessionId
        release()
        val created = runCatching {
            host.createSession(
                0L,
                VideoPlayerConfig(
                    sourceUri = initialSrc,
                    autoplay = false,
                    muted = false,
                    looping = false,
                    allowBackgroundAudio = false,
                    volume = 1.0f,
                    playbackRate = 1.0f,
                    progressIntervalMs = 0,
                ),
            )
        }.getOrDefault(0)
        if (created != 0) {
            sessionId = created
            src = initialSrc
        }
        return created
    }

    fun release() {
        val sid = sessionId
        sessionId = 0
        src = ""
        if (sid != 0) runCatching { host.closeSession(0L, sid) }
    }
}

/**
 * Jetpack Compose native-view component for `nv.video.player` backed by [VideoPlayerContainerView]
 * and [AndroidVideoHost].
 */
class VideoComposeComponent(
    private val host: AndroidVideoHost,
) : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvVideoTables.VideoPlayer.KEY

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot? {
        val row = scene.rowOf(table, nodeIndex)
        if (row < 0) return null
        return VideoPlayerSnapshot(
            sessionId = table.u32(row, NvVideoTables.VideoPlayer.SESSION_ID),
            fit = table.u32(row, NvVideoTables.VideoPlayer.FIT),
            controls = table.bool(row, NvVideoTables.VideoPlayer.CONTROLS),
            posterUri = scene.text(table, row, NvVideoTables.VideoPlayer.POSTER_URI).orEmpty(),
            initialSrc = scene.text(table, row, NvVideoTables.VideoPlayer.INITIAL_SRC).orEmpty(),
        )
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        controller: NvSurfaceController,
        visible: Boolean,
        children: @Composable () -> Unit,
    ) {
        val snap = snapshot as? VideoPlayerSnapshot ?: return
        val bootstrap = remember(node.id, host) { VideoBootstrapHolder(host) }
        DisposableEffect(bootstrap) { onDispose { bootstrap.release() } }
        AndroidView(
            modifier = modifier,
            factory = { ctx -> VideoPlayerContainerView(ctx, host) },
            update = { view ->
                val sid = if (visible) bootstrap.resolveSession(snap.sessionId, snap.initialSrc) else 0
                view.bind(sid, snap.fit, snap.controls, snap.posterUri)
            },
            onRelease = { view ->
                view.detachAndCleanup()
                bootstrap.release()
            },
        )
    }
}

@Immutable
internal data class WebViewSnapshot(
    val sessionId: Int,
    val scrollable: Boolean,
    val initialUrl: String,
) : NvComponentSnapshot

private class WebViewAttachHolder(private val host: AndroidWebViewHost) {
    var attachedSessionId: Int = 0
    var bootstrapSessionId: Int = 0
    var bootstrapUrl: String = ""
    private var attachedContainer: FrameLayout? = null

    fun sync(container: FrameLayout, explicitId: Int, scrollable: Boolean, initialUrl: String, visible: Boolean) {
        if (!visible) {
            detach(container)
            return
        }
        val targetId = if (explicitId != 0) {
            releaseBootstrap(container)
            explicitId
        } else if (initialUrl.isNotEmpty()) {
            ensureBootstrap(container, initialUrl)
        } else {
            releaseBootstrap(container)
            0
        }
        if (targetId == 0) {
            detach(container)
            return
        }
        if (attachedSessionId != targetId || attachedContainer !== container) {
            detach(attachedContainer ?: container)
            if (host.attachSessionView(targetId, container, scrollable)) {
                attachedSessionId = targetId
                attachedContainer = container
            }
        } else {
            host.setSessionScrollable(targetId, container, scrollable)
        }
    }

    private fun ensureBootstrap(container: FrameLayout, url: String): Int {
        if (bootstrapSessionId != 0 && bootstrapUrl == url) return bootstrapSessionId
        releaseBootstrap(container)
        val created = runCatching {
            host.createSession(
                0L,
                WebViewConfig(
                    initialUrl = url,
                    allowsBackForward = true,
                    javascriptEnabled = true,
                    userAgent = null,
                    dataPartition = null,
                    ephemeral = true,
                ),
            )
        }.getOrDefault(0)
        if (created != 0) {
            bootstrapSessionId = created
            bootstrapUrl = url
        }
        return created
    }

    fun detach(container: FrameLayout?) {
        val sid = attachedSessionId
        val targetContainer = container ?: attachedContainer
        attachedSessionId = 0
        attachedContainer = null
        if (sid != 0 && targetContainer != null) {
            runCatching { host.detachSessionView(sid, targetContainer) }
        }
    }

    fun releaseBootstrap(container: FrameLayout?) {
        val sid = bootstrapSessionId
        bootstrapSessionId = 0
        bootstrapUrl = ""
        if (sid != 0) {
            if (attachedSessionId == sid) detach(container)
            runCatching { host.closeSession(0L, sid) }
        }
    }

    fun releaseAll(container: FrameLayout? = null) {
        val targetContainer = container ?: attachedContainer
        detach(targetContainer)
        releaseBootstrap(targetContainer)
    }
}

/**
 * Jetpack Compose native-view component for `nv.webview` backed by [AndroidWebViewHost].
 */
class WebViewComposeComponent(
    private val host: AndroidWebViewHost,
) : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvWebviewTables.WebView.KEY

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot? {
        val row = scene.rowOf(table, nodeIndex)
        if (row < 0) return null
        return WebViewSnapshot(
            sessionId = table.u32(row, NvWebviewTables.WebView.SESSION_ID),
            scrollable = table.bool(row, NvWebviewTables.WebView.SCROLLABLE),
            initialUrl = scene.text(table, row, NvWebviewTables.WebView.INITIAL_URL).orEmpty(),
        )
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        controller: NvSurfaceController,
        visible: Boolean,
        children: @Composable () -> Unit,
    ) {
        val snap = snapshot as? WebViewSnapshot ?: return
        val holder = remember(node.id, host) { WebViewAttachHolder(host) }
        DisposableEffect(holder) { onDispose { holder.releaseAll() } }
        AndroidView(
            modifier = modifier,
            factory = { ctx -> FrameLayout(ctx) },
            update = { container ->
                holder.sync(container, snap.sessionId, snap.scrollable, snap.initialUrl, visible)
            },
            onRelease = { container -> holder.releaseAll(container) },
        )
    }
}
