package io.github.nativeview.camera

import android.Manifest
import android.content.pm.PackageManager
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraPermissionState
import java.util.concurrent.Executor

/** Permission requests share the session lock so surface teardown can detach both atomically. */
internal class CameraPermissions(
    private val lock: Any,
    activityDelegate: CameraActivityDelegate?,
    private val permissionChecker: (String) -> Int,
    private val mainExecutor: Executor,
) {
    private class Pending(val surfaceToken: Long, val cancel: () -> Unit)
    private val pending = HashMap<Long, Pending>()
    var delegate = activityDelegate
        private set

    fun detachLocked() = delegate.also { delegate = null }

    fun drainLocked(surface: Long? = null): List<() -> Unit> {
        val keys = pending.entries.filter { surface == null || it.value.surfaceToken == surface }.map { it.key }
        return keys.mapNotNull { pending.remove(it)?.cancel }
    }

    fun cancel(requestId: Long) {
        synchronized(lock) { pending.remove(requestId)?.cancel }?.invoke()
    }

    /** Swaps the active Activity/Lifecycle/Permission delegate across configuration changes. */
    fun attach(newDelegate: CameraActivityDelegate?) {
        val prev: CameraActivityDelegate?
        val toCancel: List<() -> Unit>
        synchronized(lock) {
            if (delegate === newDelegate) return
            prev = delegate
            delegate = newDelegate
            toCancel = if (prev != null) drainLocked() else emptyList()
        }
        prev?.clearCallbacks()
        for (cb in toCancel) cb()
    }

    fun check(includeAudio: Boolean): CameraPermissionState {
        if (permissionChecker(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            return CameraPermissionState.Denied
        }
        if (includeAudio && permissionChecker(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            return CameraPermissionState.Denied
        }
        return CameraPermissionState.Granted
    }

    fun request(
        surfaceToken: Long,
        requestId: Long,
        includeAudio: Boolean,
        onDone: (Int, CameraPermissionState?) -> Unit,
    ) {
        if (check(includeAudio) == CameraPermissionState.Granted) {
            onDone(WireCodec.ModStatus.OK.code, CameraPermissionState.Granted)
            return
        }
        val activeDelegate: CameraActivityDelegate?
        val superseded: List<() -> Unit>
        synchronized(lock) {
            activeDelegate = delegate
            superseded = if (activeDelegate == null) {
                emptyList()
            } else {
                drainLocked().also {
                    pending[requestId] = Pending(surfaceToken) {
                        onDone(WireCodec.ModStatus.CANCELLED.code, null)
                    }
                }
            }
        }
        if (activeDelegate == null) {
            onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
            return
        }
        for (cb in superseded) cb()

        val perms = if (includeAudio) {
            arrayOf(Manifest.permission.CAMERA, Manifest.permission.RECORD_AUDIO)
        } else {
            arrayOf(Manifest.permission.CAMERA)
        }
        mainExecutor.execute {
            val finish: (Int, CameraPermissionState?) -> Unit = { status, state ->
                if (synchronized(lock) { pending.remove(requestId) != null }) {
                    onDone(status, state)
                }
            }
            try {
                activeDelegate.requestPermissions(perms) { results ->
                    val camOk = results[Manifest.permission.CAMERA] == true ||
                        permissionChecker(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
                    val micOk = !includeAudio || results[Manifest.permission.RECORD_AUDIO] == true ||
                        permissionChecker(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
                    finish(WireCodec.ModStatus.OK.code, if (camOk && micOk) CameraPermissionState.Granted else CameraPermissionState.Denied)
                }
            } catch (_: Throwable) {
                finish(WireCodec.ModStatus.IO_ERROR.code, null)
            }
        }
    }
}
