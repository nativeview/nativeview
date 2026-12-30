package io.github.nativeview.camera

import android.os.Handler
import android.os.Looper
import androidx.camera.core.Preview
import androidx.camera.view.PreviewView
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraFormatInfo
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraSessionState
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService

/** The host lock guards session membership and metadata. Zoom writes take the session monitor. */
internal class ManagedCameraSession(
    val sessionId: Int,
    val ownerSurfaceToken: Long,
    var device: CameraDeviceInfo,
    val pipeline: CameraSessionPipeline,
    var state: CameraSessionState,
    initialZoom: Float,
    var surfaceProvider: Preview.SurfaceProvider?,
    var previewView: PreviewView?,
    var frameCallback: CameraFrameCallback?,
    var barcodeScanner: BarcodeSessionScanner?,
) {
    var recordingActive = false

    // CameraX can also rebind internally, e.g. for a recording bitrate change.
    val zoom = (pipeline as? CameraXSessionPipeline)?.zoom ?: CameraZoomController(pipeline::setZoom)

    init {
        zoom.reset(initialZoom)
    }

    fun restoreZoom() {
        // A vendor control failure must not mask a completed bind or its original error.
        try {
            pipeline.setZoom(zoom.current)
        } catch (_: RuntimeException) {
            // Keep the accepted session ratio for the next rebind.
        }
    }

    fun release() {
        synchronized(zoom) { zoom.cancel() }
        pipeline.release()
    }
}

internal fun resolveCameraTarget(
    discovery: CameraDiscoveryBackend,
    config: CameraSessionConfig,
    devices: List<CameraDeviceInfo>,
): Triple<CameraDeviceInfo?, CameraFormatInfo?, Int?> {
    val device = CameraPolicySupport.selectDevice(devices, config.deviceId, config.position, config.lensKind)
        ?: return Triple(null, null, WireCodec.ModStatus.NOT_FOUND.code)
    val format = try {
        CameraPolicySupport.negotiateFormat(
            runCatching { discovery.listFormats(device.id) }.getOrDefault(emptyList()),
            config.formatId,
            config.constraints,
        )
    } catch (e: DirectException) {
        return Triple(null, null, e.statusCode())
    }
    return Triple(device, format, null)
}

internal fun defaultCameraMainExecutor(): Executor {
    val looper = Looper.getMainLooper()
    val handler = Handler(looper)
    return Executor { r -> if (Looper.myLooper() == looper) r.run() else handler.post(r) }
}

internal fun defaultCameraRampScheduler(): ScheduledExecutorService =
    Executors.newSingleThreadScheduledExecutor { r ->
        Thread(r, "nv-camera-zoom-ramp").apply { isDaemon = true }
    }
