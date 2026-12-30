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
import java.util.concurrent.CompletableFuture
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService

/**
 * Allocate the order at submission. A bind only takes effect on success, while setActive
 * takes effect immediately. Either can supersede an older operation still on the main queue.
 */
internal class CameraActivation {
    data class Request(val order: Long, val active: Boolean)

    private var sequence = 0L
    @Volatile var current = Request(0L, false)
        private set

    @Synchronized fun prepare(active: Boolean) = Request(++sequence, active)

    fun resolve(request: Request): Request {
        val latest = current
        return if (latest.order > request.order) latest else request
    }

    @Synchronized fun commit(request: Request): Request = resolve(request).also { current = it }
    @Synchronized fun set(active: Boolean) = commit(prepare(active))
}

/** The host lock guards session membership and metadata. Zoom writes take the session delivery lock. */
internal class ManagedCameraSession(
    val sessionId: Int,
    val ownerSurfaceToken: Long,
    var device: CameraDeviceInfo,
    val pipeline: CameraSessionPipeline,
    var state: CameraSessionState,
    initialZoom: Float,
    private val sharedScheduler: ScheduledExecutorService?,
    var surfaceProvider: Preview.SurfaceProvider?,
    var previewView: PreviewView?,
    var frameCallback: CameraFrameCallback?,
    var barcodeScanner: BarcodeSessionScanner?,
) {
    var recordingActive = false

    // CameraX can also rebind internally, e.g. for a recording bitrate change.
    private val cameraX = pipeline as? CameraXSessionPipeline
    val zoom = cameraX?.zoom ?: CameraZoomController { ratio ->
        pipeline.setZoom(ratio)
        null
    }
    val rampScheduler = sharedScheduler ?: Executors.newSingleThreadScheduledExecutor { r ->
        Thread(r, "nv-camera-zoom-ramp-$sessionId").apply { isDaemon = true }
    }

    init {
        zoom.reset(initialZoom)
    }

    // CameraX commits at physical publication. Injected pipelines commit on completion.
    private val activation = cameraX?.activation ?: CameraActivation()

    fun prepareConfiguration(active: Boolean) = if (cameraX == null) activation.prepare(active) else null

    fun commitConfiguration(request: CameraActivation.Request?): CameraSessionState {
        val latest = if (request != null) activation.commit(request) else activation.current
        return if (latest.active) CameraSessionState.Active else CameraSessionState.Ready
    }

    fun setActive(active: Boolean) {
        if (cameraX == null) activation.set(active)
        pipeline.setActive(active)
    }

    fun restoreControls(request: CameraActivation.Request? = null) {
        if (request != null && activation.current.active != request.active) pipeline.setActive(activation.current.active)
        // A vendor control failure must not mask a completed bind or its original error.
        try {
            pipeline.setZoom(zoom.current)
        } catch (_: RuntimeException) {
            // Keep the accepted session ratio for the next rebind.
        }
    }

    // Never queue cleanup on an injected executor, which may be shared or shutting down.
    fun releaseWhenIdle(): CompletableFuture<Void>? {
        if (release(wait = false)) return null
        val cleanup = Runnable { release() }
        return if (sharedScheduler == null) CompletableFuture.runAsync(cleanup, rampScheduler)
        else CompletableFuture.runAsync(cleanup)
    }

    fun release(wait: Boolean = true): Boolean {
        if (wait) zoom.lock.lock() else if (!zoom.lock.tryLock()) return false
        try {
            zoom.cancel()
            if (sharedScheduler == null) rampScheduler.shutdown()
        } finally {
            zoom.lock.unlock()
        }
        pipeline.release()
        return true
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

/** Drain idle sessions before waiting for any other session's in-flight control write. */
internal fun List<ManagedCameraSession>.releaseAll() {
    if (size == 1) {
        single().release()
        return
    }
    val pending = mapNotNull { it.releaseWhenIdle() }
    for (release in pending) release.join()
}
