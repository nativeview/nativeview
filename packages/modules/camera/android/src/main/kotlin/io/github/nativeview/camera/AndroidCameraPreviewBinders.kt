package io.github.nativeview.camera

import android.content.Context
import android.util.AttributeSet
import android.view.Surface
import android.widget.FrameLayout
import androidx.camera.compose.CameraXViewfinder
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceRequest
import androidx.camera.view.PreviewView
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.BiasAlignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntOffset
import kotlin.math.roundToInt
import io.github.nativeview.host.SceneReader
import io.github.nativeview.camera.generated.NvCameraTables
import io.github.nativeview.mediafit.MediaFitPlacement
import io.github.nativeview.mediafit.generated.NvMediaFitValues

/**
 * Decoded presentation row from `nv.camera.preview` (`NvCameraTables.CameraPreview`).
 *
 * Note: `sampling` is preserved from `NvMediaFitValues.ImageSampling`; Android `PreviewView` /
 * `CameraXViewfinder` compositing runs through SurfaceFlinger / HWC whose resampling filter is
 * hardware-managed (documented no-op on `PreviewView`).
 */
data class CameraPreviewSpec(
    val sessionId: Int = 0,
    val fit: Int = NvCameraTables.Values.CameraResizeMode.COVER,
    val mirror: Int = NvCameraTables.Values.CameraMirrorMode.AUTO,
    val orientationLock: Int = NvCameraTables.Values.CameraOrientationLock.AUTO,
    val sampling: Int = NvMediaFitValues.ImageSampling.AUTO,
    val positionX: Float = 0.5f,
    val positionY: Float = 0.5f,
    val viewX: Float = 0f,
    val viewY: Float = 0f,
    val viewW: Float = 1f,
    val viewH: Float = 1f,
) {
    fun toImageFit(): Int = when (fit) {
        NvCameraTables.Values.CameraResizeMode.CONTAIN -> NvMediaFitValues.ImageFit.CONTAIN
        NvCameraTables.Values.CameraResizeMode.FILL -> NvMediaFitValues.ImageFit.FILL
        NvCameraTables.Values.CameraResizeMode.NONE -> NvMediaFitValues.ImageFit.NONE
        NvCameraTables.Values.CameraResizeMode.SCALE_DOWN -> NvMediaFitValues.ImageFit.SCALE_DOWN
        else -> NvMediaFitValues.ImageFit.COVER
    }

    fun toMediaFitFraming(): MediaFitPlacement.Framing = MediaFitPlacement.Framing(
        toImageFit(), positionX, positionY, viewX, viewY, viewW, viewH,
    )

    fun toComposeContentScale(): ContentScale = when (fit) {
        NvCameraTables.Values.CameraResizeMode.CONTAIN -> ContentScale.Fit
        NvCameraTables.Values.CameraResizeMode.FILL -> ContentScale.FillBounds
        NvCameraTables.Values.CameraResizeMode.NONE -> ContentScale.None
        NvCameraTables.Values.CameraResizeMode.SCALE_DOWN -> ContentScale.Inside
        else -> ContentScale.Crop
    }

    fun toComposeAlignment(): Alignment {
        val px = if (positionX.isFinite()) positionX else 0.5f
        val py = if (positionY.isFinite()) positionY else 0.5f
        return BiasAlignment((px * 2f - 1f).coerceIn(-1f, 1f), (py * 2f - 1f).coerceIn(-1f, 1f))
    }

    fun toPreviewViewScaleType(): PreviewView.ScaleType = when (fit) {
        NvCameraTables.Values.CameraResizeMode.CONTAIN,
        NvCameraTables.Values.CameraResizeMode.SCALE_DOWN,
        -> when {
            positionX < 0.25f || positionY < 0.25f -> PreviewView.ScaleType.FIT_START
            positionX > 0.75f || positionY > 0.75f -> PreviewView.ScaleType.FIT_END
            else -> PreviewView.ScaleType.FIT_CENTER
        }
        else -> when {
            positionX < 0.25f || positionY < 0.25f -> PreviewView.ScaleType.FILL_START
            positionX > 0.75f || positionY > 0.75f -> PreviewView.ScaleType.FILL_END
            else -> PreviewView.ScaleType.FILL_CENTER
        }
    }

    companion object {
        /** Reads `CameraPreviewSpec` from a published `SceneReader` node (or `null` if absent). */
        fun fromScene(scene: SceneReader, nodeIndex: Int): CameraPreviewSpec? {
            val table = scene.findTable(NvCameraTables.CameraPreview.KEY) ?: return null
            val row = scene.rowOf(table, nodeIndex)
            if (row < 0) return null
            return CameraPreviewSpec(
                sessionId = table.u32(row, NvCameraTables.CameraPreview.SESSION_ID),
                fit = table.u32(row, NvCameraTables.CameraPreview.FIT),
                mirror = table.u32(row, NvCameraTables.CameraPreview.MIRROR),
                orientationLock = table.u32(row, NvCameraTables.CameraPreview.ORIENTATION_LOCK),
                sampling = table.u32(row, NvCameraTables.CameraPreview.SAMPLING),
                positionX = table.f32(row, NvCameraTables.CameraPreview.POSITION_X),
                positionY = table.f32(row, NvCameraTables.CameraPreview.POSITION_Y),
                viewX = table.f32(row, NvCameraTables.CameraPreview.VIEW_X),
                viewY = table.f32(row, NvCameraTables.CameraPreview.VIEW_Y),
                viewW = table.f32(row, NvCameraTables.CameraPreview.VIEW_W),
                viewH = table.f32(row, NvCameraTables.CameraPreview.VIEW_H),
            )
        }
    }
}

/**
 * Standalone Jetpack Compose camera preview taking typed props directly—no `NvSurfaceController`
 * or `SceneReader` required.
 */
@Composable
fun NvCameraPreview(
    host: AndroidCameraHost,
    sessionId: Int = 0,
    fit: Int = NvCameraTables.Values.CameraResizeMode.COVER,
    mirror: Int = NvCameraTables.Values.CameraMirrorMode.AUTO,
    orientationLock: Int = NvCameraTables.Values.CameraOrientationLock.AUTO,
    sampling: Int = NvMediaFitValues.ImageSampling.AUTO,
    positionX: Float = 0.5f,
    positionY: Float = 0.5f,
    viewX: Float = 0f,
    viewY: Float = 0f,
    viewW: Float = 1f,
    viewH: Float = 1f,
    modifier: Modifier = Modifier,
) {
    NvCameraComposePreview(
        host = host,
        spec = CameraPreviewSpec(
            sessionId = sessionId,
            fit = fit,
            mirror = mirror,
            orientationLock = orientationLock,
            sampling = sampling,
            positionX = positionX,
            positionY = positionY,
            viewX = viewX,
            viewY = viewY,
            viewW = viewW,
            viewH = viewH,
        ),
        modifier = modifier,
    )
}

/**
 * Opt-in Jetpack Compose camera preview binder using CameraX 1.5.3's [CameraXViewfinder].
 *
 * Lives strictly inside `packages/modules/camera/android/` so `packages/backends/compose` stays free of
 * CameraX dependencies (`[INV:module-and-host-boundaries]`).
 */
@Composable
fun NvCameraComposePreview(
    host: AndroidCameraHost,
    spec: CameraPreviewSpec,
    modifier: Modifier = Modifier,
) {
    var surfaceRequest by remember(spec.sessionId) { mutableStateOf<SurfaceRequest?>(null) }
    var transformInfo by remember(spec.sessionId) { mutableStateOf<SurfaceRequest.TransformationInfo?>(null) }

    DisposableEffect(host, spec.sessionId) {
        if (spec.sessionId > 0) {
            val provider = Preview.SurfaceProvider { req ->
                req.setTransformationInfoListener(Runnable::run) { info -> transformInfo = info }
                surfaceRequest = req
            }
            host.setPreviewSurfaceProvider(spec.sessionId, provider)
        }
        onDispose {
            if (spec.sessionId > 0) {
                host.setPreviewSurfaceProvider(spec.sessionId, null)
            }
            transformInfo = null
            surfaceRequest = null
        }
    }

    BoxWithConstraints(modifier = modifier.clipToBounds()) {
        val req = surfaceRequest
        if (req != null) {
            val framing = spec.toMediaFitFraming()
            val density = LocalDensity.current
            val boxW = constraints.maxWidth.toFloat()
            val boxH = constraints.maxHeight.toFloat()
            val info = transformInfo
            val rawW = if (info != null && !info.cropRect.isEmpty) info.cropRect.width() else req.resolution.width
            val rawH = if (info != null && !info.cropRect.isEmpty) info.cropRect.height() else req.resolution.height
            val rotDeg = info?.rotationDegrees ?: req.camera.cameraInfo.sensorRotationDegrees
            val quarterTurn = ((rotDeg % 180) + 180) % 180 != 0
            val natW = (if (quarterTurn) rawH else rawW).toFloat()
            val natH = (if (quarterTurn) rawW else rawH).toFloat()
            val plainBuiltin = framing.isPlain &&
                (framing.fit == NvMediaFitValues.ImageFit.COVER ||
                    framing.fit == NvMediaFitValues.ImageFit.CONTAIN ||
                    framing.fit == NvMediaFitValues.ImageFit.FILL)
            if (!plainBuiltin && boxW > 0f && boxH > 0f && natW > 0f && natH > 0f) {
                val placed = MediaFitPlacement.compute(0f, 0f, boxW, boxH, natW, natH, framing)
                if (placed != null) {
                    val clipW = with(density) { placed.dstW.toDp() }
                    val clipH = with(density) { placed.dstH.toDp() }
                    val imgW = with(density) { placed.imageW.toDp() }
                    val imgH = with(density) { placed.imageH.toDp() }
                    Box(
                        modifier = Modifier
                            .offset { IntOffset(placed.dstX.roundToInt(), placed.dstY.roundToInt()) }
                            .requiredSize(clipW, clipH)
                            .clipToBounds(),
                    ) {
                        CameraXViewfinder(
                            surfaceRequest = req,
                            modifier = Modifier
                                .offset {
                                    IntOffset(
                                        (placed.imageX - placed.dstX).roundToInt(),
                                        (placed.imageY - placed.dstY).roundToInt(),
                                    )
                                }
                                .requiredSize(imgW, imgH),
                            alignment = Alignment.TopStart,
                            contentScale = ContentScale.FillBounds,
                        )
                    }
                }
            } else {
                CameraXViewfinder(
                    surfaceRequest = req,
                    modifier = Modifier.fillMaxSize(),
                    alignment = spec.toComposeAlignment(),
                    contentScale = spec.toComposeContentScale(),
                )
            }
        }
    }
}

/**
 * Opt-in Android View camera preview binder wrapping CameraX's [PreviewView].
 *
 * Lives strictly inside `packages/modules/camera/android/` so `hosts/android-shell` stays free of
 * CameraX dependencies (`[INV:module-and-host-boundaries]`).
 */
class NvCameraPreviewView @JvmOverloads constructor(
    context: Context,
    attrs: AttributeSet? = null,
    defStyleAttr: Int = 0,
) : FrameLayout(context, attrs, defStyleAttr) {

    private val clipContainer: FrameLayout = FrameLayout(context).apply {
        clipChildren = true
        clipToPadding = true
    }

    val previewView: PreviewView = PreviewView(context).apply {
        layoutParams = LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT)
        implementationMode = PreviewView.ImplementationMode.COMPATIBLE
    }

    private var boundHost: AndroidCameraHost? = null
    private var boundSessionId: Int = 0
    private var currentSpec: CameraPreviewSpec = CameraPreviewSpec()
    private var streamWidth: Int = 0
    private var streamHeight: Int = 0

    init {
        clipChildren = true
        clipToPadding = true
        clipContainer.addView(previewView)
        addView(clipContainer, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
    }

    private val wrappedProvider = Preview.SurfaceProvider { req ->
        val displayRot = display?.rotation ?: Surface.ROTATION_0
        val relDeg = try {
            req.camera.cameraInfo.getSensorRotationDegrees(displayRot)
        } catch (_: Throwable) {
            req.camera.cameraInfo.sensorRotationDegrees
        }
        val quarterTurn = ((relDeg % 180) + 180) % 180 != 0
        val nextW = if (quarterTurn) req.resolution.height else req.resolution.width
        val nextH = if (quarterTurn) req.resolution.width else req.resolution.height
        if (nextW > 0 && nextH > 0 && (streamWidth != nextW || streamHeight != nextH)) {
            streamWidth = nextW
            streamHeight = nextH
            post { requestLayout() }
        }
        previewView.surfaceProvider.onSurfaceRequested(req)
    }

    fun bind(host: AndroidCameraHost, spec: CameraPreviewSpec) {
        currentSpec = spec
        previewView.scaleType = spec.toPreviewViewScaleType()
        relayoutPreviewIfSized()
        if (boundHost === host && boundSessionId == spec.sessionId) return
        unbind()
        if (spec.sessionId > 0) {
            boundHost = host
            boundSessionId = spec.sessionId
            host.setPreviewSurfaceProvider(spec.sessionId, wrappedProvider, previewView)
        }
    }

    internal fun updateStreamDimensions(width: Int, height: Int) {
        if (width > 0 && height > 0 && (streamWidth != width || streamHeight != height)) {
            streamWidth = width
            streamHeight = height
            relayoutPreviewIfSized()
        }
    }

    private fun relayoutPreviewIfSized() {
        val w = width
        val h = height
        if (w > 0 && h > 0) {
            layoutPreview(w, h)
        }
        requestLayout()
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        val containerW = (right - left).coerceAtLeast(0)
        val containerH = (bottom - top).coerceAtLeast(0)
        layoutPreview(containerW, containerH)
    }

    private fun layoutPreview(containerW: Int, containerH: Int) {
        val availW = (containerW - paddingLeft - paddingRight).coerceAtLeast(0)
        val availH = (containerH - paddingTop - paddingBottom).coerceAtLeast(0)
        val framing = currentSpec.toMediaFitFraming()
        // Only plain COVER and CONTAIN map faithfully to PreviewView.ScaleType; FILL must route
        // through shared MediaFitPlacement + FIT_CENTER + nonuniform scale so it stretches instead of cropping.
        val plainBuiltin = framing.isPlain &&
            (framing.fit == NvMediaFitValues.ImageFit.COVER ||
                framing.fit == NvMediaFitValues.ImageFit.CONTAIN)
        if (plainBuiltin || availW == 0 || availH == 0 || streamWidth <= 0 || streamHeight <= 0) {
            previewView.scaleX = 1f
            previewView.scaleY = 1f
            previewView.scaleType = currentSpec.toPreviewViewScaleType()
            clipContainer.measure(
                MeasureSpec.makeMeasureSpec(availW, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(availH, MeasureSpec.EXACTLY),
            )
            clipContainer.layout(paddingLeft, paddingTop, paddingLeft + availW, paddingTop + availH)
            previewView.measure(
                MeasureSpec.makeMeasureSpec(availW, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(availH, MeasureSpec.EXACTLY),
            )
            previewView.layout(0, 0, availW, availH)
            return
        }
        val natW = streamWidth.toFloat()
        val natH = streamHeight.toFloat()
        val placed = MediaFitPlacement.compute(0f, 0f, availW.toFloat(), availH.toFloat(), natW, natH, framing)
        if (placed == null) {
            clipContainer.layout(paddingLeft, paddingTop, paddingLeft, paddingTop)
            previewView.layout(0, 0, 0, 0)
            return
        }
        val cx = paddingLeft + placed.dstX.roundToInt().coerceIn(0, availW)
        val cy = paddingTop + placed.dstY.roundToInt().coerceIn(0, availH)
        val cw = placed.dstW.roundToInt().coerceIn(1, (availW - (cx - paddingLeft)).coerceAtLeast(1))
        val ch = placed.dstH.roundToInt().coerceIn(1, (availH - (cy - paddingTop)).coerceAtLeast(1))
        clipContainer.measure(
            MeasureSpec.makeMeasureSpec(cw, MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(ch, MeasureSpec.EXACTLY),
        )
        clipContainer.layout(cx, cy, cx + cw, cy + ch)
        val ix = placed.imageX.roundToInt() - (cx - paddingLeft)
        val iy = placed.imageY.roundToInt() - (cy - paddingTop)
        val iw = placed.imageW.roundToInt().coerceAtLeast(1)
        val ih = placed.imageH.roundToInt().coerceAtLeast(1)
        // Use FIT_CENTER (no hidden center-crop!) and apply non-uniform scale only when FILL stretches axes.
        val fitScale = minOf(iw.toFloat() / natW, ih.toFloat() / natH).coerceAtLeast(1e-4f)
        val drawnW = natW * fitScale
        val drawnH = natH * fitScale
        previewView.scaleType = PreviewView.ScaleType.FIT_CENTER
        previewView.scaleX = (iw.toFloat() / drawnW).coerceAtLeast(1e-3f)
        previewView.scaleY = (ih.toFloat() / drawnH).coerceAtLeast(1e-3f)
        previewView.measure(
            MeasureSpec.makeMeasureSpec(iw, MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(ih, MeasureSpec.EXACTLY),
        )
        previewView.layout(ix, iy, ix + iw, iy + ih)
    }

    fun unbind() {
        val h = boundHost
        val sid = boundSessionId
        boundHost = null
        boundSessionId = 0
        streamWidth = 0
        streamHeight = 0
        if (h != null && sid > 0) {
            h.setPreviewSurfaceProvider(sid, null, null)
        }
    }

    override fun onDetachedFromWindow() {
        unbind()
        super.onDetachedFromWindow()
    }
}
