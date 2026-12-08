package io.github.nativeview.video

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.widget.FrameLayout
import io.github.nativeview.android.NvAndroidNativeViewComponent
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.VideoPlayerConfig
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode
import io.github.nativeview.video.generated.NvVideoTables.VideoPlayer

/**
 * Container [FrameLayout] hosting a [SurfaceView] that stays strictly bounded within container
 * padding for all [VideoResizeMode] values (`CONTAIN` letterboxes/pillarboxes, `COVER` uses
 * `MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT_WITH_CROPPING` so the hardware surface never
 * overflows the container, and `FILL` stretches to bounds) while forwarding [SurfaceHolder.Callback]
 * updates to [AndroidVideoHost].
 */
class VideoPlayerContainerView internal constructor(
    context: Context,
    private val host: AndroidVideoHost,
    val surfaceView: SurfaceView,
) : FrameLayout(context) {

    constructor(context: Context, host: AndroidVideoHost) : this(context, host, SurfaceView(context))

    var boundSessionId: Int = 0
        private set

    var fitMode: Int = VideoResizeMode.CONTAIN
        private set

    var controlsEnabled: Boolean = true
        private set

    var posterUri: String = ""
        private set

    var videoWidth: Int = 0
        private set

    var videoHeight: Int = 0
        private set

    private var activeHolder: SurfaceHolder? = null
    private var attachedToHost: Boolean = false
    private var attachingSessionId: Int = 0
    private var attachGeneration: Long = 0L
    private var holderCallbackRegistered: Boolean = false
    private var destroyingSurface: Boolean = false
    private val mainHandler = Handler(Looper.getMainLooper())

    internal fun currentAttachGeneration(): Long = attachGeneration

    internal fun createSizeObserver(expectedSessionId: Int, expectedGeneration: Long): VideoSizeObserver =
        VideoSizeObserver { width, height ->
            val applySize = {
                val matchesActive = expectedSessionId != 0 &&
                    expectedSessionId == boundSessionId &&
                    expectedGeneration == attachGeneration &&
                    (attachedToHost || attachingSessionId == expectedSessionId)
                if (matchesActive && (videoWidth != width || videoHeight != height)) {
                    videoWidth = width
                    videoHeight = height
                    relayoutSurfaceIfSized()
                }
            }
            if (Looper.myLooper() == Looper.getMainLooper()) {
                applySize()
            } else {
                mainHandler.post(applySize)
            }
        }

    private val holderCallback = object : SurfaceHolder.Callback {
        override fun surfaceCreated(holder: SurfaceHolder) {
            activeHolder = holder
            val sid = boundSessionId
            if (sid != 0 && attachedToHost) {
                host.updateSessionSurfaceHolder(sid, this@VideoPlayerContainerView, holder)
            }
        }

        override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
            activeHolder = holder
        }

        override fun surfaceDestroyed(holder: SurfaceHolder) {
            destroyingSurface = true
            try {
                if (activeHolder === holder) {
                    activeHolder = null
                }
                val sid = boundSessionId
                if (sid != 0 && attachedToHost) {
                    host.updateSessionSurfaceHolder(sid, this@VideoPlayerContainerView, null)
                }
            } finally {
                destroyingSurface = false
            }
        }
    }

    init {
        clipChildren = true
        clipToPadding = true
        addView(
            surfaceView,
            LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT, Gravity.CENTER),
        )
        ensureHolderCallbackRegistered()
    }

    private fun ensureHolderCallbackRegistered() {
        if (!holderCallbackRegistered) {
            val holder = surfaceView.holder
            holder.addCallback(holderCallback)
            holderCallbackRegistered = true
            if (
                activeHolder == null &&
                !destroyingSurface &&
                !holder.isCreating &&
                holder.surface?.isValid == true
            ) {
                activeHolder = holder
            }
        }
    }

    private fun attachToHost(sessionId: Int, fit: Int): Boolean {
        val prevWidth = videoWidth
        val prevHeight = videoHeight
        val gen = ++attachGeneration
        attachingSessionId = sessionId
        val observer = createSizeObserver(sessionId, gen)
        val attached = try {
            host.attachSessionSurface(
                sessionId = sessionId,
                holder = activeHolder,
                attachmentKey = this,
                sizeObserver = observer,
                fitMode = fit,
            )
        } finally {
            if (attachingSessionId == sessionId) {
                attachingSessionId = 0
            }
        }
        if (attachGeneration != gen) {
            return false
        }
        attachedToHost = attached
        if (attached) {
            val dims = host.videoDimensionsOf(sessionId)
            if (dims != null && (videoWidth != dims.first || videoHeight != dims.second)) {
                videoWidth = dims.first
                videoHeight = dims.second
                relayoutSurfaceIfSized()
            }
        } else {
            attachGeneration++
            videoWidth = prevWidth
            videoHeight = prevHeight
        }
        return attached
    }

    fun bind(
        sessionId: Int,
        fit: Int = VideoResizeMode.CONTAIN,
        controls: Boolean = true,
        poster: String = "",
    ) {
        ensureHolderCallbackRegistered()
        val normalizedFit = when (fit) {
            VideoResizeMode.CONTAIN, VideoResizeMode.COVER, VideoResizeMode.FILL -> fit
            else -> VideoResizeMode.CONTAIN
        }
        val fitChanged = fitMode != normalizedFit
        fitMode = normalizedFit
        controlsEnabled = controls
        posterUri = poster

        if (boundSessionId != sessionId) {
            mainHandler.removeCallbacksAndMessages(null)
            val prevSid = boundSessionId
            val wasAttached = attachedToHost
            val gen = ++attachGeneration
            attachedToHost = false
            boundSessionId = sessionId
            if (prevSid != 0 && wasAttached) {
                host.detachSessionSurface(prevSid, this)
                if (attachGeneration != gen) {
                    return
                }
            }
            if (sessionId != 0) {
                val dims = host.videoDimensionsOf(sessionId)
                videoWidth = dims?.first ?: 0
                videoHeight = dims?.second ?: 0
                attachToHost(sessionId, normalizedFit)
            } else {
                videoWidth = 0
                videoHeight = 0
            }
            relayoutSurfaceIfSized()
        } else if (sessionId != 0 && !attachedToHost) {
            attachToHost(sessionId, normalizedFit)
            if (fitChanged) relayoutSurfaceIfSized()
        } else if (fitChanged) {
            if (sessionId != 0) {
                host.updateSessionFitMode(sessionId, normalizedFit)
            }
            relayoutSurfaceIfSized()
        }
    }

    fun detachAndCleanup() {
        mainHandler.removeCallbacksAndMessages(null)
        val sid = boundSessionId
        val wasAttached = attachedToHost
        val gen = ++attachGeneration
        attachedToHost = false
        boundSessionId = 0
        videoWidth = 0
        videoHeight = 0
        if (sid != 0 && wasAttached) {
            host.detachSessionSurface(sid, this)
            if (attachGeneration != gen) {
                return
            }
        }
        if (holderCallbackRegistered) {
            surfaceView.holder.removeCallback(holderCallback)
            holderCallbackRegistered = false
        }
        activeHolder = null
    }

    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        mainHandler.removeCallbacksAndMessages(null)
        val sid = boundSessionId
        val wasAttached = attachedToHost
        val gen = ++attachGeneration
        attachedToHost = false
        if (sid != 0 && wasAttached) {
            host.detachSessionSurface(sid, this)
            if (attachGeneration != gen) {
                return
            }
        }
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        ensureHolderCallbackRegistered()
        val sid = boundSessionId
        if (sid != 0 && !attachedToHost) {
            attachToHost(sid, fitMode)
        }
    }

    override fun setPadding(left: Int, top: Int, right: Int, bottom: Int) {
        super.setPadding(left, top, right, bottom)
        relayoutSurfaceIfSized()
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        val containerW = (right - left).coerceAtLeast(0)
        val containerH = (bottom - top).coerceAtLeast(0)
        layoutSurface(containerW, containerH)
    }

    private fun relayoutSurfaceIfSized() {
        val w = width
        val h = height
        if (w > 0 && h > 0) {
            layoutSurface(w, h)
        }
        requestLayout()
        invalidate()
    }

    private fun layoutSurface(containerW: Int, containerH: Int) {
        val padL = paddingLeft.coerceAtLeast(0)
        val padT = paddingTop.coerceAtLeast(0)
        val padR = paddingRight.coerceAtLeast(0)
        val padB = paddingBottom.coerceAtLeast(0)
        val availW = (containerW - padL - padR).coerceAtLeast(0)
        val availH = (containerH - padT - padB).coerceAtLeast(0)
        if (availW == 0 || availH == 0) {
            surfaceView.layout(padL, padT, padL, padT)
            return
        }
        val (targetW, targetH) = computeSurfaceSize(availW, availH, videoWidth, videoHeight, fitMode)
        val dx = padL + (availW - targetW) / 2
        val dy = padT + (availH - targetH) / 2
        surfaceView.measure(
            MeasureSpec.makeMeasureSpec(targetW, MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(targetH, MeasureSpec.EXACTLY),
        )
        surfaceView.layout(dx, dy, dx + targetW, dy + targetH)
    }

    companion object {
        /**
         * Computes target [SurfaceView] `(width, height)` bounded strictly within
         * `(containerW, containerH)` for [fitMode].
         *
         * `COVER` fills `(containerW, containerH)` rather than overflowing because Android's
         * `SurfaceView` hardware layer is NOT clipped by `ViewGroup.clipChildren`; cropping is
         * performed natively by `MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT_WITH_CROPPING`.
         */
        fun computeSurfaceSize(
            containerW: Int,
            containerH: Int,
            videoW: Int,
            videoH: Int,
            fitMode: Int,
        ): Pair<Int, Int> = SurfaceSizing.computeSurfaceSize(containerW, containerH, videoW, videoH, fitMode)
    }
}

/**
 * Android Views [NvAndroidNativeViewComponent] realizing `nv.video_player` ([VideoPlayer.KEY]).
 *
 * Mounts a [VideoPlayerContainerView] containing a [SurfaceView], binds the host's `session_id`
 * when non-zero, or manages a bootstrap session when `session_id == 0` and `initial_src` is a
 * valid safe URI (closing only the bootstrap session on rebind/unmount/clear, never host-owned
 * sessions).
 */
class VideoComponent(
    private val host: AndroidVideoHost,
) : NvAndroidNativeViewComponent {

    private class NodeState(
        val nodeId: Int,
        val view: VideoPlayerContainerView,
        var bootstrapSessionId: Int = 0,
        var bootstrapUri: String = "",
    )

    private val nodes = HashMap<Int, NodeState>()

    override fun tableKey(): Key64 = VideoPlayer.KEY

    override fun mount(
        context: Context,
        nodeId: Int,
        subtag: Int,
        scene: SceneReader,
        table: TableReader,
        host: FrameHost,
        density: Float,
    ): View {
        val view = VideoPlayerContainerView(context, this.host)
        val state = NodeState(nodeId = nodeId, view = view)
        val prev = nodes.put(nodeId, state)
        if (prev != null) releaseNode(prev)
        applyRow(state, scene, table)
        return view
    }

    override fun sync(
        view: View,
        nodeId: Int,
        scene: SceneReader,
        table: TableReader,
        host: FrameHost,
        density: Float,
        full: Boolean,
    ) {
        val state = nodes[nodeId] ?: return
        if (state.view !== view) return
        applyRow(state, scene, table)
    }

    override fun unmount(view: View, nodeId: Int) {
        val state = nodes[nodeId] ?: return
        if (state.view !== view) return
        nodes.remove(nodeId)
        releaseNode(state)
    }

    override fun clear() {
        val live = ArrayList(nodes.values)
        nodes.clear()
        for (state in live) {
            releaseNode(state)
        }
    }

    /** Number of mounted video player views (for diagnostics and tests). */
    fun liveViews(): Int = nodes.size

    private fun applyRow(state: NodeState, scene: SceneReader, table: TableReader) {
        val row = rowOf(scene, table, state.nodeId)
        if (row < 0) {
            closeBootstrapIfAny(state)
            state.view.bind(0, VideoResizeMode.CONTAIN, true, "")
            return
        }
        val sessionId = table.u32(row, VideoPlayer.SESSION_ID)
        val fit = table.u32(row, VideoPlayer.FIT)
        val controls = table.bool(row, VideoPlayer.CONTROLS)
        val posterUri = scene.text(table, row, VideoPlayer.POSTER_URI) ?: ""
        val initialSrc = scene.text(table, row, VideoPlayer.INITIAL_SRC) ?: ""

        if (sessionId != 0) {
            closeBootstrapIfAny(state)
            state.view.bind(sessionId, fit, controls, posterUri)
            return
        }

        // Unmanaged SSR bootstrap path (`session_id == 0` with valid safe `initial_src`).
        val validatedUri = if (initialSrc.isEmpty()) {
            null
        } else {
            runCatching { UriPolicy.validateMediaUri(initialSrc) }.getOrNull()
        }
        if (validatedUri == null) {
            closeBootstrapIfAny(state)
            state.view.bind(0, fit, controls, posterUri)
            return
        }

        if (state.bootstrapSessionId != 0) {
            if (state.bootstrapUri != validatedUri) {
                val updated = try {
                    host.setSource(0L, state.bootstrapSessionId, validatedUri)
                    true
                } catch (e: WireCodec.DirectException) {
                    if (e.statusCode() == WireCodec.ModStatus.NOT_FOUND.code) {
                        state.bootstrapSessionId = 0
                        state.bootstrapUri = ""
                        false
                    } else {
                        true
                    }
                }
                if (updated) {
                    state.bootstrapUri = validatedUri
                    state.view.bind(state.bootstrapSessionId, fit, controls, posterUri)
                    return
                }
            } else {
                state.view.bind(state.bootstrapSessionId, fit, controls, posterUri)
                return
            }
        }

        val createdSid = runCatching {
            host.createSession(
                0L,
                VideoPlayerConfig(
                    sourceUri = validatedUri,
                    autoplay = false,
                    muted = false,
                    looping = false,
                    allowBackgroundAudio = false,
                    volume = 1.0f,
                    playbackRate = 1.0f,
                    progressIntervalMs = 0,
                ),
            )
        }.getOrNull()
        if (createdSid != null && createdSid != 0) {
            state.bootstrapSessionId = createdSid
            state.bootstrapUri = validatedUri
            state.view.bind(createdSid, fit, controls, posterUri)
        } else {
            state.view.bind(0, fit, controls, posterUri)
        }
    }

    private fun closeBootstrapIfAny(state: NodeState) {
        val bootSid = state.bootstrapSessionId
        if (bootSid != 0) {
            if (state.view.boundSessionId == bootSid) {
                state.view.bind(0, state.view.fitMode, state.view.controlsEnabled, state.view.posterUri)
            }
            runCatching { host.closeSession(0L, bootSid) }
            state.bootstrapSessionId = 0
            state.bootstrapUri = ""
        }
    }

    private fun releaseNode(state: NodeState) {
        state.view.detachAndCleanup()
        val bootSid = state.bootstrapSessionId
        if (bootSid != 0) {
            runCatching { host.closeSession(0L, bootSid) }
            state.bootstrapSessionId = 0
            state.bootstrapUri = ""
        }
    }

    private fun rowOf(scene: SceneReader, table: TableReader, nodeId: Int): Int {
        val index = scene.resolve(nodeId)
        return if (index <= 0) -1 else scene.rowOf(table, index)
    }
}
