package io.github.nativeview.appscene.showcase

import android.app.Activity
import android.content.Context
import io.github.nativeview.appscene.AndroidAppSceneHost
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AppPresence
import io.github.nativeview.hybrid.AppSceneCapabilities
import io.github.nativeview.hybrid.DisplayInfo
import io.github.nativeview.hybrid.SceneState
import io.github.nativeview.hybrid.ScreenRect
import io.github.nativeview.hybrid.SurfaceLifecycleKind
import io.github.nativeview.hybrid.SurfaceOpenSpec
import io.github.nativeview.hybrid.SurfaceRole

/**
 * Interactive state holder driving the real [AndroidAppSceneHost] and single-source
 * [io.github.nativeview.hybrid.NvAppSceneSurfacePolicy] validation limits.
 */
class ShowcaseController(
    context: Context,
    activity: Activity? = context as? Activity,
) {
    private val stateLock = Any()
    private val _events = ArrayDeque<LogEntry>()
    private val _surfaces = LinkedHashMap<Int, TrackedSurface>()
    private val _lifecycleHistory = ArrayList<Pair<Int, SurfaceLifecycleKind>>()
    private val _stateHistory = ArrayList<Pair<Int, SceneState>>()
    private var nextSeq = 1
    private var boundsBumpCount = 0
    private var disposed = false

    val host: AndroidAppSceneHost

    private var _onChanged: (() -> Unit)? = null
    var onChanged: (() -> Unit)?
        get() = synchronized(stateLock) { _onChanged }
        set(value) {
            synchronized(stateLock) {
                _onChanged = if (disposed) null else value
            }
        }

    private var _capabilities: AppSceneCapabilities = AppSceneCapabilities()
    val capabilities: AppSceneCapabilities
        get() = synchronized(stateLock) { _capabilities }

    private var _displays: List<DisplayInfo> = emptyList()
    val displays: List<DisplayInfo>
        get() = synchronized(stateLock) { _displays }

    private var _selectedSurfaceId: Int? = null
    var selectedSurfaceId: Int?
        get() = synchronized(stateLock) { _selectedSurfaceId ?: _surfaces.keys.firstOrNull() }
        set(value) = synchronized(stateLock) { _selectedSurfaceId = value }

    private var _vetoCloseRequests: Boolean = false
    var vetoCloseRequests: Boolean
        get() = synchronized(stateLock) { _vetoCloseRequests }
        set(value) = synchronized(stateLock) { _vetoCloseRequests = value }

    private var _autoRespondCloseRequests: Boolean = true
    var autoRespondCloseRequests: Boolean
        get() = synchronized(stateLock) { _autoRespondCloseRequests }
        set(value) = synchronized(stateLock) { _autoRespondCloseRequests = value }

    private var _lastOperation: String = "Ready"
    val lastOperation: String
        get() = synchronized(stateLock) { _lastOperation }

    private var _lastError: String? = null
    val lastError: String?
        get() = synchronized(stateLock) { _lastError }

    private var _lastErrorStatus: Int? = null
    val lastErrorStatus: Int?
        get() = synchronized(stateLock) { _lastErrorStatus }

    val surfaces: List<TrackedSurface>
        get() = synchronized(stateLock) { _surfaces.values.toList() }

    val selectedSurface: TrackedSurface?
        get() = synchronized(stateLock) {
            val sid = _selectedSurfaceId
            if (sid != null && _surfaces.containsKey(sid)) _surfaces[sid] else _surfaces.values.firstOrNull()
        }

    val events: List<LogEntry>
        get() = synchronized(stateLock) { _events.toList() }

    val lifecycleEvents: List<Pair<Int, SurfaceLifecycleKind>>
        get() = synchronized(stateLock) { _lifecycleHistory.toList() }

    val stateEvents: List<Pair<Int, SceneState>>
        get() = synchronized(stateLock) { _stateHistory.toList() }

    init {
        host = AndroidAppSceneHost(
            context = context,
            activity = activity,
            lifecycleEmitter = { _, surfaceId, kind -> onHostLifecycle(surfaceId, kind) },
            stateEmitter = { _, surfaceId, state -> onHostState(surfaceId, state) },
        )
        refreshCapabilitiesAndDisplays()
    }

    fun refreshCapabilitiesAndDisplays() {
        try {
            val caps = host.capabilities(SURFACE_TOKEN)
            val disp = host.listDisplays(SURFACE_TOKEN)
            synchronized(stateLock) {
                _capabilities = caps
                _displays = disp
                _lastError = null
                _lastErrorStatus = null
                _lastOperation = "Refreshed capabilities & ${disp.size} display(s)"
                recordLocked(
                    "refresh",
                    "multi=${caps.supportsMultiSurface} sheet=${caps.supportsSheet} pip=${caps.supportsPip} displays=${disp.size}",
                    "OK",
                )
            }
            notifyChanged()
        } catch (e: WireCodec.DirectException) {
            recordFailure("refresh", e.statusCode(), e.message ?: "DirectException")
        } catch (e: Exception) {
            recordFailure("refresh", WireCodec.ModStatus.INTERNAL_ERROR.code, e.message ?: "Error")
        }
    }

    fun setAppPresence(presence: AppPresence): Boolean {
        return try {
            host.setAppPresence(SURFACE_TOKEN, presence)
            synchronized(stateLock) {
                _lastError = null
                _lastErrorStatus = null
                _lastOperation = "setAppPresence(${presence.name})"
                recordLocked("setAppPresence", presence.name, "OK")
            }
            notifyChanged()
            true
        } catch (e: WireCodec.DirectException) {
            recordFailure("setAppPresence", e.statusCode(), e.message ?: "DirectException")
            false
        }
    }

    fun setAppBadge(label: String?): Boolean {
        val normalized = if (label.isNullOrEmpty()) null else label
        return try {
            host.setAppBadge(SURFACE_TOKEN, normalized)
            synchronized(stateLock) {
                _lastError = null
                _lastErrorStatus = null
                _lastOperation = if (normalized == null) {
                    "Cleared app badge"
                } else {
                    "Set app badge '$normalized' (count=${host.lastBadgeCount})"
                }
                recordLocked("setAppBadge", "label=${normalized ?: "<clear>"} count=${host.lastBadgeCount}", "OK")
            }
            notifyChanged()
            true
        } catch (e: WireCodec.DirectException) {
            recordFailure("setAppBadge", e.statusCode(), e.message ?: "DirectException")
            false
        }
    }

    fun openPrimary(): Int? = openSurface(ShowcasePresets.primarySpec())

    fun openSecondary(): Int? = openSurface(ShowcasePresets.secondarySpec())

    fun openSheet(hibernateOnDismiss: Boolean = false): Int? {
        val parentId = synchronized(stateLock) {
            _surfaces.values.firstOrNull { it.role == SurfaceRole.Primary }?.id ?: 1
        }
        return openSurface(ShowcasePresets.sheetSpec(parentId, hibernateOnDismiss = hibernateOnDismiss))
    }

    fun toggleSheet(hibernateOnDismiss: Boolean = true): Int? {
        val parentId = synchronized(stateLock) {
            _surfaces.values.firstOrNull { it.role == SurfaceRole.Primary }?.id ?: 1
        }
        return toggleSurface(ShowcasePresets.sheetSpec(parentId, hibernateOnDismiss = hibernateOnDismiss))
    }

    fun openPip(): Int? = openSurface(ShowcasePresets.pipSpec())

    fun openSurface(spec: SurfaceOpenSpec): Int? {
        return try {
            val sid = host.openSurface(SURFACE_TOKEN, spec)
            synchronized(stateLock) {
                upsertTrackedSurfaceLocked(sid, spec)
                _selectedSurfaceId = sid
                _lastError = null
                _lastErrorStatus = null
                _lastOperation = "Opened ${spec.role.name} '${spec.surfaceKey}' (#$sid)"
                recordLocked("openSurface", "sid=$sid role=${spec.role.name} key=${spec.surfaceKey}", "OK")
            }
            notifyChanged()
            sid
        } catch (e: WireCodec.DirectException) {
            recordFailure("openSurface(${spec.role.name})", e.statusCode(), e.message ?: "DirectException")
            null
        } catch (e: Exception) {
            recordFailure("openSurface(${spec.role.name})", WireCodec.ModStatus.INTERNAL_ERROR.code, e.message ?: "Error")
            null
        }
    }

    fun toggleSurface(spec: SurfaceOpenSpec): Int? {
        return try {
            val sid = host.toggleSurface(SURFACE_TOKEN, spec)
            synchronized(stateLock) {
                if (sid != null) {
                    upsertTrackedSurfaceLocked(sid, spec)
                    _selectedSurfaceId = sid
                    _lastOperation = "Toggled ON ${spec.role.name} '${spec.surfaceKey}' (#$sid)"
                    recordLocked("toggleSurface", "ON sid=$sid key=${spec.surfaceKey}", "OK")
                } else {
                    _lastOperation = "Toggled OFF ${spec.role.name} '${spec.surfaceKey}'"
                    recordLocked("toggleSurface", "OFF key=${spec.surfaceKey}", "OK")
                }
                _lastError = null
                _lastErrorStatus = null
            }
            notifyChanged()
            sid
        } catch (e: WireCodec.DirectException) {
            recordFailure("toggleSurface(${spec.role.name})", e.statusCode(), e.message ?: "DirectException")
            null
        }
    }

    fun focusSurface(surfaceId: Int): Boolean {
        return try {
            host.focusSurface(SURFACE_TOKEN, surfaceId)
            synchronized(stateLock) {
                _selectedSurfaceId = surfaceId
                _lastError = null
                _lastErrorStatus = null
                _lastOperation = "Focused surface #$surfaceId"
                recordLocked("focusSurface", "sid=$surfaceId", "OK")
            }
            notifyChanged()
            true
        } catch (e: WireCodec.DirectException) {
            recordFailure("focusSurface", e.statusCode(), e.message ?: "DirectException")
            false
        }
    }

    fun setSurfaceTitle(surfaceId: Int, title: String): Boolean {
        return try {
            host.setSurfaceTitle(SURFACE_TOKEN, surfaceId, title)
            synchronized(stateLock) {
                _surfaces[surfaceId]?.let { _surfaces[surfaceId] = it.copy(title = title) }
                _lastError = null
                _lastErrorStatus = null
                _lastOperation = "Updated title of #$surfaceId"
                recordLocked("setSurfaceTitle", "sid=$surfaceId title=$title", "OK")
            }
            notifyChanged()
            true
        } catch (e: WireCodec.DirectException) {
            recordFailure("setSurfaceTitle", e.statusCode(), e.message ?: "DirectException")
            false
        }
    }

    fun bumpSurfaceBounds(surfaceId: Int): Boolean {
        val step = synchronized(stateLock) {
            boundsBumpCount += 1
            (boundsBumpCount % 4) * 24f
        }
        val bounds = ScreenRect(x = 40f + step, y = 60f + step, width = 360f + step, height = 280f + step)
        return setSurfaceBounds(surfaceId, bounds)
    }

    fun setSurfaceBounds(surfaceId: Int, bounds: ScreenRect): Boolean {
        return try {
            host.setSurfaceBounds(SURFACE_TOKEN, surfaceId, bounds)
            synchronized(stateLock) {
                _surfaces[surfaceId]?.let { _surfaces[surfaceId] = it.copy(bounds = bounds) }
                _lastError = null
                _lastErrorStatus = null
                _lastOperation = "Updated bounds of #$surfaceId"
                recordLocked(
                    "setSurfaceBounds",
                    "sid=$surfaceId ${bounds.width.toInt()}x${bounds.height.toInt()}",
                    "OK",
                )
            }
            notifyChanged()
            true
        } catch (e: WireCodec.DirectException) {
            recordFailure("setSurfaceBounds", e.statusCode(), e.message ?: "DirectException")
            false
        }
    }

    fun setSurfaceState(surfaceId: Int, state: SceneState): Boolean {
        return try {
            host.setSurfaceState(SURFACE_TOKEN, surfaceId, state)
            synchronized(stateLock) {
                _surfaces[surfaceId]?.let { _surfaces[surfaceId] = it.copy(state = state) }
                _lastError = null
                _lastErrorStatus = null
                _lastOperation = "Set state of #$surfaceId to ${state.name}"
                recordLocked("setSurfaceState", "sid=$surfaceId state=${state.name}", "OK")
            }
            notifyChanged()
            true
        } catch (e: WireCodec.DirectException) {
            recordFailure("setSurfaceState", e.statusCode(), e.message ?: "DirectException")
            false
        }
    }

    fun closeSurface(surfaceId: Int, force: Boolean): Boolean {
        synchronized(stateLock) {
            recordLocked("closeSurface", "sid=$surfaceId force=$force", "REQ")
        }
        return try {
            host.closeSurface(SURFACE_TOKEN, surfaceId, force)
            synchronized(stateLock) {
                _lastError = null
                _lastErrorStatus = null
                if (force) {
                    _lastOperation = "Force-closed #$surfaceId"
                } else if (_surfaces.containsKey(surfaceId)) {
                    val surface = _surfaces[surfaceId]
                    if (surface?.closePending == true) {
                        _lastOperation = "Close requested for #$surfaceId"
                    } else if (surface?.state == SceneState.Hibernated) {
                        _lastOperation = "Hibernated #$surfaceId"
                    }
                }
            }
            notifyChanged()
            true
        } catch (e: WireCodec.DirectException) {
            recordFailure("closeSurface", e.statusCode(), e.message ?: "DirectException")
            false
        }
    }

    fun respondCloseRequest(surfaceId: Int, allow: Boolean): Boolean {
        return try {
            host.respondCloseRequest(SURFACE_TOKEN, surfaceId, allow)
            synchronized(stateLock) {
                if (!allow) {
                    _surfaces[surfaceId]?.let { _surfaces[surfaceId] = it.copy(closePending = false) }
                }
                _lastError = null
                _lastErrorStatus = null
                _lastOperation = if (allow) "Allowed close for #$surfaceId" else "Vetoed close for #$surfaceId"
                recordLocked("respondCloseRequest", "sid=$surfaceId allow=$allow", "OK")
            }
            notifyChanged()
            true
        } catch (e: WireCodec.DirectException) {
            recordFailure("respondCloseRequest", e.statusCode(), e.message ?: "DirectException")
            false
        }
    }

    fun runValidationProbe(probe: ValidationProbe): Int {
        return try {
            probe.invoke(host, SURFACE_TOKEN)
            synchronized(stateLock) {
                _lastErrorStatus = WireCodec.ModStatus.OK.code
                _lastError = "Probe ${probe.label} unexpectedly succeeded"
                _lastOperation = "Probe Failed: ${probe.label}"
                recordLocked("probe", "${probe.label} -> unexpectedly accepted", "FAIL")
            }
            notifyChanged()
            WireCodec.ModStatus.OK.code
        } catch (e: WireCodec.DirectException) {
            val code = e.statusCode()
            synchronized(stateLock) {
                _lastErrorStatus = code
                if (code == WireCodec.ModStatus.INVALID_ARG.code) {
                    _lastError = null
                    _lastOperation = "Probe Rejected (${probe.label}: INVALID_ARG)"
                    recordLocked("probe", "${probe.label} -> INVALID_ARG ($code)", "PASS")
                } else {
                    _lastError = "Probe ${probe.label} returned unexpected status=$code"
                    _lastOperation = "Probe Unexpected ($code)"
                    recordLocked("probe", "${probe.label} -> status=$code", "FAIL")
                }
            }
            notifyChanged()
            code
        }
    }

    fun runAllValidationProbes(): Boolean {
        for (probe in ValidationProbe.entries) {
            if (runValidationProbe(probe) != WireCodec.ModStatus.INVALID_ARG.code) {
                return false
            }
        }
        synchronized(stateLock) {
            _lastError = null
            _lastOperation = "All ${ValidationProbe.entries.size} policy probes rejected with INVALID_ARG"
        }
        notifyChanged()
        return true
    }

    fun clearLog() {
        synchronized(stateLock) {
            _events.clear()
            _lastError = null
            _lastErrorStatus = null
            _lastOperation = "Cleared log"
        }
        notifyChanged()
    }

    fun dispose() {
        synchronized(stateLock) {
            disposed = true
            _onChanged = null
            _surfaces.clear()
            _selectedSurfaceId = null
        }
        host.close()
    }

    private fun onHostLifecycle(surfaceId: Int, kind: SurfaceLifecycleKind): Int {
        var autoRespond: Pair<Boolean, Boolean>? = null
        val shouldNotify = synchronized(stateLock) {
            if (disposed) {
                false
            } else {
                _lifecycleHistory.add(surfaceId to kind)
                recordLocked("lifecycle", "sid=$surfaceId kind=${kind.name}", "EVENT")
                when (kind) {
                    SurfaceLifecycleKind.CloseRequested -> {
                        _surfaces[surfaceId]?.let { _surfaces[surfaceId] = it.copy(closePending = true) }
                        if (_autoRespondCloseRequests) {
                            autoRespond = true to _vetoCloseRequests
                        }
                    }
                    SurfaceLifecycleKind.Closed -> {
                        _surfaces.remove(surfaceId)
                        if (_selectedSurfaceId == surfaceId) {
                            _selectedSurfaceId = _surfaces.keys.firstOrNull()
                        }
                    }
                    SurfaceLifecycleKind.Hibernated -> {
                        _surfaces[surfaceId]?.let { _surfaces[surfaceId] = it.copy(state = SceneState.Hibernated) }
                    }
                    SurfaceLifecycleKind.Shown -> {
                        _surfaces[surfaceId]?.let { _surfaces[surfaceId] = it.copy(state = SceneState.Normal) }
                    }
                    else -> {}
                }
                true
            }
        }
        autoRespond?.let { (_, veto) ->
            respondCloseRequest(surfaceId, allow = !veto)
        }
        if (shouldNotify) notifyChanged()
        return WireCodec.ModStatus.OK.code
    }

    private fun onHostState(surfaceId: Int, state: SceneState): Int {
        val shouldNotify = synchronized(stateLock) {
            if (disposed) {
                false
            } else {
                _stateHistory.add(surfaceId to state)
                _surfaces[surfaceId]?.let { _surfaces[surfaceId] = it.copy(state = state) }
                recordLocked("stateChanged", "sid=$surfaceId state=${state.name}", "EVENT")
                true
            }
        }
        if (shouldNotify) notifyChanged()
        return WireCodec.ModStatus.OK.code
    }

    private fun notifyChanged() {
        val cb = synchronized(stateLock) { if (disposed) null else _onChanged }
        cb?.invoke()
    }

    private fun upsertTrackedSurfaceLocked(sid: Int, spec: SurfaceOpenSpec) {
        val existing = _surfaces[sid]
        _surfaces[sid] = if (existing != null) {
            existing.copy(state = SceneState.Normal, closePending = false)
        } else {
            TrackedSurface(
                id = sid,
                key = spec.surfaceKey,
                role = spec.role,
                title = spec.title,
                bounds = spec.initialBounds,
                state = SceneState.Normal,
                closePending = false,
                hibernateOnDismiss = spec.hibernateOnDismiss,
            )
        }
    }

    private fun recordFailure(action: String, code: Int, message: String) {
        synchronized(stateLock) {
            _lastErrorStatus = code
            _lastError = "status=$code ($message)"
            _lastOperation = "$action Failed ($code)"
            recordLocked(action, "status=$code: $message", "ERR($code)")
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
        private const val SURFACE_TOKEN = 1L
        private const val MAX_LOG_ENTRIES = 50
    }
}
