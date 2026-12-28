package io.github.nativeview.video

import android.app.Activity
import android.app.PictureInPictureParams
import android.content.Context
import android.content.ContextWrapper
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Rational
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
import io.github.nativeview.mediafit.MediaFitPlacement
import io.github.nativeview.mediafit.generated.NvMediaFitValues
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

    var framing: MediaFitPlacement.Framing = MediaFitPlacement.Framing.of(NvMediaFitValues.ImageFit.CONTAIN)
        private set

    var controlsEnabled: Boolean = true
        private set

    var pipEnabled: Boolean = false
        private set

    /** Authoritative PiP state callback (`active`, `rejected`, `requestGen`). */
    var onPipChanged: ((active: Boolean, rejected: Boolean, requestGen: Int) -> Unit)? = null

    var posterUri: String = ""
        private set

    var videoWidth: Int = 0
        private set

    var videoHeight: Int = 0
        private set

    private val bootstrap = BootstrapSession(host)
    internal val clipContainer = FrameLayout(context).apply {
        clipChildren = true
        clipToPadding = true
    }
    private var activeHolder: SurfaceHolder? = null
    private var attachedToHost: Boolean = false
    private var attachingSessionId: Int = 0
    private var attachGeneration: Long = 0L
    private var holderCallbackRegistered: Boolean = false
    private var destroyingSurface: Boolean = false
    private var pipRequested: Boolean = false
    private var lastHandledPipGen: Int = 0
    private var pipListenerActivity: Activity? = null
    private var pipListenerProxy: Any? = null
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
        clipContainer.addView(
            surfaceView,
            LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT, Gravity.TOP or Gravity.START),
        )
        addView(
            clipContainer,
            LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT, Gravity.TOP or Gravity.START),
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
        bind(sessionId, spec.fit, spec.controls, spec.posterUri, spec.toMediaFitFraming(), spec.pip, spec.pipRequestGen)
    }

    fun bind(
        sessionId: Int,
        fit: Int = VideoResizeMode.CONTAIN,
        controls: Boolean = true,
        poster: String = "",
        nextFraming: MediaFitPlacement.Framing? = null,
        pip: Boolean = false,
        pipRequestGen: Int = 0,
    ) {
        if (sessionId != bootstrap.id) bootstrap.close()
        ensureHolderCallbackRegistered()
        val normalizedFit = when (fit) {
            VideoResizeMode.CONTAIN,
            VideoResizeMode.COVER,
            VideoResizeMode.FILL,
            VideoResizeMode.NONE,
            VideoResizeMode.SCALE_DOWN,
            -> fit
            else -> VideoResizeMode.CONTAIN
        }
        val resolvedFraming = nextFraming ?: MediaFitPlacement.Framing.of(SurfaceSizing.videoFitToImageFit(normalizedFit))
        val effectivePlayerFit = if (resolvedFraming.isPlain) normalizedFit else VideoResizeMode.FILL
        val fitChanged = fitMode != normalizedFit || framing != resolvedFraming
        fitMode = normalizedFit
        framing = resolvedFraming
        controlsEnabled = controls
        posterUri = poster

        if (boundSessionId != sessionId) {
            mainHandler.removeCallbacksAndMessages(null)
            val prevSid = boundSessionId
            val wasAttached = attachedToHost
            val gen = ++attachGeneration
            attachedToHost = false
            if (prevSid != 0) retirePipOwnership(prevSid)
            boundSessionId = sessionId
            if (prevSid != 0 && wasAttached) {
                host.detachSessionSurface(prevSid, this)
                if (attachGeneration != gen) return
            }
            if (sessionId != 0) {
                val dims = host.videoDimensionsOf(sessionId)
                videoWidth = dims?.first ?: 0; videoHeight = dims?.second ?: 0
                attachToHost(sessionId, effectivePlayerFit)
            } else { videoWidth = 0; videoHeight = 0 }
            relayoutSurfaceIfSized()
        } else if (sessionId != 0 && !attachedToHost) {
            attachToHost(sessionId, effectivePlayerFit)
            if (fitChanged) relayoutSurfaceIfSized()
        } else if (fitChanged) {
            if (sessionId != 0) host.updateSessionFitMode(sessionId, effectivePlayerFit)
            relayoutSurfaceIfSized()
        }
        if (pipRequested != pip || (pipRequestGen != 0 && pipRequestGen != lastHandledPipGen)) {
            syncPipState(pip, pipRequestGen)
        }
    }

    private fun effectivePlayerFit(): Int =
        if (framing.isPlain) fitMode else VideoResizeMode.FILL

    private fun ownsActivePip(owner: ActivityPipOwner, sid: Int): Boolean =
        sid != 0 && owner.activeView?.get() === this && owner.activeSessionId == sid

    private fun ownsPendingPip(owner: ActivityPipOwner, sid: Int): Boolean =
        sid != 0 && owner.pendingView?.get() === this && owner.pendingSessionId == sid

    private fun retirePipOwnership(sessionId: Int) {
        findActivity()?.let { act ->
            activityPipOwners[act]?.let { o ->
                if (ownsActivePip(o, sessionId)) { o.activeSessionId = 0; o.activeView = null }
                if (ownsPendingPip(o, sessionId)) { o.pendingSessionId = 0; o.pendingRequestGen = 0; o.pendingView = null }
            }
        }
        pipEnabled = false; pipRequested = false; lastHandledPipGen = 0
    }

    /** Notifies the view of Activity-driven Picture-in-Picture entry/exit transitions. */
    fun notifyPictureInPictureModeChanged(isInPip: Boolean) {
        val act = findActivity() ?: return
        val owner = activityPipOwners.getOrPut(act) { ActivityPipOwner() }
        val sid = boundSessionId
        if (sid == 0) return
        val matchesPending = ownsPendingPip(owner, sid)
        val matchesActive = ownsActivePip(owner, sid)
        if (isInPip) {
            if (!matchesPending && !matchesActive) return
            val gen = if (matchesPending) owner.pendingRequestGen else 0
            owner.activeSessionId = sid; owner.activeView = java.lang.ref.WeakReference(this)
            owner.pendingSessionId = 0; owner.pendingRequestGen = 0; owner.pendingView = null
            if (!pipEnabled || gen != 0) {
                pipEnabled = true; pipRequested = true
                dispatchPipEvent(true, rejected = false, requestGen = gen)
            }
        } else {
            if (!matchesActive && !matchesPending && !pipEnabled) return
            if (matchesActive) { owner.activeSessionId = 0; owner.activeView = null }
            val pendingGen = if (matchesPending) {
                val g = owner.pendingRequestGen
                owner.pendingSessionId = 0; owner.pendingRequestGen = 0; owner.pendingView = null
                g
            } else 0
            pipEnabled = false; pipRequested = false
            dispatchPipEvent(false, rejected = pendingGen != 0, requestGen = pendingGen)
        }
    }

    private fun dispatchPipEvent(active: Boolean, rejected: Boolean, requestGen: Int) {
        val sid = boundSessionId
        if (sid != 0) host.notifyPipChanged(sid, active, rejected, requestGen)
        onPipChanged?.invoke(active, rejected, requestGen)
    }

    private fun registerActivityPipListener() {
        val act = findActivity() ?: return
        if (pipListenerActivity === act && pipListenerProxy != null) return
        unregisterActivityPipListener()
        try {
            val consumerCls = Class.forName("androidx.core.util.Consumer")
            val addMethod = act.javaClass.getMethod("addOnPictureInPictureModeChangedListener", consumerCls)
            val proxy = java.lang.reflect.Proxy.newProxyInstance(
                consumerCls.classLoader,
                arrayOf(consumerCls),
            ) { p, method, args ->
                when (method.name) {
                    "equals" -> return@newProxyInstance (args?.firstOrNull() === p)
                    "hashCode" -> return@newProxyInstance System.identityHashCode(p)
                    "toString" -> return@newProxyInstance "NvVideoPipConsumer@${System.identityHashCode(p)}"
                    "accept" -> if (args != null && args.isNotEmpty()) {
                        val info = args[0]
                        val isInPip = info?.javaClass?.getMethod("isInPictureInPictureMode")?.invoke(info) as? Boolean
                        if (isInPip != null) notifyPictureInPictureModeChanged(isInPip)
                    }
                }
                null
            }
            addMethod.invoke(act, proxy)
            pipListenerActivity = act
            pipListenerProxy = proxy
        } catch (_: Throwable) {
            // Host Activity does not implement androidx OnPictureInPictureModeChangedProvider.
        }
    }

    private fun unregisterActivityPipListener() {
        val act = pipListenerActivity
        val proxy = pipListenerProxy
        pipListenerActivity = null
        pipListenerProxy = null
        if (act == null || proxy == null) return
        try {
            val consumerCls = Class.forName("androidx.core.util.Consumer")
            val remMethod = act.javaClass.getMethod("removeOnPictureInPictureModeChangedListener", consumerCls)
            remMethod.invoke(act, proxy)
        } catch (_: Throwable) {}
    }

    private fun findActivity(): Activity? {
        var cur: Context? = context
        while (cur is ContextWrapper) {
            if (cur is Activity) return cur
            cur = cur.baseContext
        }
        return cur as? Activity
    }

    private fun syncPipState(requested: Boolean, requestGen: Int) {
        val prev = pipEnabled
        pipRequested = requested
        lastHandledPipGen = requestGen
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O ||
            context.packageManager?.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE) != true
        ) {
            pipEnabled = false; pipRequested = false
            if (requested) dispatchPipEvent(false, rejected = true, requestGen = requestGen)
            else if (prev) dispatchPipEvent(false, rejected = false, requestGen = requestGen)
            return
        }
        val activity = findActivity()
        if (activity == null) {
            pipEnabled = false; pipRequested = false
            if (requested) dispatchPipEvent(false, rejected = true, requestGen = requestGen)
            else if (prev) dispatchPipEvent(false, rejected = false, requestGen = requestGen)
            return
        }
        registerActivityPipListener()
        val owner = activityPipOwners.getOrPut(activity) { ActivityPipOwner() }
        val sid = boundSessionId
        val activeBefore = activity.isInPictureInPictureMode
        val weOwnActive = activeBefore && ownsActivePip(owner, sid)
        val otherOwnsActive = activeBefore && !weOwnActive && (owner.activeView?.get() != null || owner.activeSessionId != 0)
        val otherPending = (owner.pendingView?.get() != null || owner.pendingSessionId != 0) && !ownsPendingPip(owner, sid)
        if (!requested) {
            pipEnabled = weOwnActive
            if (weOwnActive) {
                // Android exposes no programmatic exit-PiP API; report exit request as rejected.
                pipRequested = true
                dispatchPipEvent(true, rejected = true, requestGen = requestGen)
            } else if (prev) {
                dispatchPipEvent(false, rejected = false, requestGen = requestGen)
            }
            return
        }
        if (otherOwnsActive || otherPending) {
            pipEnabled = false; pipRequested = false
            dispatchPipEvent(false, rejected = true, requestGen = requestGen)
            return
        }
        if (weOwnActive) {
            pipEnabled = true
            if (!prev || requestGen != 0) dispatchPipEvent(true, rejected = false, requestGen = requestGen)
            return
        }
        var entered = false
        val builder = PictureInPictureParams.Builder()
        if (videoWidth > 0 && videoHeight > 0) {
            val ratio = (videoWidth.toFloat() / videoHeight.toFloat()).coerceIn(1f / 2.39f, 2.39f)
            builder.setAspectRatio(Rational((ratio * 1000f).toInt(), 1000))
        }
        try {
            entered = activity.enterPictureInPictureMode(builder.build())
        } catch (_: Throwable) {
            entered = false
        }
        if (!entered && !activity.isInPictureInPictureMode) {
            pipEnabled = false; pipRequested = false
            dispatchPipEvent(false, rejected = true, requestGen = requestGen)
            return
        }
        if (activity.isInPictureInPictureMode) {
            owner.activeSessionId = sid; owner.activeView = java.lang.ref.WeakReference(this)
            owner.pendingSessionId = 0; owner.pendingRequestGen = 0; owner.pendingView = null
            pipEnabled = true
            dispatchPipEvent(true, rejected = false, requestGen = requestGen)
        } else {
            // Retain pending ownership until Activity delivers async PiP transition.
            owner.pendingSessionId = sid
            owner.pendingRequestGen = requestGen
            owner.pendingView = java.lang.ref.WeakReference(this)
        }
    }

    fun detachAndCleanup() {
        val sid = boundSessionId
        if (sid != 0) retirePipOwnership(sid)
        unregisterActivityPipListener()
        bootstrap.close()
        mainHandler.removeCallbacksAndMessages(null)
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
        unregisterActivityPipListener()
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
        registerActivityPipListener()
        ensureHolderCallbackRegistered()
        val sid = boundSessionId
        if (sid != 0 && !attachedToHost) {
            attachToHost(sid, effectivePlayerFit())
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
            clipContainer.layout(padL, padT, padL, padT)
            surfaceView.layout(0, 0, 0, 0)
            return
        }
        val layout = SurfaceSizing.computeFramedLayout(availW, availH, videoWidth, videoHeight, framing)
        if (layout.empty) {
            clipContainer.layout(padL, padT, padL, padT)
            surfaceView.layout(0, 0, 0, 0)
            return
        }
        val cx = padL + layout.clipLeft
        val cy = padT + layout.clipTop
        clipContainer.measure(
            MeasureSpec.makeMeasureSpec(layout.clipWidth, MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(layout.clipHeight, MeasureSpec.EXACTLY),
        )
        clipContainer.layout(cx, cy, cx + layout.clipWidth, cy + layout.clipHeight)
        val ix = layout.imageLeft - layout.clipLeft
        val iy = layout.imageTop - layout.clipTop
        surfaceView.measure(
            MeasureSpec.makeMeasureSpec(layout.imageWidth, MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(layout.imageHeight, MeasureSpec.EXACTLY),
        )
        surfaceView.layout(ix, iy, ix + layout.imageWidth, iy + layout.imageHeight)
    }

    companion object {
        private class ActivityPipOwner {
            var activeSessionId: Int = 0
            var activeView: java.lang.ref.WeakReference<VideoPlayerContainerView>? = null
            var pendingSessionId: Int = 0
            var pendingRequestGen: Int = 0
            var pendingView: java.lang.ref.WeakReference<VideoPlayerContainerView>? = null
        }

        private val activityPipOwners = java.util.WeakHashMap<Activity, ActivityPipOwner>()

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
