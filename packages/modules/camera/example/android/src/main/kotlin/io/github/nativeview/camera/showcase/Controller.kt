package io.github.nativeview.camera.showcase

import android.content.Context
import io.github.nativeview.camera.AndroidCameraHost
import io.github.nativeview.camera.CameraEventObserver
import io.github.nativeview.camera.CameraPreviewSpec
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.BarcodeDetected
import io.github.nativeview.hybrid.BarcodeFormat
import io.github.nativeview.hybrid.BarcodeScanConfig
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
import io.github.nativeview.showcase.BoundedLog
import io.github.nativeview.showcase.LogEntry
import io.github.nativeview.showcase.record
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Interactive state holder driving live [AndroidCameraHost], single-source
 * [io.github.nativeview.camera.CameraPolicySupport] / [io.github.nativeview.hybrid.NvCameraPolicy],
 * and [CameraPreviewSpec].
 */
class ShowcaseController(
    context: Context,
    hostOverride: AndroidCameraHost? = null,
) {
    internal val stateLock = Any()
    internal val log = BoundedLog<LogEntry>(MAX_LOG_ENTRIES)
    private var nextRequestId = 1L
    internal var disposed = false
    private var initialized = false
    private var refreshingHardware = false
    private var refreshPending = false
    private var _isOpeningSession = false
    private var _activeSwitchRequestId = 0L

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

    internal var _permissionState: CameraPermissionState = CameraPermissionState.NotDetermined
    val permissionState: CameraPermissionState
        get() = synchronized(stateLock) { _permissionState }

    private var _includeAudio: Boolean = false
    var includeAudio: Boolean
        get() = synchronized(stateLock) { _includeAudio }
        set(value) {
            synchronized(stateLock) { _includeAudio = value }
            refreshHardware()
        }

    private var _barcodeScanEnabled: Boolean = false
    var barcodeScanEnabled: Boolean
        get() = synchronized(stateLock) { _barcodeScanEnabled }
        set(value) {
            synchronized(stateLock) { _barcodeScanEnabled = value }
            notifyChanged()
        }

    private var _lastBarcode: String? = null
    val lastBarcode: String?
        get() = synchronized(stateLock) { _lastBarcode }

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

    internal var _sessionId: Int = 0
    val sessionId: Int
        get() = synchronized(stateLock) { _sessionId }

    private var _sessionState: CameraSessionState = CameraSessionState.Idle
    val sessionState: CameraSessionState
        get() = synchronized(stateLock) { _sessionState }

    val isOpeningSession: Boolean
        get() = synchronized(stateLock) { _isOpeningSession }

    val isSwitchingDevice: Boolean
        get() = synchronized(stateLock) { _activeSwitchRequestId != 0L }

    internal var _previewSpec: CameraPreviewSpec = CameraPreviewSpec()
    val previewSpec: CameraPreviewSpec
        get() = synchronized(stateLock) { _previewSpec }

    internal var _zoom: Float = 1.0f
    val zoom: Float
        get() = synchronized(stateLock) { _zoom }

    internal var _exposureBias: Float = 0.0f
    val exposureBias: Float
        get() = synchronized(stateLock) { _exposureBias }

    internal var _torchMode: CameraTorchMode = CameraTorchMode.Off
    val torchMode: CameraTorchMode
        get() = synchronized(stateLock) { _torchMode }

    internal var _wbMode: CameraWhiteBalanceMode = CameraWhiteBalanceMode.Auto
    val wbMode: CameraWhiteBalanceMode
        get() = synchronized(stateLock) { _wbMode }

    internal var _wbTempK: Float = 5600f
    val wbTempK: Float
        get() = synchronized(stateLock) { _wbTempK }

    internal var _lockAf: Boolean = false
    internal var _lockAe: Boolean = false
    internal var _lockAwb: Boolean = false
    val lockAf: Boolean get() = synchronized(stateLock) { _lockAf }
    val lockAe: Boolean get() = synchronized(stateLock) { _lockAe }
    val lockAwb: Boolean get() = synchronized(stateLock) { _lockAwb }

    internal var _lastOperation: String = "Ready"
    val lastOperation: String
        get() = synchronized(stateLock) { _lastOperation }

    internal var _lastError: String? = null
    val lastError: String?
        get() = synchronized(stateLock) { _lastError }

    internal var _lastStatusCode: Int = WireCodec.ModStatus.OK.code
    val lastStatusCode: Int
        get() = synchronized(stateLock) { _lastStatusCode }

    val events: List<LogEntry>
        get() = synchronized(stateLock) { log.snapshot }

    val isDisposed: Boolean
        get() = synchronized(stateLock) { disposed }

    private val eventObserver = object : CameraEventObserver {
        override fun onDeviceListChanged() {
            val shouldRefresh = synchronized(stateLock) {
                if (disposed) return
                log.record("event", "deviceListChanged", "EVENT")
                if (refreshingHardware || !initialized) {
                    refreshPending = true
                    false
                } else {
                    true
                }
            }
            if (shouldRefresh) {
                refreshHardware()
            } else {
                notifyChanged()
            }
        }

        override fun onSessionStateChanged(targetToken: Long, sessionId: Int, state: CameraSessionState) {
            synchronized(stateLock) {
                if (disposed) return
                if (sessionId == _sessionId) {
                    _sessionState = state
                    if (state == CameraSessionState.Closed) {
                        _sessionId = 0
                        _activeSwitchRequestId = 0L
                        _previewSpec = _previewSpec.copy(sessionId = 0)
                    }
                }
                log.record("event", "session #$sessionId -> ${state.name}", "EVENT")
            }
            notifyChanged()
        }

        override fun onInterrupted(targetToken: Long, sessionId: Int, reason: CameraInterruptionReason) {
            synchronized(stateLock) {
                if (disposed) return
                log.record("event", "session #$sessionId interrupted: ${reason.name}", "EVENT")
            }
            notifyChanged()
        }

        override fun onThermalStateChanged(state: CameraThermalState) {
            synchronized(stateLock) {
                if (disposed) return
                log.record("event", "thermal -> ${state.name}", "EVENT")
            }
            notifyChanged()
        }

        override fun onRecordingProgress(targetToken: Long, sessionId: Int, durationMs: Long, bytesWritten: Long) {
            synchronized(stateLock) {
                if (disposed) return
                log.record("event", "rec #$sessionId ${durationMs}ms ${bytesWritten}B", "EVENT")
            }
            notifyChanged()
        }

        override fun onError(targetToken: Long, sessionId: Int, code: Int, message: String) {
            synchronized(stateLock) {
                if (disposed) return
                _lastError = "Event error($code): $message"
                log.record("event", "error #$sessionId code=$code $message", "ERR")
            }
            notifyChanged()
        }

        override fun onBarcodeDetected(targetToken: Long, barcode: BarcodeDetected) {
            synchronized(stateLock) {
                if (disposed) return
                _lastBarcode = "${barcode.format.name}: ${barcode.value}"
                log.record("barcode", "${barcode.format.name} val='${barcode.value}'", "OK")
            }
            notifyChanged()
        }
    }

    private data class RefreshSelectionSnapshot(
        val sessionId: Int,
        val selectedDeviceId: String?,
        val selectedDeviceIndex: Int,
        val switchRequestId: Long,
    )

    init {
        host.events.observer = eventObserver
        refreshHardware()
        val needsFollowUp = synchronized(stateLock) {
            initialized = true
            val pending = refreshPending && !disposed
            refreshPending = false
            pending
        }
        if (needsFollowUp) {
            refreshHardware()
        }
    }

    fun refreshHardware() {
        var includeAud = synchronized(stateLock) {
            if (disposed) return
            if (refreshingHardware) {
                refreshPending = true
                return
            }
            refreshingHardware = true
            refreshPending = false
            _includeAudio
        }
        while (true) {
            try {
                val caps = host.capabilities(SURFACE_TOKEN)
                val perm = host.checkPermission(SURFACE_TOKEN, includeAud)
                val listed = host.listDevices(SURFACE_TOKEN)
                val snap = synchronized(stateLock) {
                    RefreshSelectionSnapshot(
                        sessionId = _sessionId,
                        selectedDeviceId = _devices.getOrNull(_selectedDeviceIndex)?.id,
                        selectedDeviceIndex = _selectedDeviceIndex,
                        switchRequestId = _activeSwitchRequestId,
                    )
                }
                val targetId = (if (snap.sessionId != 0) host.deviceOf(snap.sessionId)?.id else null)
                    ?: snap.selectedDeviceId
                val selIdx = if (listed.isEmpty()) {
                    0
                } else {
                    val matched = if (targetId != null) listed.indexOfFirst { it.id == targetId } else -1
                    if (matched >= 0) matched else 0
                }
                val fmts = if (listed.isEmpty()) {
                    emptyList()
                } else {
                    runCatching { host.listFormats(SURFACE_TOKEN, listed[selIdx].id) }.getOrDefault(emptyList())
                }
                var shouldNotify = false
                var nextIncludeAud: Boolean? = null
                synchronized(stateLock) {
                    if (!disposed) {
                        val curSelectedId = _devices.getOrNull(_selectedDeviceIndex)?.id
                        val selectionChanged = _sessionId != snap.sessionId ||
                            _activeSwitchRequestId != snap.switchRequestId ||
                            _selectedDeviceIndex != snap.selectedDeviceIndex ||
                            curSelectedId != snap.selectedDeviceId
                        if (selectionChanged) {
                            refreshPending = true
                        } else {
                            _capabilities = caps
                            _permissionState = perm
                            _devices = listed
                            _selectedDeviceIndex = selIdx
                            _formats = fmts
                            _lastError = null
                            _lastStatusCode = WireCodec.ModStatus.OK.code
                            _lastOperation = "Hardware: ${listed.size} device(s), ${fmts.size} format(s), perm=${perm.name}"
                            log.record("refresh", "hasCam=${caps.hasCamera} devs=${listed.size} perm=${perm.name}", "OK")
                            shouldNotify = true
                        }
                    }
                    if (refreshPending && !disposed) {
                        refreshPending = false
                        nextIncludeAud = _includeAudio
                    } else {
                        refreshPending = false
                        refreshingHardware = false
                    }
                }
                if (shouldNotify) notifyChanged()
                if (nextIncludeAud == null) return
                includeAud = nextIncludeAud!!
            } catch (e: DirectException) {
                var nextIncludeAud: Boolean? = null
                synchronized(stateLock) {
                    if (refreshPending && !disposed) {
                        refreshPending = false
                        nextIncludeAud = _includeAudio
                    } else {
                        refreshPending = false
                        refreshingHardware = false
                    }
                }
                if (!isDisposed) {
                    recordFailure("refresh", e.statusCode(), e.message ?: "DirectException")
                }
                if (nextIncludeAud == null) return
                includeAud = nextIncludeAud!!
            } catch (t: Throwable) {
                synchronized(stateLock) {
                    refreshPending = false
                    refreshingHardware = false
                }
                throw t
            }
        }
    }

    fun switchDevice() {
        val nextIndex: Int
        val nextDev: CameraDeviceInfo
        val activeSid: Int
        val includeAud: Boolean
        val switchReqId: Long
        synchronized(stateLock) {
            if (disposed || _isOpeningSession || _activeSwitchRequestId != 0L) return
            if (_devices.isEmpty()) {
                // Release lock via early return after recording outside lock.
                nextIndex = -1
                nextDev = CameraDeviceInfo()
                activeSid = 0
                includeAud = false
                switchReqId = 0L
            } else {
                nextIndex = (_selectedDeviceIndex + 1) % _devices.size
                nextDev = _devices[nextIndex]
                activeSid = _sessionId
                includeAud = _includeAudio
                if (activeSid == 0) {
                    _selectedDeviceIndex = nextIndex
                    switchReqId = 0L
                } else {
                    switchReqId = nextRequestId++
                    _activeSwitchRequestId = switchReqId
                }
            }
        }
        if (nextIndex < 0) {
            recordFailure("switchDevice", WireCodec.ModStatus.NOT_FOUND.code, "no devices")
            return
        }

        if (activeSid == 0) {
            val fmts = runCatching { host.listFormats(SURFACE_TOKEN, nextDev.id) }.getOrDefault(emptyList())
            val updated = synchronized(stateLock) {
                if (disposed || _sessionId != 0 || _devices.getOrNull(_selectedDeviceIndex)?.id != nextDev.id) {
                    false
                } else {
                    _formats = fmts
                    _zoom = nextDev.neutralZoom.takeIf { it > 0f } ?: 1.0f
                    _lastError = null
                    _lastStatusCode = WireCodec.ModStatus.OK.code
                    _lastOperation = "Selected ${nextDev.name} (${fmts.size} format(s))"
                    log.record("switchDevice", "${nextDev.id} (${nextDev.position.name})", "OK")
                    true
                }
            }
            if (updated) notifyChanged()
            return
        }

        val config = makeSessionConfig(nextDev, includeAud)
        val callbackEntered = AtomicBoolean(false)
        try {
            host.configureSession(SURFACE_TOKEN, switchReqId, activeSid, config) { status ->
                callbackEntered.set(true)
                if (status == WireCodec.ModStatus.OK.code) {
                    val actualZoom = host.currentZoomOf(activeSid) ?: config.zoom
                    val fmts = runCatching { host.listFormats(SURFACE_TOKEN, nextDev.id) }.getOrDefault(emptyList())
                    val applied = synchronized(stateLock) {
                        if (disposed || _sessionId != activeSid || _activeSwitchRequestId != switchReqId) {
                            false
                        } else {
                            _activeSwitchRequestId = 0L
                            val idx = _devices.indexOfFirst { it.id == nextDev.id }
                            _selectedDeviceIndex = if (idx >= 0) {
                                idx
                            } else if (_devices.isNotEmpty()) {
                                nextIndex.coerceIn(0, _devices.lastIndex)
                            } else {
                                0
                            }
                            _formats = fmts
                            _zoom = actualZoom
                            _lastError = null
                            _lastStatusCode = status
                            _lastOperation = "Switched session #$activeSid to ${nextDev.name}"
                            log.record("switchDevice", "sid=$activeSid dev=${nextDev.id}", "OK")
                            true
                        }
                    }
                    if (applied) notifyChanged()
                } else {
                    val shouldRecord = synchronized(stateLock) {
                        if (disposed || _sessionId != activeSid || _activeSwitchRequestId != switchReqId) {
                            false
                        } else {
                            _activeSwitchRequestId = 0L
                            true
                        }
                    }
                    if (shouldRecord) {
                        recordFailure("switchDevice", status, ShowcaseProbes.statusName(status))
                    }
                }
            }
        } catch (t: Throwable) {
            if (!callbackEntered.compareAndSet(false, true)) throw t
            synchronized(stateLock) {
                if (_activeSwitchRequestId == switchReqId) {
                    _activeSwitchRequestId = 0L
                }
            }
            if (t is DirectException) {
                recordFailure("switchDevice", t.statusCode(), t.message ?: ShowcaseProbes.statusName(t.statusCode()))
                return
            }
            throw t
        }
    }

    fun openSession(onDone: ((Int?) -> Unit)? = null) {
        var immediateDone = false
        var immediateResult: Int? = null
        var dev: CameraDeviceInfo? = null
        var includeAud = false
        synchronized(stateLock) {
            if (disposed || _isOpeningSession) {
                immediateDone = true
                immediateResult = null
            } else if (_sessionId != 0) {
                immediateDone = true
                immediateResult = _sessionId
            } else {
                _isOpeningSession = true
                dev = if (_devices.isEmpty()) null else _devices[_selectedDeviceIndex.coerceIn(0, _devices.lastIndex)]
                includeAud = _includeAudio
            }
        }
        if (immediateDone) {
            onDone?.invoke(immediateResult)
            return
        }

        val config = makeSessionConfig(dev, includeAud)
        val callbackEntered = AtomicBoolean(false)
        try {
            host.openSession(SURFACE_TOKEN, allocateRequestId(), config) { status, sid ->
                callbackEntered.set(true)
                val actualZoom = if (status == WireCodec.ModStatus.OK.code && sid != null) {
                    host.currentZoomOf(sid) ?: config.zoom
                } else {
                    config.zoom
                }
                var leakSidToClose: Int? = null
                var opened = false
                var failed = false
                synchronized(stateLock) {
                    _isOpeningSession = false
                    if (disposed) {
                        if (status == WireCodec.ModStatus.OK.code && sid != null) {
                            leakSidToClose = sid
                        }
                    } else if (status == WireCodec.ModStatus.OK.code && sid != null) {
                        _sessionId = sid
                        _sessionState = CameraSessionState.Active
                        _previewSpec = _previewSpec.copy(sessionId = sid)
                        _zoom = actualZoom
                        _lastError = null
                        _lastStatusCode = status
                        _lastOperation = "Opened session #$sid"
                        log.record("openSession", "sid=$sid dev=${dev?.id ?: "auto"}", "OK")
                        opened = true
                    } else {
                        failed = true
                    }
                }
                if (leakSidToClose != null) {
                    runCatching { host.closeSession(SURFACE_TOKEN, leakSidToClose!!) }
                    onDone?.invoke(null)
                    return@openSession
                }
                if (opened) {
                    notifyChanged()
                    onDone?.invoke(sid)
                } else if (failed) {
                    recordFailure("openSession", status, ShowcaseProbes.statusName(status))
                    onDone?.invoke(null)
                } else {
                    onDone?.invoke(null)
                }
            }
        } catch (t: Throwable) {
            if (!callbackEntered.compareAndSet(false, true)) throw t
            synchronized(stateLock) { _isOpeningSession = false }
            if (t is DirectException) {
                recordFailure("openSession", t.statusCode(), t.message ?: ShowcaseProbes.statusName(t.statusCode()))
                onDone?.invoke(null)
                return
            }
            throw t
        }
    }

    fun closeSession(): Boolean {
        val sid = synchronized(stateLock) {
            if (disposed) return false
            _sessionId
        }
        return try {
            host.closeSession(SURFACE_TOKEN, sid)
            val updated = synchronized(stateLock) {
                if (disposed) {
                    false
                } else {
                    if (_sessionId == sid || _sessionId == 0) {
                        _sessionId = 0
                        _activeSwitchRequestId = 0L
                        _sessionState = CameraSessionState.Idle
                        _previewSpec = _previewSpec.copy(sessionId = 0)
                    }
                    _lastError = null
                    _lastStatusCode = WireCodec.ModStatus.OK.code
                    _lastOperation = "Closed session #$sid"
                    log.record("closeSession", "sid=$sid", "OK")
                    true
                }
            }
            if (updated) notifyChanged()
            updated
        } catch (e: DirectException) {
            recordFailure("closeSession", e.statusCode(), e.message ?: ShowcaseProbes.statusName(e.statusCode()))
            false
        }
    }

    fun dispose() {
        synchronized(stateLock) {
            if (disposed) return
            disposed = true
            refreshPending = false
            _isOpeningSession = false
            _activeSwitchRequestId = 0L
            _onChanged = null
            _sessionId = 0
            _sessionState = CameraSessionState.Closed
            _previewSpec = _previewSpec.copy(sessionId = 0)
        }
        host.events.observer = null
        host.onSurfaceTeardown(SURFACE_TOKEN)
        host.close()
    }

    private fun makeSessionConfig(dev: CameraDeviceInfo?, includeAud: Boolean) = CameraSessionConfig(
        deviceId = dev?.id ?: "",
        enablePhoto = true,
        enableVideo = true,
        enableAudio = includeAud,
        zoom = dev?.neutralZoom?.takeIf { it > 0f } ?: 1.0f,
        active = true,
        barcodeScan = BarcodeScanConfig(
            enabled = barcodeScanEnabled,
            formats = listOf(BarcodeFormat.Qr),
            throttleMs = 250,
        ),
    )

    internal fun allocateRequestId(): Long = synchronized(stateLock) { nextRequestId++ }

    internal fun notifyChanged() {
        val cb = synchronized(stateLock) { if (disposed) null else _onChanged }
        cb?.invoke()
    }

    internal fun recordFailure(action: String, code: Int, message: String) {
        synchronized(stateLock) {
            if (disposed) return
            _lastStatusCode = code
            _lastError = "$action: ${ShowcaseProbes.statusName(code)} ($code) — $message"
            _lastOperation = "$action failed (${ShowcaseProbes.statusName(code)})"
            log.record(action, "status=$code ($message)", "ERR")
        }
        notifyChanged()
    }

    companion object {
        const val SURFACE_TOKEN = 1L
        private const val MAX_LOG_ENTRIES = 50
    }
}
