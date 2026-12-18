package io.github.nativeview.camera.showcase

import io.github.nativeview.camera.CameraPolicySupport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraClient
import io.github.nativeview.hybrid.CameraPermissionState
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.PhotoCaptureOptions
import io.github.nativeview.showcase.record
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

private inline fun ShowcaseController.commitIfAlive(block: () -> Unit): Boolean {
    val updated = synchronized(stateLock) {
        if (disposed) {
            false
        } else {
            block()
            true
        }
    }
    if (updated) notifyChanged()
    return updated
}

/** Permission, log, preview presentation, optics, 3A, white balance, and policy probe actions for [ShowcaseController]. */
fun ShowcaseController.requestPermission(onDone: ((CameraPermissionState?) -> Unit)? = null) {
    val includeAud = synchronized(stateLock) {
        if (disposed) null else includeAudio
    }
    if (includeAud == null) {
        onDone?.invoke(null)
        return
    }
    host.requestPermission(ShowcaseController.SURFACE_TOKEN, allocateRequestId(), includeAud) { status, state ->
        if (status == WireCodec.ModStatus.OK.code && state != null) {
            val updated = synchronized(stateLock) {
                if (disposed) {
                    false
                } else {
                    _permissionState = state
                    _lastError = null
                    _lastStatusCode = status
                    _lastOperation = "Permission: ${state.name}"
                    log.record("requestPermission", state.name, "OK")
                    true
                }
            }
            if (updated) {
                if (state == CameraPermissionState.Granted) {
                    refreshHardware()
                } else {
                    notifyChanged()
                }
                onDone?.invoke(state)
            } else {
                onDone?.invoke(null)
            }
        } else {
            if (!isDisposed) {
                recordFailure("requestPermission", status, ShowcaseProbes.statusName(status))
            }
            onDone?.invoke(null)
        }
    }
}

fun ShowcaseController.clearLog() {
    commitIfAlive {
        log.clear()
        _lastError = null
        _lastOperation = "Cleared log"
    }
}

fun ShowcaseController.takePhoto() {
    val sid = synchronized(stateLock) { if (disposed) 0 else _sessionId }
    if (sid == 0) {
        recordFailure("takePhoto", WireCodec.ModStatus.INVALID_ARG.code, "No active session")
        return
    }
    val client = CameraClient(host, ShowcaseController.SURFACE_TOKEN)
    suspend {
        client.takePhoto(sid, PhotoCaptureOptions())
    }.startCoroutine(object : Continuation<io.github.nativeview.hybrid.CapturedPhoto> {
        override val context = EmptyCoroutineContext
        override fun resumeWith(result: Result<io.github.nativeview.hybrid.CapturedPhoto>) {
            result.onSuccess { photo ->
                val fileSize = java.io.File(photo.filePath).length()
                commitIfAlive {
                    _lastError = null
                    _lastStatusCode = WireCodec.ModStatus.OK.code
                    _lastOperation = "Photo: ${photo.width}x${photo.height} (${fileSize} B) -> ${java.io.File(photo.filePath).name}"
                    log.record("takePhoto", "${photo.width}x${photo.height} ${fileSize}B", "OK")
                }
            }.onFailure { err ->
                val code = (err as? WireCodec.DirectException)?.statusCode() ?: WireCodec.ModStatus.INTERNAL_ERROR.code
                if (!isDisposed) {
                    recordFailure("takePhoto", code, err.message ?: ShowcaseProbes.statusName(code))
                }
            }
        }
    })
}

fun ShowcaseController.setFit(fit: Int) {
    commitIfAlive {
        _previewSpec = _previewSpec.copy(fit = fit)
        _lastOperation = "Preview fit: ${ShowcaseProbes.fitLabel(fit)} (${_previewSpec.toPreviewViewScaleType().name})"
        log.record("previewFit", ShowcaseProbes.fitLabel(fit), "OK")
    }
}

fun ShowcaseController.setMirror(mirror: Int) {
    commitIfAlive {
        _previewSpec = _previewSpec.copy(mirror = mirror)
        _lastOperation = "Preview mirror: ${ShowcaseProbes.mirrorLabel(mirror)}"
        log.record("previewMirror", ShowcaseProbes.mirrorLabel(mirror), "OK")
    }
}

fun ShowcaseController.setOrientationLock(lock: Int) {
    commitIfAlive {
        _previewSpec = _previewSpec.copy(orientationLock = lock)
        _lastOperation = "Orientation lock: ${ShowcaseProbes.orientationLabel(lock)}"
        log.record("previewOrientation", ShowcaseProbes.orientationLabel(lock), "OK")
    }
}

fun ShowcaseController.setSampling(sampling: Int) {
    commitIfAlive {
        _previewSpec = _previewSpec.copy(sampling = sampling)
        _lastOperation = "Preview sampling: ${ShowcaseProbes.samplingLabel(sampling)}"
        log.record("previewSampling", ShowcaseProbes.samplingLabel(sampling), "OK")
    }
}

fun ShowcaseController.restorePreviewSpec(fit: Int, mirror: Int, orientationLock: Int, sampling: Int) {
    synchronized(stateLock) {
        if (disposed) return
        _previewSpec = _previewSpec.copy(
            fit = fit,
            mirror = mirror,
            orientationLock = orientationLock,
            sampling = sampling,
        )
    }
}

fun ShowcaseController.setZoom(target: Float): Boolean {
    val sid = synchronized(stateLock) {
        if (disposed) return false
        _sessionId
    }
    return try {
        host.setZoom(ShowcaseController.SURFACE_TOKEN, sid, target)
        val actual = host.currentZoomOf(sid) ?: target
        commitIfAlive {
            _zoom = actual
            _lastError = null
            _lastStatusCode = WireCodec.ModStatus.OK.code
            _lastOperation = "Zoom set to ${"%.1f".format(actual)}x"
            log.record("setZoom", "req=$target actual=$actual", "OK")
        }
    } catch (e: WireCodec.DirectException) {
        recordFailure("setZoom", e.statusCode(), e.message ?: ShowcaseProbes.statusName(e.statusCode()))
        false
    }
}

fun ShowcaseController.setExposureBias(ev: Float): Boolean {
    val sid = synchronized(stateLock) {
        if (disposed) return false
        _sessionId
    }
    return try {
        host.setExposureBias(ShowcaseController.SURFACE_TOKEN, sid, ev)
        commitIfAlive {
            _exposureBias = ev
            _lastError = null
            _lastStatusCode = WireCodec.ModStatus.OK.code
            _lastOperation = "Exposure bias set to ${"%+.1f".format(ev)} EV"
            log.record("setExposureBias", "ev=$ev", "OK")
        }
    } catch (e: WireCodec.DirectException) {
        recordFailure("setExposureBias", e.statusCode(), e.message ?: ShowcaseProbes.statusName(e.statusCode()))
        false
    }
}

fun ShowcaseController.setTorch(mode: CameraTorchMode): Boolean {
    val sid = synchronized(stateLock) {
        if (disposed) return false
        _sessionId
    }
    return try {
        host.setTorch(ShowcaseController.SURFACE_TOKEN, sid, mode)
        commitIfAlive {
            _torchMode = mode
            _lastError = null
            _lastStatusCode = WireCodec.ModStatus.OK.code
            _lastOperation = "Torch set to ${mode.name}"
            log.record("setTorch", mode.name, "OK")
        }
    } catch (e: WireCodec.DirectException) {
        recordFailure("setTorch", e.statusCode(), e.message ?: ShowcaseProbes.statusName(e.statusCode()))
        false
    }
}

fun ShowcaseController.focusCenter(): Boolean {
    val sid = synchronized(stateLock) {
        if (disposed) return false
        _sessionId
    }
    return try {
        host.focusPoint(ShowcaseController.SURFACE_TOKEN, sid, 0.5f, 0.5f)
        commitIfAlive {
            _lastError = null
            _lastStatusCode = WireCodec.ModStatus.OK.code
            _lastOperation = "Focused center (0.5, 0.5)"
            log.record("focusPoint", "(0.5, 0.5)", "OK")
        }
    } catch (e: WireCodec.DirectException) {
        recordFailure("focusPoint", e.statusCode(), e.message ?: ShowcaseProbes.statusName(e.statusCode()))
        false
    }
}

fun ShowcaseController.setWhiteBalance(
    mode: CameraWhiteBalanceMode,
    temperatureK: Float = 5600f,
    tint: Float = 0f,
): Boolean {
    val sid = synchronized(stateLock) {
        if (disposed) return false
        _sessionId
    }
    return try {
        host.setWhiteBalance(ShowcaseController.SURFACE_TOKEN, sid, mode, temperatureK, tint)
        commitIfAlive {
            _wbMode = mode
            _wbTempK = temperatureK.coerceIn(
                CameraPolicySupport.minWbTemperatureK,
                CameraPolicySupport.maxWbTemperatureK,
            )
            _lastError = null
            _lastStatusCode = WireCodec.ModStatus.OK.code
            _lastOperation = "White balance: ${mode.name} (${_wbTempK.toInt()}K)"
            log.record("setWhiteBalance", "${mode.name} ${_wbTempK.toInt()}K", "OK")
        }
    } catch (e: WireCodec.DirectException) {
        recordFailure("setWhiteBalance", e.statusCode(), e.message ?: ShowcaseProbes.statusName(e.statusCode()))
        false
    }
}

fun ShowcaseController.set3aLock(af: Boolean, ae: Boolean, awb: Boolean): Boolean {
    val sid = synchronized(stateLock) {
        if (disposed) return false
        _sessionId
    }
    return try {
        host.set3aLock(ShowcaseController.SURFACE_TOKEN, sid, af, ae, awb)
        commitIfAlive {
            _lockAf = af
            _lockAe = ae
            _lockAwb = awb
            _lastError = null
            _lastStatusCode = WireCodec.ModStatus.OK.code
            _lastOperation = "3A Lock: AF=$af AE=$ae AWB=$awb"
            log.record("set3aLock", "AF=$af AE=$ae AWB=$awb", "OK")
        }
    } catch (e: WireCodec.DirectException) {
        recordFailure("set3aLock", e.statusCode(), e.message ?: ShowcaseProbes.statusName(e.statusCode()))
        false
    }
}

fun ShowcaseController.runValidationProbe(probe: ValidationProbe): Int {
    if (isDisposed) return WireCodec.ModStatus.NULL_HANDLE.code
    val code = ShowcaseProbes.invoke(probe, host, ShowcaseController.SURFACE_TOKEN, ::allocateRequestId)
    commitIfAlive {
        _lastStatusCode = code
        if (code == probe.expectedStatus) {
            _lastError = null
            _lastOperation = "Probe PASS (${probe.label} -> ${ShowcaseProbes.statusName(code)})"
            log.record("probe", "${probe.label} -> ${ShowcaseProbes.statusName(code)} ($code)", "PASS")
        } else {
            _lastError = "Probe ${probe.label} returned $code (expected ${probe.expectedStatus})"
            _lastOperation = "Probe FAIL (${probe.label})"
            log.record("probe", "${probe.label} -> status=$code", "FAIL")
        }
    }
    return code
}

fun ShowcaseController.runAllValidationProbes(): Boolean {
    for (probe in ValidationProbe.entries) {
        if (runValidationProbe(probe) != probe.expectedStatus) {
            return false
        }
    }
    return commitIfAlive {
        _lastError = null
        _lastOperation = "All ${ValidationProbe.entries.size} policy probes passed"
    }
}
