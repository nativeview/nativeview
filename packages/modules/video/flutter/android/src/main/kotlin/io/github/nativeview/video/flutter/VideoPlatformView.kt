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
import io.github.nativeview.video.SurfaceSizing
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode

/**
 * Flutter [PlatformView] hosting a [SurfaceView] whose bounds are computed via single-source
 * [SurfaceSizing.computeSurfaceSize] while forwarding [SurfaceHolder.Callback] events
 * to [NvVideoFlutterPlugin].
 *
 * Presentation metadata (`controlsEnabled`, `posterUri`, `sampling`) is recorded on the view for
 * synchronization while transport controls and poster chrome are rendered by the Flutter/NV
 * overlay UI layer.
 */
internal class VideoPlatformView(
    context: Context,
    val sessionId: Int,
    initialFit: Int,
    initialControls: Boolean,
    initialPosterUri: String,
    initialSampling: Int,
    private val plugin: NvVideoFlutterPlugin,
) : PlatformView {

    val surfaceView: SurfaceView = SurfaceView(context)
    var fitMode: Int = normalizeFit(initialFit)
        private set
    var controlsEnabled: Boolean = initialControls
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
        container.addView(
            surfaceView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT,
                Gravity.CENTER,
            ),
        )
        surfaceView.holder.addCallback(holderCallback)
        plugin.registerPlatformView(sessionId, this)
    }

    override fun getView(): View = container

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

    fun updatePresentation(controls: Boolean, poster: String, samplingValue: Int) {
        controlsEnabled = controls
        posterUri = poster
        sampling = samplingValue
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
            surfaceView.layout(padL, padT, padL, padT)
            return
        }
        val (targetW, targetH) = SurfaceSizing.computeSurfaceSize(
            availW,
            availH,
            videoWidth,
            videoHeight,
            fitMode,
        )
        val dx = padL + (availW - targetW) / 2
        val dy = padT + (availH - targetH) / 2
        surfaceView.measure(
            View.MeasureSpec.makeMeasureSpec(targetW, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(targetH, View.MeasureSpec.EXACTLY),
        )
        surfaceView.layout(dx, dy, dx + targetW, dy + targetH)
    }

    private fun normalizeFit(raw: Int): Int = when (raw) {
        VideoResizeMode.CONTAIN, VideoResizeMode.COVER, VideoResizeMode.FILL -> raw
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
        return VideoPlatformView(context, sessionId, fit, controls, posterUri, sampling, plugin)
    }
}
