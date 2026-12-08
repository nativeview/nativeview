package io.github.nativeview.camera.showcase

import io.github.nativeview.camera.CameraPolicySupport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.CameraWhiteBalanceMode

/** Optics, 3A, white balance, and policy probe actions for [ShowcaseController]. */
fun ShowcaseController.setZoom(target: Float): Boolean {
    if (isDisposed) return false
    val sid = synchronized(stateLock) { _sessionId }
    return try {
        host.setZoom(ShowcaseController.SURFACE_TOKEN, sid, target)
        val actual = host.currentZoomOf(sid) ?: target
        synchronized(stateLock) {
            _zoom = actual
            _lastError = null
            _lastStatusCode = WireCodec.ModStatus.OK.code
            _lastOperation = "Zoom set to ${"%.1f".format(actual)}x"
            recordLocked("setZoom", "req=$target actual=$actual", "OK")
        }
        notifyChanged()
        true
    } catch (e: WireCodec.DirectException) {
        recordFailure("setZoom", e.statusCode(), e.message ?: ShowcaseProbes.statusName(e.statusCode()))
        false
    }
}

fun ShowcaseController.setExposureBias(ev: Float): Boolean {
    if (isDisposed) return false
    val sid = synchronized(stateLock) { _sessionId }
    return try {
        host.setExposureBias(ShowcaseController.SURFACE_TOKEN, sid, ev)
        synchronized(stateLock) {
            _exposureBias = ev
            _lastError = null
            _lastStatusCode = WireCodec.ModStatus.OK.code
            _lastOperation = "Exposure bias set to ${"%+.1f".format(ev)} EV"
            recordLocked("setExposureBias", "ev=$ev", "OK")
        }
        notifyChanged()
        true
    } catch (e: WireCodec.DirectException) {
        recordFailure("setExposureBias", e.statusCode(), e.message ?: ShowcaseProbes.statusName(e.statusCode()))
        false
    }
}

fun ShowcaseController.setTorch(mode: CameraTorchMode): Boolean {
    if (isDisposed) return false
    val sid = synchronized(stateLock) { _sessionId }
    return try {
        host.setTorch(ShowcaseController.SURFACE_TOKEN, sid, mode)
        synchronized(stateLock) {
            _torchMode = mode
            _lastError = null
            _lastStatusCode = WireCodec.ModStatus.OK.code
            _lastOperation = "Torch set to ${mode.name}"
            recordLocked("setTorch", mode.name, "OK")
        }
        notifyChanged()
        true
    } catch (e: WireCodec.DirectException) {
        recordFailure("setTorch", e.statusCode(), e.message ?: ShowcaseProbes.statusName(e.statusCode()))
        false
    }
}

fun ShowcaseController.focusCenter(): Boolean {
    if (isDisposed) return false
    val sid = synchronized(stateLock) { _sessionId }
    return try {
        host.focusPoint(ShowcaseController.SURFACE_TOKEN, sid, 0.5f, 0.5f)
        synchronized(stateLock) {
            _lastError = null
            _lastStatusCode = WireCodec.ModStatus.OK.code
            _lastOperation = "Focused center (0.5, 0.5)"
            recordLocked("focusPoint", "(0.5, 0.5)", "OK")
        }
        notifyChanged()
        true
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
    if (isDisposed) return false
    val sid = synchronized(stateLock) { _sessionId }
    return try {
        host.setWhiteBalance(ShowcaseController.SURFACE_TOKEN, sid, mode, temperatureK, tint)
        synchronized(stateLock) {
            _wbMode = mode
            _wbTempK = temperatureK.coerceIn(
                CameraPolicySupport.minWbTemperatureK,
                CameraPolicySupport.maxWbTemperatureK,
            )
            _lastError = null
            _lastStatusCode = WireCodec.ModStatus.OK.code
            _lastOperation = "White balance: ${mode.name} (${_wbTempK.toInt()}K)"
            recordLocked("setWhiteBalance", "${mode.name} ${_wbTempK.toInt()}K", "OK")
        }
        notifyChanged()
        true
    } catch (e: WireCodec.DirectException) {
        recordFailure("setWhiteBalance", e.statusCode(), e.message ?: ShowcaseProbes.statusName(e.statusCode()))
        false
    }
}

fun ShowcaseController.set3aLock(af: Boolean, ae: Boolean, awb: Boolean): Boolean {
    if (isDisposed) return false
    val sid = synchronized(stateLock) { _sessionId }
    return try {
        host.set3aLock(ShowcaseController.SURFACE_TOKEN, sid, af, ae, awb)
        synchronized(stateLock) {
            _lockAf = af
            _lockAe = ae
            _lockAwb = awb
            _lastError = null
            _lastStatusCode = WireCodec.ModStatus.OK.code
            _lastOperation = "3A Lock: AF=$af AE=$ae AWB=$awb"
            recordLocked("set3aLock", "AF=$af AE=$ae AWB=$awb", "OK")
        }
        notifyChanged()
        true
    } catch (e: WireCodec.DirectException) {
        recordFailure("set3aLock", e.statusCode(), e.message ?: ShowcaseProbes.statusName(e.statusCode()))
        false
    }
}

fun ShowcaseController.runValidationProbe(probe: ValidationProbe): Int {
    if (isDisposed) return WireCodec.ModStatus.NULL_HANDLE.code
    val code = ShowcaseProbes.invoke(probe, host, ShowcaseController.SURFACE_TOKEN, ::allocateRequestId)
    synchronized(stateLock) {
        _lastStatusCode = code
        if (code == probe.expectedStatus) {
            _lastError = null
            _lastOperation = "Probe PASS (${probe.label} -> ${ShowcaseProbes.statusName(code)})"
            recordLocked("probe", "${probe.label} -> ${ShowcaseProbes.statusName(code)} ($code)", "PASS")
        } else {
            _lastError = "Probe ${probe.label} returned $code (expected ${probe.expectedStatus})"
            _lastOperation = "Probe FAIL (${probe.label})"
            recordLocked("probe", "${probe.label} -> status=$code", "FAIL")
        }
    }
    notifyChanged()
    return code
}

fun ShowcaseController.runAllValidationProbes(): Boolean {
    for (probe in ValidationProbe.entries) {
        if (runValidationProbe(probe) != probe.expectedStatus) {
            return false
        }
    }
    synchronized(stateLock) {
        _lastError = null
        _lastOperation = "All ${ValidationProbe.entries.size} policy probes passed"
    }
    notifyChanged()
    return true
}
