package io.github.nativeview.video.flutter

import android.content.Context
import android.view.Gravity
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.widget.FrameLayout
import io.flutter.plugin.common.StandardMessageCodec
import io.flutter.plugin.platform.PlatformView
import io.flutter.plugin.platform.PlatformViewFactory
import io.github.nativeview.mediafit.MediaFitPlacement
import io.github.nativeview.video.SurfaceSizing
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode

/**
 * Flutter [PlatformView] hosting a clipped [SurfaceView] whose bounds and framing are computed
 * via single-source [SurfaceSizing.computeFramedLayout] while forwarding [SurfaceHolder.Callback]
 * events to [NvVideoFlutterPlugin].
 */
internal class VideoPlatformView(
    context: Context,
    val sessionId: Int,
    initialFit: Int,
    initialControls: Boolean,
    initialPosterUri: String,
    initialSampling: Int,
    private val plugin: NvVideoFlutterPlugin,
    initialPositionX: Float = 0.5f,
    initialPositionY: Float = 0.5f,
    initialViewX: Float = 0f,
    initialViewY: Float = 0f,
    initialViewW: Float = 1f,
    initialViewH: Float = 1f,
    initialPip: Boolean = false,
    initialPipRequestGen: Int = 0,
) : PlatformView {

    val surfaceView: SurfaceView = SurfaceView(context)
    private val clipContainer: FrameLayout = FrameLayout(context).apply {
        clipChildren = true
        clipToPadding = true
    }
    var fitMode: Int = normalizeFit(initialFit)
        private set
    var positionX: Float = initialPositionX
        private set
    var positionY: Float = initialPositionY
        private set
    var viewX: Float = initialViewX
        private set
    var viewY: Float = initialViewY
        private set
    var viewW: Float = initialViewW
        private set
    var viewH: Float = initialViewH
        private set
    var controlsEnabled: Boolean = initialControls
        private set
    var pipEnabled: Boolean = initialPip
        private set
    var pipRequestGen: Int = initialPipRequestGen
        private set
    var posterUri: String = initialPosterUri
        private set
    var sampling: Int = initialSampling
        private set
    var videoWidth: Int = 0
        private set
    var videoHeight: Int = 0
        private set
    var activeHolder: SurfaceHolder? = null
        private set
    private var disposed: Boolean = false

    val container: FrameLayout = object : FrameLayout(context) {
        override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
            layoutVideoSurface((right - left).coerceAtLeast(0), (bottom - top).coerceAtLeast(0))
        }
    }

    private val holderCallback = object : SurfaceHolder.Callback {
        override fun surfaceCreated(holder: SurfaceHolder) {
            if (disposed) return
            activeHolder = holder
            plugin.onPlatformSurfaceChanged(sessionId, this@VideoPlatformView, holder)
        }

        override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
            if (disposed) return
            activeHolder = holder
        }

        override fun surfaceDestroyed(holder: SurfaceHolder) {
            if (activeHolder === holder) activeHolder = null
            plugin.onPlatformSurfaceChanged(sessionId, this@VideoPlatformView, null)
        }
    }

    init {
        container.clipChildren = true
        container.clipToPadding = true
        clipContainer.addView(
            surfaceView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT,
                Gravity.TOP or Gravity.START,
            ),
        )
        container.addView(
            clipContainer,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT,
                Gravity.TOP or Gravity.START,
            ),
        )
        surfaceView.holder.addCallback(holderCallback)
        plugin.registerPlatformView(sessionId, this)
    }

    override fun getView(): View = container

    fun currentFraming(): MediaFitPlacement.Framing = MediaFitPlacement.Framing(
        SurfaceSizing.videoFitToImageFit(fitMode),
        positionX, positionY, viewX, viewY, viewW, viewH,
    )

    fun updateFit(mode: Int) {
        val next = normalizeFit(mode)
        if (fitMode == next) return
        fitMode = next
        relayoutSurface()
    }

    fun updateVideoSize(width: Int, height: Int) {
        val w = width.coerceAtLeast(0)
        val h = height.coerceAtLeast(0)
        if (videoWidth == w && videoHeight == h) return
        videoWidth = w
        videoHeight = h
        relayoutSurface()
    }

    fun updatePresentation(
        controls: Boolean,
        poster: String,
        samplingValue: Int,
        posX: Float = positionX,
        posY: Float = positionY,
        vx: Float = viewX,
        vy: Float = viewY,
        vw: Float = viewW,
        vh: Float = viewH,
        pip: Boolean = pipEnabled,
    ) {
        val framingChanged = positionX != posX || positionY != posY ||
            viewX != vx || viewY != vy || viewW != vw || viewH != vh
        controlsEnabled = controls
        posterUri = poster
        sampling = samplingValue
        positionX = posX
        positionY = posY
        viewX = vx
        viewY = vy
        viewW = vw
        viewH = vh
        pipEnabled = pip
        if (framingChanged) relayoutSurface()
    }

    override fun dispose() {
        if (disposed) return
        disposed = true
        surfaceView.holder.removeCallback(holderCallback)
        activeHolder = null
        plugin.unregisterPlatformView(sessionId, this)
    }

    private fun relayoutSurface() {
        val w = container.width
        val h = container.height
        if (w > 0 && h > 0) {
            layoutVideoSurface(w, h)
        }
        container.requestLayout()
        container.invalidate()
    }

    private fun layoutVideoSurface(containerW: Int, containerH: Int) {
        val padL = container.paddingLeft.coerceAtLeast(0)
        val padT = container.paddingTop.coerceAtLeast(0)
        val padR = container.paddingRight.coerceAtLeast(0)
        val padB = container.paddingBottom.coerceAtLeast(0)
        val availW = (containerW - padL - padR).coerceAtLeast(0)
        val availH = (containerH - padT - padB).coerceAtLeast(0)
        if (availW == 0 || availH == 0) {
            clipContainer.layout(padL, padT, padL, padT)
            surfaceView.layout(0, 0, 0, 0)
            return
        }
        val layout = SurfaceSizing.computeFramedLayout(
            availW, availH, videoWidth, videoHeight, currentFraming(),
        )
        if (layout.empty) {
            clipContainer.layout(padL, padT, padL, padT)
            surfaceView.layout(0, 0, 0, 0)
            return
        }
        val cx = padL + layout.clipLeft
        val cy = padT + layout.clipTop
        clipContainer.measure(
            View.MeasureSpec.makeMeasureSpec(layout.clipWidth, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(layout.clipHeight, View.MeasureSpec.EXACTLY),
        )
        clipContainer.layout(cx, cy, cx + layout.clipWidth, cy + layout.clipHeight)
        val ix = layout.imageLeft - layout.clipLeft
        val iy = layout.imageTop - layout.clipTop
        surfaceView.measure(
            View.MeasureSpec.makeMeasureSpec(layout.imageWidth, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(layout.imageHeight, View.MeasureSpec.EXACTLY),
        )
        surfaceView.layout(ix, iy, ix + layout.imageWidth, iy + layout.imageHeight)
    }

    private fun normalizeFit(raw: Int): Int = when (raw) {
        VideoResizeMode.CONTAIN,
        VideoResizeMode.COVER,
        VideoResizeMode.FILL,
        VideoResizeMode.NONE,
        VideoResizeMode.SCALE_DOWN,
        -> raw
        else -> VideoResizeMode.CONTAIN
    }
}

/** [PlatformViewFactory] registered under `io.github.nativeview.video/platform_view`. */
internal class VideoPlatformViewFactory(
    private val plugin: NvVideoFlutterPlugin,
) : PlatformViewFactory(StandardMessageCodec.INSTANCE) {

    @Suppress("UNCHECKED_CAST")
    override fun create(context: Context, viewId: Int, args: Any?): PlatformView {
        val params = args as? Map<String, Any?> ?: emptyMap()
        val sessionId = (params["sessionId"] as? Number)?.toInt() ?: 0
        val fit = (params["fit"] as? Number)?.toInt() ?: VideoResizeMode.CONTAIN
        val controls = (params["controls"] as? Boolean) ?: true
        val posterUri = (params["posterUri"] as? String) ?: ""
        val sampling = (params["sampling"] as? Number)?.toInt() ?: 0
        val posX = (params["positionX"] as? Number)?.toFloat() ?: 0.5f
        val posY = (params["positionY"] as? Number)?.toFloat() ?: 0.5f
        val vx = (params["viewX"] as? Number)?.toFloat() ?: 0f
        val vy = (params["viewY"] as? Number)?.toFloat() ?: 0f
        val vw = (params["viewW"] as? Number)?.toFloat() ?: 1f
        val vh = (params["viewH"] as? Number)?.toFloat() ?: 1f
        val pip = (params["pip"] as? Boolean) ?: false
        val pipGen = (params["pipRequestGen"] as? Number)?.toInt() ?: 0
        return VideoPlatformView(
            context, sessionId, fit, controls, posterUri, sampling, plugin,
            posX, posY, vx, vy, vw, vh, pip, pipGen,
        )
    }
}
