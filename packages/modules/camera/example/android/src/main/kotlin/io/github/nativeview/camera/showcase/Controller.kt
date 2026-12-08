package io.github.nativeview.camera.showcase

import android.content.Context
import io.github.nativeview.camera.AndroidCameraHost
import io.github.nativeview.camera.CameraEventObserver
import io.github.nativeview.camera.CameraPolicySupport
import io.github.nativeview.camera.CameraPreviewSpec
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraCapabilities
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraFormatInfo
import io.github.nativeview.hybrid.CameraInterruptionReason
import io.github.nativeview.hybrid.CameraPermissionState
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraSessionState
import io.github.nativeview.hybrid.CameraThermalState
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.CameraWhiteBalanceMode

/**
 * Interactive state holder driving live [AndroidCameraHost], single-source [CameraPolicySupport] /
 * [io.github.nativeview.hybrid.NvCameraPolicy], and [CameraPreviewSpec].
 */
class ShowcaseController(
    context: Context,
    hostOverride: AndroidCameraHost? = null,
) {
    private val stateLock = Any()
    private val _events = ArrayDeque<LogEntry>()
    private var nextSeq = 1
    private var nextRequestId = 1L
    private var disposed = false

    val host: AndroidCameraHost = hostOverride ?: AndroidCameraHost(context = context.applicationContext ?: context)

    private var _onChanged: (() -> Unit)? = null
    var onChanged: (() -> Unit)?
        get() = synchronized(stateLock) { _onChanged }
        set(value) {
            synchronized(stateLock) {
                _onChanged = if (disposed) null else value
            }
        }

    private var _capabilities: CameraCapabilities = CameraCapabilities()
    val capabilities: CameraCapabilities
        get() = synchronized(stateLock) { _capabilities }

    private var _permissionState: CameraPermissionState = CameraPermissionState.NotDetermined
    val permissionState: CameraPermissionState
        get() = synchronized(stateLock) { _permissionState }

    private var _includeAudio: Boolean = false
    var includeAudio: Boolean
        get() = synchronized(stateLock) { _includeAudio }
        set(value) {
            synchronized(stateLock) { _includeAudio = value }
            refreshHardware()
        }

    private var _devices: List<CameraDeviceInfo> = emptyList()
    val devices: List<CameraDeviceInfo>
        get() = synchronized(stateLock) { _devices }

    private var _selectedDeviceIndex: Int = 0
    val selectedDevice: CameraDeviceInfo?
        get() = synchronized(stateLock) {
            if (_devices.isEmpty()) null else _devices[_selectedDeviceIndex.coerceIn(0, _devices.lastIndex)]
        }

    private var _formats: List<CameraFormatInfo> = emptyList()
    val formats: List<CameraFormatInfo>
        get() = synchronized(stateLock) { _formats }

    private var _sessionId: Int = 0
    val sessionId: Int
        get() = synchronized(stateLock) { _sessionId }

    private var _sessionState: CameraSessionState = CameraSessionState.Idle
    val sessionState: CameraSessionState
        get() = synchronized(stateLock) { _sessionState }

    private var _previewSpec: CameraPreviewSpec = CameraPreviewSpec()
    val previewSpec: CameraPreviewSpec
        get() = synchronized(stateLock) { _previewSpec }

    private var _zoom: Float = 1.0f
    val zoom: Float
        get() = synchronized(stateLock) { _zoom }

    private var _exposureBias: Float = 0.0f
    val exposureBias: Float
        get() = synchronized(stateLock) { _exposureBias }

    private var _torchMode: CameraTorchMode = CameraTorchMode.Off
    val torchMode: CameraTorchMode
        get() = synchronized(stateLock) { _torchMode }

    private var _wbMode: CameraWhiteBalanceMode = CameraWhiteBalanceMode.Auto
    val wbMode: CameraWhiteBalanceMode
        get() = synchronized(stateLock) { _wbMode }

    private var _wbTempK: Float = 5600f
    val wbTempK: Float
        get() = synchronized(stateLock) { _wbTempK }

    private var _lockAf: Boolean = false
    private var _lockAe: Boolean = false
    private var _lockAwb: Boolean = false
    val lockAf: Boolean get() = synchronized(stateLock) { _lockAf }
    val lockAe: Boolean get() = synchronized(stateLock) { _lockAe }
    val lockAwb: Boolean get() = synchronized(stateLock) { _lockAwb }

    private var _lastOperation: String = "Ready"
    val lastOperation: String
        get() = synchronized(stateLock) { _lastOperation }

    private var _lastError: String? = null
    val lastError: String?
        get() = synchronized(stateLock) { _lastError }

    private var _lastStatusCode: Int = WireCodec.ModStatus.OK.code
    val lastStatusCode: Int
        get() = synchronized(stateLock) { _lastStatusCode }

    val events: List<LogEntry>
        get() = synchronized(stateLock) { _events.toList() }

    val isDisposed: Boolean
        get() = synchronized(stateLock) { disposed }

    private val eventObserver = object : CameraEventObserver {
        override fun onDeviceListChanged() {
            synchronized(stateLock) {
                if (disposed) return
                recordLocked("event", "deviceListChanged", "EVENT")
            }
            notifyChanged()
        }

        override fun onSessionStateChanged(targetToken: Long, sessionId: Int, state: CameraSessionState) {
            synchronized(stateLock) {
                if (disposed) return
                if (sessionId == _sessionId) {
                    _sessionState = state
                    if (state == CameraSessionState.Closed) {
                        _sessionId = 0
                        _previewSpec = _previewSpec.copy(sessionId = 0)
                    }
                }
                recordLocked("event", "session #$sessionId -> ${state.name}", "EVENT")
            }
            notifyChanged()
        }

        override fun onInterrupted(targetToken: Long, sessionId: Int, reason: CameraInterruptionReason) {
            synchronized(stateLock) {
                if (disposed) return
                recordLocked("event", "session #$sessionId interrupted: ${reason.name}", "EVENT")
            }
            notifyChanged()
        }

        override fun onThermalStateChanged(state: CameraThermalState) {
            synchronized(stateLock) {
                if (disposed) return
                recordLocked("event", "thermal -> ${state.name}", "EVENT")
            }
            notifyChanged()
        }

        override fun onRecordingProgress(targetToken: Long, sessionId: Int, durationMs: Long, bytesWritten: Long) {
            synchronized(stateLock) {
                if (disposed) return
                recordLocked("event", "rec #$sessionId ${durationMs}ms ${bytesWritten}B", "EVENT")
            }
            notifyChanged()
        }

        override fun onError(targetToken: Long, sessionId: Int, code: Int, message: String) {
            synchronized(stateLock) {
                if (disposed) return
                _lastError = "Event error($code): $message"
                recordLocked("event", "error #$sessionId code=$code $message", "ERR")
            }
            notifyChanged()
        }
    }

    init {
        host.events.observer = eventObserver
        refreshHardware()
    }

    fun refreshHardware() {
        if (isDisposed) return
        try {
            val includeAud = synchronized(stateLock) { _includeAudio }
            val caps = host.capabilities(SURFACE_TOKEN)
            val perm = host.checkPermission(SURFACE_TOKEN, includeAud)
            val listed = host.listDevices(SURFACE_TOKEN)
            val selIdx = synchronized(stateLock) {
                if (listed.isEmpty()) 0 else _selectedDeviceIndex.coerceIn(0, listed.lastIndex)
            }
            val fmts = if (listed.isEmpty()) {
                emptyList()
            } else {
                runCatching { host.listFormats(SURFACE_TOKEN, listed[selIdx].id) }.getOrDefault(emptyList())
            }
            synchronized(stateLock) {
                _capabilities = caps
                _permissionState = perm
                _devices = listed
                _selectedDeviceIndex = selIdx
                _formats = fmts
                _lastError = null
                _lastStatusCode = WireCodec.ModStatus.OK.code
                _lastOperation = "Hardware: ${listed.size} device(s), ${fmts.size} format(s), perm=${perm.name}"
                recordLocked("refresh", "hasCam=${caps.hasCamera} devs=${listed.size} perm=${perm.name}", "OK")
            }
            notifyChanged()
        } catch (e: WireCodec.DirectException) {
            recordFailure("refresh", e.statusCode(), e.message ?: "DirectException")
        }
    }

    fun switchDevice() {
        if (isDisposed) return
        val nextDev = synchronized(stateLock) {
            if (_devices.isEmpty()) return recordFailure("switchDevice", WireCodec.ModStatus.NOT_FOUND.code, "no devices")
            _selectedDeviceIndex = (_selectedDeviceIndex + 1) % _devices.size
            _devices[_selectedDeviceIndex]
        }
        val fmts = runCatching { host.listFormats(SURFACE_TOKEN, nextDev.id) }.getOrDefault(emptyList())
        synchronized(stateLock) {
            _formats = fmts
            _lastError = null
            _lastStatusCode = WireCodec.ModStatus.OK.code
            _lastOperation = "Selected ${nextDev.name} (${fmts.size} format(s))"
            recordLocked("switchDevice", "${nextDev.id} (${nextDev.position.name})", "OK")
        }
        notifyChanged()
    }

    fun openSession(): Int? {
        if (isDisposed) return null
        val existing = synchronized(stateLock) { _sessionId }
        if (existing != 0) return existing
        val dev = selectedDevice
        val includeAud = synchronized(stateLock) { _includeAudio }
        val config = CameraSessionConfig(
            deviceId = dev?.id ?: "",
            enablePhoto = true,
            enableVideo = true,
            enableAudio = includeAud,
            zoom = dev?.neutralZoom?.takeIf { it > 0f } ?: 1.0f,
            active = true,
        )
        var openedId: Int? = null
        host.openSession(SURFACE_TOKEN, allocateRequestId(), config) { status, sid ->
            if (status == WireCodec.ModStatus.OK.code && sid != null) {
                openedId = sid
                synchronized(stateLock) {
                    _sessionId = sid
                    _sessionState = CameraSessionState.Active
                    _previewSpec = _previewSpec.copy(sessionId = sid)
                    _zoom = host.currentZoomOf(sid) ?: config.zoom
                    _lastError = null
                    _lastStatusCode = status
                    _lastOperation = "Opened session #$sid"
                    recordLocked("openSession", "sid=$sid dev=${dev?.id ?: "auto"}", "OK")
                }
                notifyChanged()
            } else {
                recordFailure("openSession", status, ShowcaseProbes.statusName(status))
            }
        }
        return openedId
    }

    fun closeSession(): Boolean {
        if (isDisposed) return false
        val sid = synchronized(stateLock) { _sessionId }
        return try {
            host.closeSession(SURFACE_TOKEN, sid)
            synchronized(stateLock) {
                _sessionId = 0
                _sessionState = CameraSessionState.Idle
                _previewSpec = _previewSpec.copy(sessionId = 0)
                _lastError = null
                _lastStatusCode = WireCodec.ModStatus.OK.code
                _lastOperation = "Closed session #$sid"
                recordLocked("closeSession", "sid=$sid", "OK")
            }
            notifyChanged()
            true
        } catch (e: WireCodec.DirectException) {
            recordFailure("closeSession", e.statusCode(), e.message ?: ShowcaseProbes.statusName(e.statusCode()))
            false
        }
    }

    fun setFit(fit: Int) {
        synchronized(stateLock) {
            _previewSpec = _previewSpec.copy(fit = fit)
            _lastOperation = "Preview fit: ${ShowcaseProbes.fitLabel(fit)} (${_previewSpec.toPreviewViewScaleType().name})"
            recordLocked("previewFit", ShowcaseProbes.fitLabel(fit), "OK")
        }
        notifyChanged()
    }

    fun setMirror(mirror: Int) {
        synchronized(stateLock) {
            _previewSpec = _previewSpec.copy(mirror = mirror)
            _lastOperation = "Preview mirror: ${ShowcaseProbes.mirrorLabel(mirror)}"
            recordLocked("previewMirror", ShowcaseProbes.mirrorLabel(mirror), "OK")
        }
        notifyChanged()
    }

    fun setOrientationLock(lock: Int) {
        synchronized(stateLock) {
            _previewSpec = _previewSpec.copy(orientationLock = lock)
            _lastOperation = "Orientation lock: ${ShowcaseProbes.orientationLabel(lock)}"
            recordLocked("previewOrientation", ShowcaseProbes.orientationLabel(lock), "OK")
        }
        notifyChanged()
    }

    fun setSampling(sampling: Int) {
        synchronized(stateLock) {
            _previewSpec = _previewSpec.copy(sampling = sampling)
            _lastOperation = "Preview sampling: ${ShowcaseProbes.samplingLabel(sampling)}"
            recordLocked("previewSampling", ShowcaseProbes.samplingLabel(sampling), "OK")
        }
        notifyChanged()
    }

    fun restorePreviewSpec(fit: Int, mirror: Int, orientationLock: Int, sampling: Int) {
        synchronized(stateLock) {
            _previewSpec = _previewSpec.copy(
                fit = fit,
                mirror = mirror,
                orientationLock = orientationLock,
                sampling = sampling,
            )
        }
    }

    fun setZoom(target: Float): Boolean {
        if (isDisposed) return false
        val sid = synchronized(stateLock) { _sessionId }
        return try {
            host.setZoom(SURFACE_TOKEN, sid, target)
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

    fun setExposureBias(ev: Float): Boolean {
        if (isDisposed) return false
        val sid = synchronized(stateLock) { _sessionId }
        return try {
            host.setExposureBias(SURFACE_TOKEN, sid, ev)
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

    fun setTorch(mode: CameraTorchMode): Boolean {
        if (isDisposed) return false
        val sid = synchronized(stateLock) { _sessionId }
        return try {
            host.setTorch(SURFACE_TOKEN, sid, mode)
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

    fun focusCenter(): Boolean {
        if (isDisposed) return false
        val sid = synchronized(stateLock) { _sessionId }
        return try {
            host.focusPoint(SURFACE_TOKEN, sid, 0.5f, 0.5f)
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

    fun setWhiteBalance(mode: CameraWhiteBalanceMode, temperatureK: Float = 5600f, tint: Float = 0f): Boolean {
        if (isDisposed) return false
        val sid = synchronized(stateLock) { _sessionId }
        return try {
            host.setWhiteBalance(SURFACE_TOKEN, sid, mode, temperatureK, tint)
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

    fun set3aLock(af: Boolean, ae: Boolean, awb: Boolean): Boolean {
        if (isDisposed) return false
        val sid = synchronized(stateLock) { _sessionId }
        return try {
            host.set3aLock(SURFACE_TOKEN, sid, af, ae, awb)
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

    fun runValidationProbe(probe: ValidationProbe): Int {
        if (isDisposed) return WireCodec.ModStatus.NULL_HANDLE.code
        val code = ShowcaseProbes.invoke(probe, host, SURFACE_TOKEN, ::allocateRequestId)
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

    fun runAllValidationProbes(): Boolean {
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

    fun clearLog() {
        synchronized(stateLock) {
            _events.clear()
            _lastError = null
            _lastOperation = "Cleared log"
        }
        notifyChanged()
    }

    fun dispose() {
        synchronized(stateLock) {
            if (disposed) return
            disposed = true
            _onChanged = null
            _sessionId = 0
            _sessionState = CameraSessionState.Closed
            _previewSpec = _previewSpec.copy(sessionId = 0)
        }
        host.events.observer = null
        host.onSurfaceTeardown(SURFACE_TOKEN)
        host.close()
    }

    private fun allocateRequestId(): Long = synchronized(stateLock) { nextRequestId++ }

    private fun notifyChanged() {
        val cb = synchronized(stateLock) { if (disposed) null else _onChanged }
        cb?.invoke()
    }

    private fun recordFailure(action: String, code: Int, message: String) {
        synchronized(stateLock) {
            _lastStatusCode = code
            _lastError = "$action: ${ShowcaseProbes.statusName(code)} ($code) — $message"
            _lastOperation = "$action failed (${ShowcaseProbes.statusName(code)})"
            recordLocked(action, "status=$code ($message)", "ERR")
        }
        notifyChanged()
    }

    private fun recordLocked(action: String, detail: String, status: String) {
        if (_events.size >= MAX_LOG_ENTRIES) {
            _events.removeLast()
        }
        _events.addFirst(LogEntry(nextSeq++, action, detail, status))
    }

    companion object {
        const val SURFACE_TOKEN = 1L
        private const val MAX_LOG_ENTRIES = 50
    }
}
