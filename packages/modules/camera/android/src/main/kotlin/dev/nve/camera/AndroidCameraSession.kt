package dev.nve.camera

import androidx.camera.core.Preview
import dev.nve.hybrid.CameraDeviceInfo
import dev.nve.hybrid.CameraFormatInfo
import dev.nve.hybrid.CameraSessionConfig
import dev.nve.hybrid.CameraSessionState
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
    var recordingActive: Boolean = false,
    var recordingPaused: Boolean = false,
    var surfaceProvider: Preview.SurfaceProvider? = null,
    var frameCallback: CameraFrameCallback? = null,
) {
    fun cancelRamp() {
        zoomRampFuture?.cancel(false)
        zoomRampFuture = null
        zoomRampTarget = null
        zoomRampRate = null
    }

    fun startRamp(
        scheduler: ScheduledExecutorService,
        targetZoom: Float,
        ratePow2PerSec: Float,
        tickMs: Long,
        onTick: (Double) -> Unit,
    ) {
        cancelRamp()
        zoomRampTarget = targetZoom
        zoomRampRate = ratePow2PerSec
        val dtSec = tickMs.coerceAtLeast(1L) / 1000.0
        zoomRampFuture = scheduler.scheduleAtFixedRate(
            { onTick(dtSec) },
            tickMs,
            tickMs,
            TimeUnit.MILLISECONDS,
        )
    }

    fun advanceRamp(dtSec: Double): Float? {
        val target = zoomRampTarget ?: return null
        val rate = zoomRampRate ?: return null
        val next = CameraPolicySupport.computeExponentialZoomStep(currentZoom, target, rate, dtSec)
        currentZoom = next
        if (abs(next - target) <= 1e-4f) {
            cancelRamp()
        }
        return next
    }
}
