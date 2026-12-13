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

    private val bootstrap = BootstrapSession(host)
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

    /** Both Android Views and Compose present the same captured row and own only bootstrap playback. */
    fun present(spec: VideoPlayerSpec?) {
        if (spec == null) return bind(0)
        val sessionId = if (spec.sessionId != 0) spec.sessionId else bootstrap.resolve(spec.initialSrc)
        bind(sessionId, spec.fit, spec.controls, spec.posterUri)
    }

    fun bind(
        sessionId: Int,
        fit: Int = VideoResizeMode.CONTAIN,
        controls: Boolean = true,
        poster: String = "",
    ) {
        if (sessionId != bootstrap.id) bootstrap.close()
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
        bootstrap.close()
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
        attachGeneration++
        attachedToHost = false
        if (sid != 0 && wasAttached) {
            host.detachSessionSurface(sid, this)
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

/** Android Views renderer for the same video player rows presented by Compose. */
class NvVideoAndroidComponent(
    private val host: AndroidVideoHost,
) : NvAndroidNativeViewComponent {
    private val views = HashMap<Int, VideoPlayerContainerView>()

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
        views.put(nodeId, view)?.detachAndCleanup()
        view.present(VideoPlayerSpec.capture(scene, table, scene.resolve(nodeId)))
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
        val current = views[nodeId] ?: return
        if (current === view) current.present(VideoPlayerSpec.capture(scene, table, scene.resolve(nodeId)))
    }

    override fun unmount(view: View, nodeId: Int) {
        if (views[nodeId] === view) views.remove(nodeId)?.detachAndCleanup()
    }

    override fun clear() {
        val live = views.values.toList()
        views.clear()
        for (view in live) view.detachAndCleanup()
    }

    fun liveViews(): Int = views.size
}
