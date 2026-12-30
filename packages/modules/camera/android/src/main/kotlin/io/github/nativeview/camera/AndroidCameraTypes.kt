package io.github.nativeview.camera

import android.os.StatFs
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.ImageProxy
import androidx.lifecycle.LifecycleOwner
import io.github.nativeview.hybrid.BarcodeDetected
import io.github.nativeview.hybrid.CameraHostBridge
import io.github.nativeview.hybrid.CameraInterruptionReason
import io.github.nativeview.hybrid.CameraSessionState
import io.github.nativeview.hybrid.CameraThermalState
import java.io.File
import kotlin.math.abs

/**
 * Swappable Activity / Lifecycle / Permission delegate for [AndroidCameraHost].
 *
 * Mirrors `DocumentPickerDelegate` (`AndroidFilesystemHost`) so a process-wide camera host never
 * permanently captures a single `ComponentActivity` across Android configuration changes.
 */
interface CameraActivityDelegate {
    val lifecycleOwner: LifecycleOwner?
    fun requestPermissions(permissions: Array<String>, onResult: (Map<String, Boolean>) -> Unit)
    fun clearCallbacks() {}
}

/**
 * Default [CameraActivityDelegate] bound during `ComponentActivity.onCreate` (before `STARTED`).
 */
class ActivityCameraDelegate(private val activity: ComponentActivity) : CameraActivityDelegate {
    @Volatile
    private var pendingCallback: ((Map<String, Boolean>) -> Unit)? = null

    private val launcher: ActivityResultLauncher<Array<String>> =
        activity.registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { results ->
            val cb = pendingCallback
            pendingCallback = null
            cb?.invoke(results)
        }

    override val lifecycleOwner: LifecycleOwner get() = activity

    override fun requestPermissions(permissions: Array<String>, onResult: (Map<String, Boolean>) -> Unit) {
        pendingCallback = onResult
        launcher.launch(permissions)
    }

    override fun clearCallbacks() {
        pendingCallback = null
    }
}

/**
 * Injectable free-disk-space provider (default [StatFsDiskSpaceProvider]).
 *
 * Returns `null` when the filesystem query fails (distinct from `0L` free bytes).
 */
fun interface CameraDiskSpaceProvider {
    fun availableBytes(directory: File): Long?
}

object StatFsDiskSpaceProvider : CameraDiskSpaceProvider {
    override fun availableBytes(directory: File): Long? {
        val target = resolveExistingDir(directory) ?: return null
        return try {
            StatFs(target.absolutePath).availableBytes
        } catch (_: Throwable) {
            null
        }
    }

    internal fun resolveExistingDir(dir: File): File? {
        val abs = dir.absoluteFile
        var cur: File? = if (abs.isDirectory) abs else abs.parentFile
        while (cur != null && !cur.exists()) {
            cur = cur.parentFile
        }
        return cur
    }
}

/** Backpressure-bounded live frame callback (`ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST`). */
fun interface CameraFrameCallback {
    fun onFrame(sessionId: Int, image: ImageProxy)
}

/** Kotlin-side event observer mirrored alongside Direct-FFI `CameraHostBridge.emit*`. */
interface CameraEventObserver {
    fun onDeviceListChanged() {}
    fun onSessionStateChanged(targetToken: Long, sessionId: Int, state: CameraSessionState) {}
    fun onInterrupted(targetToken: Long, sessionId: Int, reason: CameraInterruptionReason) {}
    fun onThermalStateChanged(state: CameraThermalState) {}
    fun onRecordingProgress(targetToken: Long, sessionId: Int, durationMs: Long, bytesWritten: Long) {}
    fun onError(targetToken: Long, sessionId: Int, code: Int, message: String) {}
    fun onBarcodeDetected(targetToken: Long, barcode: BarcodeDetected) {}
}

/** Fan-out event dispatcher targeting both Direct-FFI (`CameraHostBridge`) and Kotlin observers. */
class CameraEventDispatcher {
    data class SinkSnapshot(val fnPtr: Long, val ctxPtr: Long)

    @Volatile
    private var sink: SinkSnapshot? = null

    @Volatile
    var observer: CameraEventObserver? = null

    fun currentSink(): SinkSnapshot? = sink

    fun attachSink(fnPtr: Long, ctxPtr: Long = 0L) {
        sink = if (fnPtr != 0L) SinkSnapshot(fnPtr, ctxPtr) else null
    }

    fun detachSink() {
        sink = null
    }

    fun emitDeviceListChanged() {
        observer?.onDeviceListChanged()
        val s = sink ?: return
        CameraHostBridge.emitDeviceListChanged(s.fnPtr, s.ctxPtr, 0L)
    }

    fun emitSessionStateChanged(targetToken: Long, sessionId: Int, state: CameraSessionState) {
        observer?.onSessionStateChanged(targetToken, sessionId, state)
        val s = sink ?: return
        CameraHostBridge.emitSessionStateChanged(s.fnPtr, s.ctxPtr, targetToken, sessionId, state)
    }

    fun emitInterrupted(targetToken: Long, sessionId: Int, reason: CameraInterruptionReason) {
        observer?.onInterrupted(targetToken, sessionId, reason)
        val s = sink ?: return
        CameraHostBridge.emitInterrupted(s.fnPtr, s.ctxPtr, targetToken, sessionId, reason)
    }

    fun emitThermalStateChanged(state: CameraThermalState) {
        observer?.onThermalStateChanged(state)
        val s = sink ?: return
        CameraHostBridge.emitThermalStateChanged(s.fnPtr, s.ctxPtr, 0L, state)
    }

    fun emitRecordingProgress(targetToken: Long, sessionId: Int, durationMs: Long, bytesWritten: Long) {
        observer?.onRecordingProgress(targetToken, sessionId, durationMs, bytesWritten)
        val s = sink ?: return
        CameraHostBridge.emitRecordingProgress(s.fnPtr, s.ctxPtr, targetToken, sessionId, durationMs, bytesWritten)
    }

    fun emitError(targetToken: Long, sessionId: Int, code: Int, message: String) {
        observer?.onError(targetToken, sessionId, code, message)
        val s = sink ?: return
        CameraHostBridge.emitError(s.fnPtr, s.ctxPtr, targetToken, sessionId, code, message)
    }

    fun emitBarcodeDetected(targetToken: Long, barcode: BarcodeDetected) {
        observer?.onBarcodeDetected(targetToken, barcode)
        val s = sink ?: return
        CameraHostBridge.emitBarcodeDetected(s.fnPtr, s.ctxPtr, targetToken, barcode)
    }
}

data class PhotoExifMetadata(
    val width: Int = 0,
    val height: Int = 0,
    val orientationDeg: Int = 0,
    val isMirrored: Boolean = false,
    val iso: Float = 0f,
    val exposureDurationNs: Long = 0L,
    val apertureFNumber: Float = 0f,
    val focalLengthMm: Float = 0f,
)
