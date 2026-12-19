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
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import kotlin.math.abs

/**
 * Per-session mutable state owned by [AndroidCameraHost] under its `lock`.
 */
internal data class ManagedCameraSession(
    val sessionId: Int,
    val ownerSurfaceToken: Long,
    var config: CameraSessionConfig,
    var device: CameraDeviceInfo,
    var format: CameraFormatInfo?,
    val pipeline: CameraSessionPipeline,
    var state: CameraSessionState,
    var currentZoom: Float,
    var zoomRampTarget: Float? = null,
    var zoomRampRate: Float? = null,
    var zoomRampFuture: ScheduledFuture<*>? = null,
    var rampGeneration: Long = 0L,
    var lastRampTickNs: Long = 0L,
    var recordingActive: Boolean = false,
    var recordingPaused: Boolean = false,
    var surfaceProvider: Preview.SurfaceProvider? = null,
    var previewView: PreviewView? = null,
    var frameCallback: CameraFrameCallback? = null,
    var barcodeScanner: BarcodeSessionScanner? = null,
) {
    fun cancelRamp() {
        rampGeneration++
        zoomRampFuture?.cancel(false)
        zoomRampFuture = null
        zoomRampTarget = null
        zoomRampRate = null
        lastRampTickNs = 0L
    }

    fun startRamp(
        scheduler: ScheduledExecutorService,
        targetZoom: Float,
        ratePow2PerSec: Float,
        tickMs: Long,
        nowNs: Long = System.nanoTime(),
        onTick: (Long) -> Unit,
    ): Long {
        cancelRamp()
        val gen = ++rampGeneration
        zoomRampTarget = targetZoom
        zoomRampRate = ratePow2PerSec
        lastRampTickNs = nowNs
        val period = tickMs.coerceAtLeast(1L)
        zoomRampFuture = scheduler.scheduleAtFixedRate(
            { onTick(gen) },
            period,
            period,
            TimeUnit.MILLISECONDS,
        )
        return gen
    }

    fun advanceRamp(expectedGen: Long, nowNs: Long = System.nanoTime()): Float? {
        if (rampGeneration != expectedGen) return null
        val target = zoomRampTarget ?: return null
        val rate = zoomRampRate ?: return null
        val elapsedNs = (nowNs - lastRampTickNs).coerceAtLeast(1L)
        lastRampTickNs = nowNs
        val dtSec = (elapsedNs / 1_000_000_000.0).coerceIn(1e-4, 0.5)
        val next = CameraPolicySupport.computeExponentialZoomStep(currentZoom, target, rate, dtSec)
        currentZoom = next
        if (abs(next - target) <= 1e-4f) {
            cancelRamp()
        }
        return next
    }

    fun commitReconfigure(
        nextConfig: CameraSessionConfig,
        nextDevice: CameraDeviceInfo,
        nextFormat: CameraFormatInfo?,
        nextZoom: Float,
        nextState: CameraSessionState,
        nextBarcodeScanner: BarcodeSessionScanner?,
    ) {
        cancelRamp()
        config = nextConfig
        device = nextDevice
        format = nextFormat
        currentZoom = nextZoom
        state = nextState
        barcodeScanner = nextBarcodeScanner
    }
}

internal data class PendingCameraPermission(val surfaceToken: Long, val cancel: () -> Unit)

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
