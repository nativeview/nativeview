package io.github.nativeview.camera

import android.content.Context
import android.util.AttributeSet
import android.widget.FrameLayout
import androidx.camera.compose.CameraXViewfinder
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceRequest
import androidx.camera.view.PreviewView
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import io.github.nativeview.host.SceneReader
import io.github.nativeview.camera.generated.NvCameraTables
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
) {
    fun toComposeContentScale(): ContentScale = when (fit) {
        NvCameraTables.Values.CameraResizeMode.CONTAIN -> ContentScale.Fit
        NvCameraTables.Values.CameraResizeMode.FILL -> ContentScale.FillBounds
        else -> ContentScale.Crop
    }

    fun toPreviewViewScaleType(): PreviewView.ScaleType = when (fit) {
        NvCameraTables.Values.CameraResizeMode.CONTAIN -> PreviewView.ScaleType.FIT_CENTER
        else -> PreviewView.ScaleType.FILL_CENTER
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

    DisposableEffect(host, spec.sessionId) {
        if (spec.sessionId > 0) {
            val provider = Preview.SurfaceProvider { req -> surfaceRequest = req }
            host.setPreviewSurfaceProvider(spec.sessionId, provider)
        }
        onDispose {
            if (spec.sessionId > 0) {
                host.setPreviewSurfaceProvider(spec.sessionId, null)
            }
            surfaceRequest = null
        }
    }

    Box(modifier = modifier) {
        val req = surfaceRequest
        if (req != null) {
            CameraXViewfinder(
                surfaceRequest = req,
                modifier = Modifier.fillMaxSize(),
                contentScale = spec.toComposeContentScale(),
            )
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

    val previewView: PreviewView = PreviewView(context).apply {
        layoutParams = LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT)
        implementationMode = PreviewView.ImplementationMode.PERFORMANCE
    }

    private var boundHost: AndroidCameraHost? = null
    private var boundSessionId: Int = 0

    init {
        addView(previewView)
    }

    fun bind(host: AndroidCameraHost, spec: CameraPreviewSpec) {
        previewView.scaleType = spec.toPreviewViewScaleType()
        if (boundHost === host && boundSessionId == spec.sessionId) return
        unbind()
        if (spec.sessionId > 0) {
            boundHost = host
            boundSessionId = spec.sessionId
            host.setPreviewSurfaceProvider(spec.sessionId, previewView.surfaceProvider, previewView)
        }
    }

    fun unbind() {
        val h = boundHost
        val sid = boundSessionId
        boundHost = null
        boundSessionId = 0
        if (h != null && sid > 0) {
            h.setPreviewSurfaceProvider(sid, null, null)
        }
    }

    override fun onDetachedFromWindow() {
        unbind()
        super.onDetachedFromWindow()
    }
}
