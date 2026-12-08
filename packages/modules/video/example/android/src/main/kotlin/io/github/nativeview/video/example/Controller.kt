package io.github.nativeview.video.example

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.view.ViewGroup
import android.widget.FrameLayout
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.VideoCapabilities
import io.github.nativeview.hybrid.VideoPlaybackSnapshot
import io.github.nativeview.hybrid.VideoPlaybackState
import io.github.nativeview.hybrid.VideoPlayerConfig
import io.github.nativeview.video.AndroidMediaBackend
import io.github.nativeview.video.AndroidVideoHost
import io.github.nativeview.video.MediaBackendFactory
import io.github.nativeview.video.SurfaceSizing
import io.github.nativeview.video.UriPolicy
import io.github.nativeview.video.VideoEventSink
import io.github.nativeview.video.VideoPlayerContainerView
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode
import java.util.Locale

class ShowcaseController(
    context: Context,
    initialDriverMode: DriverMode = DriverMode.Offline,
    private val surfaceToken: Long = DEFAULT_SURFACE_TOKEN,
    private val mediaFactoryOverride: MediaBackendFactory? = null,
) : VideoEventSink {

    private val appContext: Context = context.applicationContext ?: context
    private val mainHandler = Handler(Looper.getMainLooper())

    val eventSink: DetachableVideoEventSink = DetachableVideoEventSink(this)

    var driverMode: DriverMode = initialDriverMode
        private set
    var host: AndroidVideoHost = buildHost(initialDriverMode)
        private set
    var latestOfflineBackend: OfflineMediaBackend? = null
        private set
    var capabilities: VideoCapabilities? = null
        private set
    var activeSessionId: Int = 0
        private set
    var sourceUri: String = Presets.safeSources.first().uri
        private set
    var resizeMode: Int = VideoResizeMode.CONTAIN
        private set
    var controlsEnabled: Boolean = true
        private set
    var volume: Float = Presets.DEFAULT_VOLUME
        private set
    var muted: Boolean = false
        private set
    var looping: Boolean = false
        private set
    var playbackRate: Float = Presets.DEFAULT_RATE
        private set
    var allowBackgroundAudio: Boolean = false
        private set
    var progressIntervalMs: Int = Presets.DEFAULT_PROGRESS_INTERVAL_MS
        private set
    var snapshot: VideoPlaybackSnapshot? = null
        private set
    var lastOperation: String = "Ready"
        private set
    var lastError: String? = null
        private set
    var lastErrorStatus: Int? = null
        private set
    var eventCount: Int = 0
        private set
    var lastEvent: String = "(none)"
        private set
    var operationCount: Int = 0
        private set
    var isShutdown: Boolean = false
        private set
    var activePlayerView: VideoPlayerContainerView? = null
        private set

    private var stageContainer: FrameLayout? = null
    private var nextLogId: Int = 1
    private val history = ArrayDeque<String>(MAX_HISTORY)

    val logEntries: List<String>
        get() = history.toList()

    var onChanged: (() -> Unit)? = null

    private fun buildHost(mode: DriverMode): AndroidVideoHost {
        latestOfflineBackend = null
        val factory = mediaFactoryOverride ?: when (mode) {
            DriverMode.Offline -> MediaBackendFactory {
                OfflineMediaBackend(mainHandler).also { latestOfflineBackend = it }
            }
            DriverMode.MediaPlayer -> AndroidMediaBackend.DEFAULT_FACTORY
        }
        return AndroidVideoHost(
            context = appContext,
            mediaFactory = factory,
            eventSink = eventSink,
            progressHandler = mainHandler,
        )
    }

    fun restoreControls(
        driver: DriverMode,
        uri: String,
        fitMode: Int,
        controls: Boolean,
        vol: Float,
        isMuted: Boolean,
        isLooping: Boolean,
        rate: Float,
        backgroundAudio: Boolean,
    ) {
        if (isShutdown) return
        if (driver != driverMode && mediaFactoryOverride == null) {
            recreateHost(driver)
        }
        sourceUri = uri
        resizeMode = normalizeResizeMode(fitMode)
        controlsEnabled = controls
        volume = if (vol.isFinite()) vol.coerceIn(0.0f, 1.0f) else Presets.DEFAULT_VOLUME
        muted = isMuted
        looping = isLooping
        playbackRate = if (rate.isFinite() && rate > 0.0f) {
            rate.coerceIn(UriPolicy.minPlaybackRate, UriPolicy.maxPlaybackRate)
        } else {
            Presets.DEFAULT_RATE
        }
        allowBackgroundAudio = backgroundAudio
    }

    fun attachStage(container: FrameLayout) {
        stageContainer = container
        mountPlayerView()
        bindPlayerView()
        notifyChanged()
    }

    fun switchDriver(mode: DriverMode) {
        if (isShutdown || mode == driverMode) return
        recreateHost(mode)
        mountPlayerView()
        queryCapabilities()
        val initialUri = if (mode == DriverMode.MediaPlayer) "" else sourceUri
        createSession(uri = initialUri, autoplay = false)
    }

    private fun recreateHost(mode: DriverMode) {
        activePlayerView?.detachAndCleanup()
        activePlayerView = null
        val prevSid = activeSessionId
        if (prevSid > 0) {
            try {
                host.closeSession(surfaceToken, prevSid)
            } catch (_: Exception) {
                // Ignore cleanup failure when swapping hosts.
            }
        }
        activeSessionId = 0
        snapshot = null
        host.close()
        driverMode = mode
        host = buildHost(mode)
        record("Switched driver -> ${mode.label}")
    }

    private fun mountPlayerView() {
        val stage = stageContainer ?: return
        activePlayerView?.detachAndCleanup()
        stage.removeAllViews()
        val playerView = VideoPlayerContainerView(stage.context, host)
        stage.addView(
            playerView,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            ),
        )
        activePlayerView = playerView
    }

    private fun bindPlayerView() {
        activePlayerView?.bind(
            sessionId = activeSessionId,
            fit = resizeMode,
            controls = controlsEnabled,
            poster = "",
        )
    }

    fun queryCapabilities() {
        if (isShutdown) return
        runGuarded("Capabilities Failed") {
            val caps = host.capabilities(surfaceToken)
            capabilities = caps
            clearError()
            operationCount += 1
            record(
                "Capabilities: supported=${caps.supported} hwDecode=${caps.supportsHardwareDecode} " +
                    "extTex=${caps.supportsExternalTexture} rateCtrl=${caps.supportsRateControl} pip=${caps.supportsPip}"
            )
        }
    }

    fun createSession(uri: String = sourceUri, autoplay: Boolean = false) {
        if (isShutdown) return
        runGuarded("Create Session Rejected") {
            val sid = host.createSession(
                surfaceToken,
                VideoPlayerConfig(
                    sourceUri = uri,
                    autoplay = autoplay,
                    muted = muted,
                    looping = looping,
                    allowBackgroundAudio = allowBackgroundAudio,
                    volume = volume,
                    playbackRate = playbackRate,
                    progressIntervalMs = progressIntervalMs,
                ),
            )
            val prevSid = activeSessionId
            activeSessionId = sid
            sourceUri = uri
            bindPlayerView()
            if (prevSid > 0 && prevSid != sid) {
                try {
                    host.closeSession(surfaceToken, prevSid)
                } catch (_: Exception) {
                    // Prior session already closed.
                }
            }
            clearError()
            operationCount += 1
            refreshSnapshotInternal()
            record("Created session #$sid (driver=${driverMode.label}, uri=${uri.ifEmpty { "<idle>" }})")
        }
    }

    fun closeSession() {
        if (isShutdown) return
        val sid = activeSessionId
        if (sid <= 0) {
            record("Close Session skipped (no active session)")
            notifyChanged()
            return
        }
        runGuarded("Close Session Failed") {
            activeSessionId = 0
            bindPlayerView()
            host.closeSession(surfaceToken, sid)
            snapshot = null
            clearError()
            operationCount += 1
            record("Closed session #$sid")
        }
    }

    fun setSource(uri: String) = runSessionOp("Set Source", "Set Source Rejected") { sid ->
        host.setSource(surfaceToken, sid, uri)
        sourceUri = uri
        "Set source #$sid -> $uri"
    }

    fun play() = runSessionOp("Play", "Play Rejected") { sid ->
        host.play(surfaceToken, sid)
        "Play #$sid"
    }

    fun pause() = runSessionOp("Pause", "Pause Rejected") { sid ->
        host.pause(surfaceToken, sid)
        "Pause #$sid"
    }

    fun seekTo(positionMs: Long) = runSessionOp("Seek", "Seek Rejected") { sid ->
        host.seekMs(surfaceToken, sid, positionMs)
        "Seek #$sid -> ${positionMs}ms"
    }

    fun setVolume(vol: Float) {
        if (isShutdown) return
        val sid = activeSessionId
        runGuarded("Set Volume Rejected") {
            if (sid <= 0) {
                volume = UriPolicy.validateVolume(vol)
                clearError()
                operationCount += 1
                record(String.format(Locale.US, "Config volume=%.2f (no active session)", volume))
            } else {
                host.setVolume(surfaceToken, sid, vol)
                refreshSnapshotInternal()
                volume = snapshot?.volume ?: UriPolicy.validateVolume(vol)
                clearError()
                operationCount += 1
                record(String.format(Locale.US, "Set volume #$sid -> %.2f", volume))
            }
        }
    }

    fun setMuted(value: Boolean) {
        if (isShutdown) return
        muted = value
        val sid = activeSessionId
        if (sid <= 0) {
            clearError()
            record("Config muted=$value (no active session)")
            notifyChanged()
            return
        }
        runSessionOp("Set Muted") { activeSid ->
            host.setMuted(surfaceToken, activeSid, value)
            "Set muted #$activeSid -> $value"
        }
    }

    fun setLooping(value: Boolean) {
        if (isShutdown) return
        looping = value
        val sid = activeSessionId
        if (sid <= 0) {
            clearError()
            record("Config looping=$value (no active session)")
            notifyChanged()
            return
        }
        runSessionOp("Set Looping") { activeSid ->
            host.setLooping(surfaceToken, activeSid, value)
            "Set looping #$activeSid -> $value"
        }
    }

    fun setPlaybackRate(rate: Float) {
        if (isShutdown) return
        val sid = activeSessionId
        runGuarded("Set Playback Rate Rejected") {
            if (sid <= 0) {
                playbackRate = UriPolicy.validatePlaybackRate(rate)
                clearError()
                operationCount += 1
                record(String.format(Locale.US, "Config rate=%.4fx (no active session)", playbackRate))
            } else {
                host.setPlaybackRate(surfaceToken, sid, rate)
                refreshSnapshotInternal()
                playbackRate = snapshot?.playbackRate ?: UriPolicy.validatePlaybackRate(rate)
                clearError()
                operationCount += 1
                record(String.format(Locale.US, "Set playbackRate #$sid -> %.4fx", playbackRate))
            }
        }
    }

    fun setAllowBackgroundAudio(allow: Boolean) {
        if (isShutdown) return
        allowBackgroundAudio = allow
        val sid = activeSessionId
        if (sid <= 0) {
            clearError()
            record("Config allowBackgroundAudio=$allow (no active session)")
            notifyChanged()
            return
        }
        runSessionOp("Set Background Audio") { activeSid ->
            host.setAllowBackgroundAudio(surfaceToken, activeSid, allow)
            "Set allowBackgroundAudio #$activeSid -> $allow"
        }
    }

    fun setResizeMode(mode: Int) {
        if (isShutdown) return
        val normalized = normalizeResizeMode(mode)
        resizeMode = normalized
        val sid = activeSessionId
        if (sid > 0) {
            host.updateSessionFitMode(sid, normalized)
        }
        bindPlayerView()
        clearError()
        operationCount += 1
        record("Set resizeMode -> ${Presets.resizeModeLabel(normalized)}")
        notifyChanged()
    }

    fun setControlsEnabled(enabled: Boolean) {
        if (isShutdown) return
        controlsEnabled = enabled
        bindPlayerView()
        clearError()
        record("Set controlsEnabled=$enabled")
        notifyChanged()
    }

    fun computedSurfaceSize(containerW: Int, containerH: Int): Pair<Int, Int> {
        val dims = activeSessionId.takeIf { it > 0 }?.let { host.videoDimensionsOf(it) }
        val videoW = dims?.first ?: snapshot?.videoWidth ?: 0
        val videoH = dims?.second ?: snapshot?.videoHeight ?: 0
        return SurfaceSizing.computeSurfaceSize(containerW, containerH, videoW, videoH, resizeMode)
    }

    fun runPolicyProbe(probe: PolicyProbe) {
        if (isShutdown) return
        when (probe) {
            PolicyProbe.JavascriptScheme -> probeInvalidUri("javascript:alert(1)", probe.label)
            PolicyProbe.BareFileScheme -> probeInvalidUri("file:", probe.label)
            PolicyProbe.DataScheme -> probeInvalidUri("data:video/mp4;base64,AAAA", probe.label)
            PolicyProbe.BlobScheme -> probeInvalidUri("blob:https://example.com/123", probe.label)
            PolicyProbe.MissingAuthority -> probeInvalidUri("https:///missing-host.mp4", probe.label)
            PolicyProbe.EmbeddedNul -> probeInvalidUri("https://example.com/a\u0000b.mp4", probe.label)
            PolicyProbe.ControlChars -> probeInvalidUri("https://example.com/v.mp4\r\n", probe.label)
            PolicyProbe.OversizedUri -> probeInvalidUri(Presets.oversizedUri('u'), probe.label)
            PolicyProbe.ZeroRate -> probeInvalidRate(0.0f, probe.label)
            PolicyProbe.NegativeRate -> probeInvalidRate(-1.0f, probe.label)
            PolicyProbe.NanRate -> probeInvalidRate(Float.NaN, probe.label)
            PolicyProbe.InfiniteRate -> probeInvalidRate(Float.POSITIVE_INFINITY, probe.label)
            PolicyProbe.NanVolume -> probeInvalidVolume(Float.NaN, probe.label)
            PolicyProbe.PositiveInfinityVolume -> probeInvalidVolume(Float.POSITIVE_INFINITY, probe.label)
            PolicyProbe.NegativeInfinityVolume -> probeInvalidVolume(Float.NEGATIVE_INFINITY, probe.label)
        }
    }

    fun runClampProbe(probe: ClampProbe) {
        if (isShutdown) return
        when (probe) {
            ClampProbe.LowVolume -> setVolume(-0.1f)
            ClampProbe.HighVolume -> setVolume(1.5f)
            ClampProbe.LowRate -> setPlaybackRate(0.01f)
            ClampProbe.HighRate -> setPlaybackRate(32.0f)
        }
    }

    fun refreshSnapshot() {
        if (isShutdown) return
        refreshSnapshotInternal()
        notifyChanged()
    }

    fun clearLog() {
        history.clear()
        clearError()
        notifyChanged()
    }

    fun shutdown() {
        if (isShutdown) return
        isShutdown = true
        val sid = activeSessionId
        activePlayerView?.detachAndCleanup()
        activePlayerView = null
        if (sid > 0) {
            try {
                host.closeSession(surfaceToken, sid)
            } catch (_: Exception) {
                // Session already closed during teardown.
            }
        }
        activeSessionId = 0
        snapshot = null
        stageContainer?.removeAllViews()
        stageContainer = null
        eventSink.detach()
        host.detachEventSink()
        onChanged = null
        host.close()
    }

    override fun emitReady(surfaceToken: Long, sessionId: Int, durationMs: Long, width: Int, height: Int) {
        recordEvent(sessionId, "ready(#$sessionId, dur=${durationMs}ms, ${width}x${height})")
    }

    override fun emitStateChanged(surfaceToken: Long, sessionId: Int, state: VideoPlaybackState) {
        recordEvent(sessionId, "stateChanged(#$sessionId -> $state)")
    }

    override fun emitProgress(
        surfaceToken: Long,
        sessionId: Int,
        positionMs: Long,
        durationMs: Long,
        bufferedMs: Long,
    ) {
        recordEvent(sessionId, "progress(#$sessionId, pos=${positionMs}/${durationMs}ms, buf=${bufferedMs}ms)")
    }

    override fun emitEnded(surfaceToken: Long, sessionId: Int) {
        recordEvent(sessionId, "ended(#$sessionId)")
    }

    override fun emitError(surfaceToken: Long, sessionId: Int, code: Int, message: String) {
        if (isShutdown) return
        lastErrorStatus = code
        lastError = "EVENT($code): $message"
        recordEvent(sessionId, "error(#$sessionId, code=$code, $message)")
    }

    private fun recordEvent(sessionId: Int, summary: String) {
        if (isShutdown) return
        eventCount += 1
        lastEvent = summary
        if (sessionId == activeSessionId) {
            refreshSnapshotInternal()
        }
        appendLog("#${nextLogId++} EVT: $summary")
        notifyChanged()
    }

    private fun probeInvalidUri(uri: String, label: String) = runGuarded("$label Rejected") {
        val sid = activeSessionId
        if (sid > 0) {
            host.setSource(surfaceToken, sid, uri)
        } else if (uri.isEmpty()) {
            UriPolicy.validateMediaUri(uri)
        } else {
            val leaked = host.createSession(
                surfaceToken,
                VideoPlayerConfig(sourceUri = uri, volume = 1.0f, playbackRate = 1.0f),
            )
            host.closeSession(surfaceToken, leaked)
        }
        record("Unexpectedly accepted $label")
    }

    private fun probeInvalidRate(rate: Float, label: String) = runGuarded("$label Rejected") {
        val sid = activeSessionId
        if (sid > 0) {
            host.setPlaybackRate(surfaceToken, sid, rate)
        } else {
            UriPolicy.validatePlaybackRate(rate)
        }
        record("Unexpectedly accepted $label")
    }

    private fun probeInvalidVolume(vol: Float, label: String) = runGuarded("$label Rejected") {
        val sid = activeSessionId
        if (sid > 0) {
            host.setVolume(surfaceToken, sid, vol)
        } else {
            val leaked = host.createSession(
                surfaceToken,
                VideoPlayerConfig(sourceUri = "", volume = vol, playbackRate = 1.0f),
            )
            host.closeSession(surfaceToken, leaked)
        }
        record("Unexpectedly accepted $label")
    }

    private inline fun runGuarded(failureOp: String, block: () -> Unit) {
        try {
            block()
        } catch (e: WireCodec.DirectException) {
            recordFailure(failureOp, e)
        } catch (e: Exception) {
            recordFailure(failureOp, e)
        }
        notifyChanged()
    }

    private inline fun runSessionOp(
        action: String,
        failureOp: String = "$action Failed",
        block: (Int) -> String,
    ) {
        if (isShutdown) return
        val sid = requireActiveSession(action) ?: return
        runGuarded(failureOp) {
            val message = block(sid)
            clearError()
            operationCount += 1
            refreshSnapshotInternal()
            record(message)
        }
    }

    private fun requireActiveSession(action: String): Int? {
        val sid = activeSessionId
        if (sid <= 0) {
            lastErrorStatus = WireCodec.ModStatus.NOT_FOUND.code
            lastError = "NOT_FOUND: no active session for $action"
            lastOperation = "$action Failed"
            appendLog("#${nextLogId++} ERR: $action -> no active session")
            notifyChanged()
            return null
        }
        return sid
    }

    private fun refreshSnapshotInternal() {
        val sid = activeSessionId
        if (sid <= 0) {
            snapshot = null
            return
        }
        try {
            snapshot = host.playbackState(surfaceToken, sid)
        } catch (_: WireCodec.DirectException) {
            // Session was torn down concurrently.
        } catch (_: Exception) {
            // Ignore transient refresh failure.
        }
    }

    private fun normalizeResizeMode(mode: Int): Int = when (mode) {
        VideoResizeMode.CONTAIN, VideoResizeMode.COVER, VideoResizeMode.FILL -> mode
        else -> VideoResizeMode.CONTAIN
    }

    private fun clearError() {
        lastError = null
        lastErrorStatus = null
    }

    private fun record(message: String) {
        lastOperation = message
        appendLog("#${nextLogId++} OK: $message")
    }

    private fun recordFailure(operation: String, error: Exception) {
        val formatted = Presets.formatError(error)
        lastOperation = operation
        lastError = formatted
        lastErrorStatus = (error as? WireCodec.DirectException)?.statusCode()
        appendLog("#${nextLogId++} ERR: $operation -> $formatted")
    }

    private fun appendLog(line: String) {
        history.addFirst(line)
        while (history.size > MAX_HISTORY) {
            history.removeLast()
        }
    }

    private fun notifyChanged() {
        if (!isShutdown) {
            onChanged?.invoke()
        }
    }

    companion object {
        const val DEFAULT_SURFACE_TOKEN: Long = 1L or (1L shl 32)
        const val MAX_HISTORY: Int = 60
    }
}
