package io.github.nativeview.video

import android.content.Context
import android.media.MediaPlayer
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.SurfaceHolder
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.HybridVideoHost
import io.github.nativeview.hybrid.VideoCapabilities
import io.github.nativeview.hybrid.VideoPlaybackSnapshot
import io.github.nativeview.hybrid.VideoPlaybackState
import io.github.nativeview.hybrid.VideoPlayerConfig

/**
 * Production Android `MediaPlayer`-backed [HybridVideoHost] (`interface_id = 0x001C`,
 * `surface_scoped = true`) matching `packages/modules/video/src/policy.rs` and Apple's `AVPlayer`
 * host semantics.
 */
class AndroidVideoHost(
    context: Context,
    private val mediaFactory: MediaBackendFactory = AndroidMediaBackend.DEFAULT_FACTORY,
    private val eventSink: VideoEventSink = BridgeVideoEventSink(),
    private val progressHandler: Handler = Handler(Looper.getMainLooper()),
) : HybridVideoHost, AutoCloseable {

    private val appContext: Context = context.applicationContext ?: context
    private val lock = Any()
    private val sessions = LinkedHashMap<Int, ManagedSession>()
    private var nextSessionId: Int = 1
    private var closed: Boolean = false

    private sealed interface PlayAction {
        data object Deferred : PlayAction
        data class StartNow(val session: ManagedSession, val restartFromEnd: Boolean, val stateChanged: Boolean) : PlayAction
    }

    private data class ProgressTick(
        val surfaceToken: Long,
        val sessionId: Int,
        val positionMs: Long,
        val durationMs: Long,
        val bufferedMs: Long,
    )

    /** Convenience attachment for the default [BridgeVideoEventSink]. */
    fun attachEventSink(fnPtr: Long, ctxPtr: Long = 0L) {
        (eventSink as? BridgeVideoEventSink)?.attach(fnPtr, ctxPtr)
    }

    fun detachEventSink() {
        (eventSink as? BridgeVideoEventSink)?.detach()
    }

    fun sessionCount(): Int = synchronized(lock) { sessions.size }

    fun hasActiveProgressTimer(sessionId: Int): Boolean = synchronized(lock) {
        sessions[sessionId]?.progressRunnable != null
    }

    fun videoDimensionsOf(sessionId: Int): Pair<Int, Int>? = synchronized(lock) {
        sessions[sessionId]?.let { it.videoWidth to it.videoHeight }
    }

    override fun capabilities(surfaceToken: Long): VideoCapabilities = VideoCapabilities(
        supported = true,
        supportsHardwareDecode = true,
        supportsExternalTexture = true,
        supportsRateControl = Build.VERSION.SDK_INT >= Build.VERSION_CODES.M,
        supportsPip = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O,
    )

    override fun createSession(surfaceToken: Long, config: VideoPlayerConfig): Int {
        val validatedUri = if (config.sourceUri.isEmpty()) "" else UriPolicy.validateMediaUri(config.sourceUri)
        val volume = UriPolicy.validateVolume(config.volume)
        val rate = UriPolicy.validatePlaybackRate(if (config.playbackRate == 0.0f) 1.0f else config.playbackRate)
        val canonicalOwner = canonicalizeSurfaceToken(surfaceToken)

        val backend = mediaFactory.create()
        val session: ManagedSession
        val emitInitialState: VideoPlaybackState?
        synchronized(lock) {
            if (closed) {
                backend.release()
                throw WireCodec.DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "video host is closed")
            }
            val sid = allocSessionIdLocked()
            val initialState = if (validatedUri.isEmpty()) VideoPlaybackState.Idle else VideoPlaybackState.Loading
            session = ManagedSession(
                sessionId = sid,
                ownerSurfaceToken = canonicalOwner,
                backend = backend,
                sourceUri = validatedUri,
                autoplay = config.autoplay,
                volume = volume,
                muted = config.muted,
                looping = config.looping,
                playbackRate = rate,
                allowBackgroundAudio = config.allowBackgroundAudio,
                progressIntervalMs = config.progressIntervalMs.coerceAtLeast(0),
                state = initialState,
            )
            session.pendingPlay = validatedUri.isNotEmpty() && config.autoplay
            sessions[sid] = session
            emitInitialState = if (initialState != VideoPlaybackState.Idle) initialState else null
        }

        wireBackendListeners(session)
        applyAudioAndLooping(session)

        if (emitInitialState != null) {
            eventSink.emitStateChanged(session.ownerSurfaceToken, session.sessionId, emitInitialState)
            loadValidatedSource(session, validatedUri)
        }
        return session.sessionId
    }

    override fun closeSession(surfaceToken: Long, sessionId: Int) {
        val removed = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            sessions.remove(sessionId)
            cancelProgressTimerLocked(s)
            s.released = true
            s.attachments.clear()
            s
        }
        removed.backend.stop()
        removed.backend.release()
    }

    override fun setSource(surfaceToken: Long, sessionId: Int, uri: String) {
        // Authorize ownership BEFORE validating URI to prevent cross-surface existence oracles.
        val (session, validatedUri) = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            val valid = UriPolicy.validateMediaUri(uri)
            cancelProgressTimerLocked(s)
            s.sourceGeneration++
            s.sourceUri = valid
            s.prepared = false
            s.pendingPlay = s.autoplay
            s.pendingSeekMs = null
            s.positionMs = 0L
            s.durationMs = 0L
            s.bufferedMs = 0L
            s.videoWidth = 0
            s.videoHeight = 0
            s.state = VideoPlaybackState.Loading
            s to valid
        }

        session.backend.reset()
        wireBackendListeners(session)
        rebindActiveHolder(session)
        applyAudioAndLooping(session)
        eventSink.emitStateChanged(session.ownerSurfaceToken, session.sessionId, VideoPlaybackState.Loading)
        loadValidatedSource(session, validatedUri)
    }

    override fun play(surfaceToken: Long, sessionId: Int) {
        val action: PlayAction = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            if (s.state == VideoPlaybackState.Failed) {
                throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "session $sessionId is in FAILED state")
            }
            if (!s.prepared) {
                s.pendingPlay = true
                PlayAction.Deferred
            } else {
                val restartFromEnd = s.state == VideoPlaybackState.Ended
                if (restartFromEnd) s.positionMs = 0L
                val changed = s.state != VideoPlaybackState.Playing
                s.pendingPlay = false
                s.state = VideoPlaybackState.Playing
                syncProgressTimerLocked(s)
                PlayAction.StartNow(s, restartFromEnd, changed)
            }
        }
        if (action is PlayAction.StartNow) {
            if (action.restartFromEnd) action.session.backend.seekTo(0)
            applyRateWhilePlaying(action.session)
            action.session.backend.start()
            if (action.stateChanged) {
                eventSink.emitStateChanged(action.session.ownerSurfaceToken, action.session.sessionId, VideoPlaybackState.Playing)
            }
        }
    }

    override fun pause(surfaceToken: Long, sessionId: Int) {
        val (session, changed) = synchronized(lock) {
            pauseSessionLocked(requireSessionLocked(surfaceToken, sessionId))
        }
        if (session.prepared) session.backend.pause()
        if (changed) {
            eventSink.emitStateChanged(session.ownerSurfaceToken, session.sessionId, VideoPlaybackState.Paused)
        }
    }

    override fun seekMs(surfaceToken: Long, sessionId: Int, positionMs: Long) {
        val (session, clampedTarget, canSeekNow) = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            val nonNeg = positionMs.coerceAtLeast(0L)
            val target = if (s.durationMs > 0L) nonNeg.coerceAtMost(s.durationMs) else nonNeg
            s.positionMs = target
            if (s.prepared) {
                s.pendingSeekMs = null
                Triple(s, target, true)
            } else {
                s.pendingSeekMs = target
                Triple(s, target, false)
            }
        }
        if (canSeekNow) {
            session.backend.seekTo(clampedTarget.coerceAtMost(Int.MAX_VALUE.toLong()).toInt())
        }
    }

    override fun setVolume(surfaceToken: Long, sessionId: Int, volume: Float) {
        val (session, effective) = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            s.volume = UriPolicy.validateVolume(volume)
            s to s.effectiveVolume()
        }
        session.backend.setVolume(effective, effective)
    }

    override fun setMuted(surfaceToken: Long, sessionId: Int, muted: Boolean) {
        val (session, effective) = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            s.muted = muted
            s to s.effectiveVolume()
        }
        session.backend.setVolume(effective, effective)
    }

    override fun setLooping(surfaceToken: Long, sessionId: Int, looping: Boolean) {
        val session = synchronized(lock) {
            requireSessionLocked(surfaceToken, sessionId).also { it.looping = looping }
        }
        session.backend.setLooping(looping)
    }

    override fun setPlaybackRate(surfaceToken: Long, sessionId: Int, rate: Float) {
        val (session, applyNow) = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            s.playbackRate = UriPolicy.validatePlaybackRate(rate)
            s to (s.prepared && s.state == VideoPlaybackState.Playing)
        }
        if (applyNow) applyRateWhilePlaying(session)
    }

    override fun setAllowBackgroundAudio(surfaceToken: Long, sessionId: Int, allow: Boolean) {
        synchronized(lock) {
            requireSessionLocked(surfaceToken, sessionId).allowBackgroundAudio = allow
        }
    }

    override fun setProgressIntervalMs(surfaceToken: Long, sessionId: Int, intervalMs: Int) {
        synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            val normalized = intervalMs.coerceAtLeast(0)
            if (s.progressIntervalMs == normalized) return
            s.progressIntervalMs = normalized
            syncProgressTimerLocked(s)
        }
    }

    override fun playbackState(surfaceToken: Long, sessionId: Int): VideoPlaybackSnapshot =
        synchronized(lock) { requireSessionLocked(surfaceToken, sessionId).snapshot() }

    override fun onSurfaceTeardown(surfaceToken: Long) {
        val canonical = canonicalizeSurfaceToken(surfaceToken)
        if (canonical == 0L) return
        val toClose = synchronized(lock) {
            sessions.values.filter { it.ownerSurfaceToken == canonical }.onEach { s ->
                sessions.remove(s.sessionId)
                cancelProgressTimerLocked(s)
                s.released = true
                s.attachments.clear()
            }
        }
        for (s in toClose) {
            s.backend.stop()
            s.backend.release()
        }
    }

    /**
     * Attaches a presentation surface (or view binding) to [sessionId] and binds [holder] to its
     * [MediaBackend]. Multiple views may attach to one session; playback only auto-pauses when
     * the last attachment detaches while `!allowBackgroundAudio`.
     */
    fun attachSessionSurface(
        sessionId: Int,
        holder: SurfaceHolder?,
        attachmentKey: Any = holder ?: Any(),
        sizeObserver: VideoSizeObserver? = null,
    ): Boolean {
        val (session, dims) = synchronized(lock) {
            val s = sessions[sessionId] ?: return false
            if (s.released) return false
            val existing = s.attachments.firstOrNull { it.key === attachmentKey }
            if (existing != null) {
                existing.holder = holder
            } else {
                s.attachments.add(SurfaceAttachment(attachmentKey, holder, sizeObserver))
            }
            s to (s.videoWidth to s.videoHeight)
        }
        if (holder != null) session.backend.setDisplay(holder)
        if (dims.first > 0 && dims.second > 0) sizeObserver?.onVideoSizeChanged(dims.first, dims.second)
        return true
    }

    /** Updates the live [SurfaceHolder] when `surfaceCreated` / `surfaceDestroyed` fires. */
    fun updateSessionSurfaceHolder(sessionId: Int, attachmentKey: Any, holder: SurfaceHolder?) {
        var pausedSession: ManagedSession? = null
        val (session, fallbackHolder) = synchronized(lock) {
            val s = sessions[sessionId] ?: return
            if (s.released) return
            val existing = s.attachments.firstOrNull { it.key === attachmentKey } ?: return
            existing.holder = holder
            val fallback = holder ?: s.activeHolder()
            if (holder == null && fallback == null && !s.allowBackgroundAudio && s.state == VideoPlaybackState.Playing) {
                if (pauseSessionLocked(s).second) pausedSession = s
            }
            s to fallback
        }
        session.backend.setDisplay(fallbackHolder)
        pausedSession?.let { s ->
            if (s.prepared) s.backend.pause()
            eventSink.emitStateChanged(s.ownerSurfaceToken, s.sessionId, VideoPlaybackState.Paused)
        }
    }

    /**
     * Detaches a presentation surface (or view binding) from [sessionId]. When the last surface
     * detaches and `!allowBackgroundAudio`, active playback automatically pauses.
     */
    fun detachSessionSurface(sessionId: Int, attachmentKey: Any) {
        var pausedSession: ManagedSession? = null
        val (session, fallbackHolder) = synchronized(lock) {
            val s = sessions[sessionId] ?: return
            if (s.released) return
            s.attachments.removeAll { it.key === attachmentKey }
            val fallback = s.activeHolder()
            if (s.attachments.isEmpty() && !s.allowBackgroundAudio && s.state == VideoPlaybackState.Playing) {
                if (pauseSessionLocked(s).second) pausedSession = s
            }
            s to fallback
        }
        session.backend.setDisplay(fallbackHolder)
        pausedSession?.let { s ->
            if (s.prepared) s.backend.pause()
            eventSink.emitStateChanged(s.ownerSurfaceToken, s.sessionId, VideoPlaybackState.Paused)
        }
    }

    override fun close() {
        val toRelease = synchronized(lock) {
            if (closed) return
            closed = true
            sessions.values.toList().also { list ->
                sessions.clear()
                for (s in list) {
                    cancelProgressTimerLocked(s)
                    s.released = true
                    s.attachments.clear()
                }
            }
        }
        for (s in toRelease) {
            s.backend.stop()
            s.backend.release()
        }
        detachEventSink()
    }

    private fun loadValidatedSource(session: ManagedSession, uri: String) {
        try {
            session.backend.setDataSource(appContext, Uri.parse(uri))
            session.backend.prepareAsync()
        } catch (t: Throwable) {
            handleLoadFailure(session, t.message ?: "Failed to load media source")
        }
    }

    private fun handleLoadFailure(session: ManagedSession, message: String) {
        val emit = synchronized(lock) {
            if (session.released || sessions[session.sessionId] !== session) return
            cancelProgressTimerLocked(session)
            session.prepared = false
            session.pendingPlay = false
            session.state = VideoPlaybackState.Failed
            true
        }
        if (emit) {
            eventSink.emitError(session.ownerSurfaceToken, session.sessionId, MediaPlayer.MEDIA_ERROR_UNKNOWN, message)
            eventSink.emitStateChanged(session.ownerSurfaceToken, session.sessionId, VideoPlaybackState.Failed)
        }
    }

    private fun wireBackendListeners(session: ManagedSession) {
        val gen = synchronized(lock) { session.sourceGeneration }
        session.backend.setOnPreparedListener { d, w, h -> onBackendPrepared(session, gen, d, w, h) }
        session.backend.setOnCompletionListener { onBackendCompletion(session, gen) }
        session.backend.setOnBufferingUpdateListener { pct -> onBackendBufferingUpdate(session, gen, pct) }
        session.backend.setOnVideoSizeChangedListener { w, h -> onBackendVideoSizeChanged(session, gen, w, h) }
        session.backend.setOnErrorListener { what, extra -> onBackendError(session, gen, what, extra) }
        session.backend.setOnInfoListener { what, extra -> onBackendInfo(session, gen, what, extra) }
    }

    private fun onBackendPrepared(session: ManagedSession, gen: Long, durationMs: Long, width: Int, height: Int) {
        val pendingSeek: Long?
        val shouldStart: Boolean
        val nextState: VideoPlaybackState
        val observers: List<VideoSizeObserver>
        synchronized(lock) {
            if (!isLiveSourceLocked(session, gen)) return
            session.prepared = true
            session.durationMs = durationMs.coerceAtLeast(0L)
            session.videoWidth = width.coerceAtLeast(0)
            session.videoHeight = height.coerceAtLeast(0)
            pendingSeek = session.pendingSeekMs?.let { t ->
                if (session.durationMs > 0L) t.coerceAtMost(session.durationMs) else t
            }
            session.pendingSeekMs = null
            if (pendingSeek != null) session.positionMs = pendingSeek
            shouldStart = session.pendingPlay
            session.pendingPlay = false
            nextState = if (shouldStart) VideoPlaybackState.Playing else VideoPlaybackState.Ready
            session.state = nextState
            if (shouldStart) syncProgressTimerLocked(session) else cancelProgressTimerLocked(session)
            observers = session.attachments.mapNotNull { it.sizeObserver }
        }

        applyAudioAndLooping(session)
        if (pendingSeek != null) session.backend.seekTo(pendingSeek.coerceAtMost(Int.MAX_VALUE.toLong()).toInt())
        if (width > 0 && height > 0) for (obs in observers) obs.onVideoSizeChanged(width, height)
        eventSink.emitReady(session.ownerSurfaceToken, session.sessionId, durationMs.coerceAtLeast(0L), width.coerceAtLeast(0), height.coerceAtLeast(0))
        if (shouldStart) {
            applyRateWhilePlaying(session)
            session.backend.start()
        }
        eventSink.emitStateChanged(session.ownerSurfaceToken, session.sessionId, nextState)
    }

    private fun onBackendCompletion(session: ManagedSession, gen: Long) {
        val shouldLoop = synchronized(lock) {
            if (!isLiveSourceLocked(session, gen)) return
            if (session.looping) {
                session.positionMs = 0L
                session.state = VideoPlaybackState.Playing
                syncProgressTimerLocked(session)
                true
            } else {
                cancelProgressTimerLocked(session)
                session.state = VideoPlaybackState.Ended
                if (session.durationMs > 0L) session.positionMs = session.durationMs
                false
            }
        }
        eventSink.emitEnded(session.ownerSurfaceToken, session.sessionId)
        if (shouldLoop) {
            session.backend.seekTo(0)
            applyRateWhilePlaying(session)
            session.backend.start()
        } else {
            eventSink.emitStateChanged(session.ownerSurfaceToken, session.sessionId, VideoPlaybackState.Ended)
        }
    }

    private fun onBackendBufferingUpdate(session: ManagedSession, gen: Long, percent: Int) {
        synchronized(lock) {
            if (!isLiveSourceLocked(session, gen)) return
            val pct = percent.coerceIn(0, 100)
            val dur = session.durationMs.takeIf { it > 0L } ?: session.backend.durationMs
            if (dur > 0L) {
                session.durationMs = dur
                session.bufferedMs = (dur * pct) / 100L
            }
        }
    }

    private fun onBackendVideoSizeChanged(session: ManagedSession, gen: Long, width: Int, height: Int) {
        val observers = synchronized(lock) {
            if (!isLiveSourceLocked(session, gen)) return
            session.videoWidth = width.coerceAtLeast(0)
            session.videoHeight = height.coerceAtLeast(0)
            session.attachments.mapNotNull { it.sizeObserver }
        }
        if (width > 0 && height > 0) for (obs in observers) obs.onVideoSizeChanged(width, height)
    }

    private fun onBackendError(session: ManagedSession, gen: Long, what: Int, extra: Int): Boolean {
        synchronized(lock) {
            if (!isLiveSourceLocked(session, gen)) return true
            cancelProgressTimerLocked(session)
            session.prepared = false
            session.pendingPlay = false
            session.state = VideoPlaybackState.Failed
        }
        eventSink.emitError(session.ownerSurfaceToken, session.sessionId, what, "MediaPlayer error (what=$what, extra=$extra)")
        eventSink.emitStateChanged(session.ownerSurfaceToken, session.sessionId, VideoPlaybackState.Failed)
        return true
    }

    private fun onBackendInfo(session: ManagedSession, gen: Long, what: Int, extra: Int): Boolean {
        val nextState = synchronized(lock) {
            if (!isLiveSourceLocked(session, gen)) return false
            when (what) {
                MediaPlayer.MEDIA_INFO_BUFFERING_START -> if (session.state == VideoPlaybackState.Playing) {
                    session.state = VideoPlaybackState.Buffering
                    VideoPlaybackState.Buffering
                } else null
                MediaPlayer.MEDIA_INFO_BUFFERING_END -> if (session.state == VideoPlaybackState.Buffering) {
                    session.state = VideoPlaybackState.Playing
                    syncProgressTimerLocked(session)
                    VideoPlaybackState.Playing
                } else null
                else -> null
            }
        } ?: return false
        eventSink.emitStateChanged(session.ownerSurfaceToken, session.sessionId, nextState)
        return true
    }

    private fun isLiveSourceLocked(session: ManagedSession, gen: Long): Boolean =
        !session.released && session.sourceGeneration == gen && sessions[session.sessionId] === session

    private fun applyAudioAndLooping(session: ManagedSession) {
        val eff = session.effectiveVolume()
        session.backend.setVolume(eff, eff)
        session.backend.setLooping(session.looping)
    }

    private fun applyRateWhilePlaying(session: ManagedSession) {
        if (session.playbackRate != 1.0f) session.backend.setPlaybackRate(session.playbackRate)
    }

    private fun rebindActiveHolder(session: ManagedSession) {
        val holder = synchronized(lock) { session.activeHolder() }
        if (holder != null) session.backend.setDisplay(holder)
    }

    private fun pauseSessionLocked(session: ManagedSession): Pair<ManagedSession, Boolean> {
        session.pendingPlay = false
        cancelProgressTimerLocked(session)
        val changed = session.state != VideoPlaybackState.Paused
        session.state = VideoPlaybackState.Paused
        return session to changed
    }

    private fun cancelProgressTimerLocked(session: ManagedSession) {
        session.progressTimerGeneration++
        session.progressRunnable?.let { progressHandler.removeCallbacks(it) }
        session.progressRunnable = null
    }

    private fun syncProgressTimerLocked(session: ManagedSession) {
        cancelProgressTimerLocked(session)
        val intervalMs = session.progressIntervalMs
        if (session.released || intervalMs <= 0 || session.state != VideoPlaybackState.Playing) return
        val gen = session.progressTimerGeneration
        val runnable = object : Runnable {
            override fun run() {
                val tick = synchronized(lock) {
                    if (closed || session.released || session.progressTimerGeneration != gen ||
                        session.state != VideoPlaybackState.Playing || session.progressIntervalMs <= 0
                    ) {
                        return
                    }
                    val pos = if (session.prepared) session.backend.currentPositionMs else session.positionMs
                    session.positionMs = pos
                    val dur = session.durationMs.takeIf { it > 0L } ?: session.backend.durationMs
                    if (dur > 0L) session.durationMs = dur
                    progressHandler.postDelayed(this, session.progressIntervalMs.toLong())
                    ProgressTick(session.ownerSurfaceToken, session.sessionId, pos, session.durationMs, session.bufferedMs)
                }
                eventSink.emitProgress(tick.surfaceToken, tick.sessionId, tick.positionMs, tick.durationMs, tick.bufferedMs)
            }
        }
        session.progressRunnable = runnable
        progressHandler.postDelayed(runnable, intervalMs.toLong())
    }

    private fun allocSessionIdLocked(): Int {
        var sid = nextSessionId
        while (sid == 0 || sessions.containsKey(sid)) {
            sid = if (sid == Int.MAX_VALUE) 1 else sid + 1
        }
        nextSessionId = if (sid == Int.MAX_VALUE) 1 else sid + 1
        return sid
    }

    private fun requireSessionLocked(surfaceToken: Long, sessionId: Int): ManagedSession {
        val s = sessions[sessionId]
            ?: throw WireCodec.DirectException(WireCodec.ModStatus.NOT_FOUND.code, "video session $sessionId not found")
        if (!matchesSurfaceToken(s.ownerSurfaceToken, surfaceToken)) {
            throw WireCodec.DirectException(WireCodec.ModStatus.NOT_FOUND.code, "video session $sessionId not owned by surface")
        }
        return s
    }
}
