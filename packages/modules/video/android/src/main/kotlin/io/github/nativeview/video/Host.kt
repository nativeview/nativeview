package io.github.nativeview.video

import android.content.Context
import android.content.pm.PackageManager
import android.media.MediaPlayer
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.SurfaceHolder
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.VideoProvider
import io.github.nativeview.hybrid.VideoCapabilities
import io.github.nativeview.hybrid.VideoPlaybackSnapshot
import io.github.nativeview.hybrid.VideoPlaybackState
import io.github.nativeview.hybrid.VideoPlayerConfig

/**
 * Production Android `MediaPlayer`-backed [VideoProvider] (`interface_id = 0x001C`,
 * `surface_scoped = true`) matching `packages/modules/video/src/policy.rs` and Apple's `AVPlayer`
 * host semantics.
 */
class AndroidVideoHost(
    context: Context,
    private val mediaFactory: MediaBackendFactory = AndroidMediaBackend.DEFAULT_FACTORY,
    private val eventSink: VideoEventSink = BridgeVideoEventSink(),
    private val progressHandler: Handler = Handler(Looper.getMainLooper()),
) : VideoProvider, AutoCloseable {

    private val appContext: Context = context.applicationContext ?: context
    private val lock = Any()
    private val sessions = LinkedHashMap<Int, ManagedSession>()
    private var nextSessionId: Int = 1
    private var closed: Boolean = false

    /** Convenience attachment for the default [BridgeVideoEventSink]. */
    fun attachEventSink(fnPtr: Long, ctxPtr: Long = 0L) {
        (eventSink as? BridgeVideoEventSink)?.attach(fnPtr, ctxPtr)
    }

    fun detachEventSink() {
        (eventSink as? BridgeVideoEventSink)?.detach()
    }

    fun sessionCount(): Int = synchronized(lock) { sessions.size }

    fun hasActiveProgressTimer(sessionId: Int): Boolean {
        val s = synchronized(lock) { sessions[sessionId] } ?: return false
        return synchronized(s.lock) { !s.released && s.progressRunnable != null }
    }

    fun videoDimensionsOf(sessionId: Int): Pair<Int, Int>? {
        val s = synchronized(lock) { sessions[sessionId] } ?: return null
        return synchronized(s.lock) { if (s.released) null else (s.videoWidth to s.videoHeight) }
    }

    override fun capabilities(surfaceToken: Long): VideoCapabilities = VideoCapabilities(
        supported = true,
        supportsHardwareDecode = true,
        supportsExternalTexture = false,
        supportsRateControl = Build.VERSION.SDK_INT >= Build.VERSION_CODES.M,
        supportsPip = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O &&
            appContext.packageManager?.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE) == true,
    )

    override fun createSession(surfaceToken: Long, config: VideoPlayerConfig): Int {
        val validatedUri = if (config.sourceUri.isEmpty()) "" else UriPolicy.validateMediaUri(config.sourceUri)
        val volume = UriPolicy.validateVolume(config.volume)
        val rate = UriPolicy.validatePlaybackRate(if (config.playbackRate == 0.0f) 1.0f else config.playbackRate)
        val canonicalOwner = canonicalizeSurfaceToken(surfaceToken)
        val initialState = if (validatedUri.isEmpty()) VideoPlaybackState.Idle else VideoPlaybackState.Loading

        val backend = mediaFactory.create()
        val session = ManagedSession(
            sessionId = 0,
            ownerSurfaceToken = canonicalOwner,
            backend = backend,
            eventSink = eventSink,
            progressHandler = progressHandler,
            sourceUri = validatedUri,
            autoplay = config.autoplay,
            volume = volume,
            muted = config.muted,
            looping = config.looping,
            playbackRate = rate,
            allowBackgroundAudio = config.allowBackgroundAudio,
            progressIntervalMs = normalizeUnsignedIntervalMs(config.progressIntervalMs),
            state = initialState,
        )

        var loadFailureMessage: String? = null
        val sid: Int
        synchronized(session.lock) {
            sid = synchronized(lock) {
                if (closed) {
                    backend.release()
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "video host is closed")
                }
                allocSessionIdLocked().also { allocated ->
                    session.sessionId = allocated
                    sessions[allocated] = session
                }
            }
            session.pendingPlay = validatedUri.isNotEmpty() && config.autoplay
            session.wireBackendListenersLocked()
            session.applyAudioLocked()
            if (validatedUri.isNotEmpty()) {
                loadFailureMessage = session.loadValidatedSourceLocked(appContext, validatedUri, session.sourceGeneration)
            }
        }

        if (validatedUri.isNotEmpty()) {
            emitStateChangedIfScoped(session.ownerSurfaceToken, sid, VideoPlaybackState.Loading)
            loadFailureMessage?.let { msg ->
                emitErrorIfScoped(session.ownerSurfaceToken, sid, MediaPlayer.MEDIA_ERROR_UNKNOWN, msg)
                emitStateChangedIfScoped(session.ownerSurfaceToken, sid, VideoPlaybackState.Failed)
            }
        }
        return sid
    }

    override fun closeSession(surfaceToken: Long, sessionId: Int) {
        val removed = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            sessions.remove(sessionId)
            s
        }
        releaseSession(removed)
    }

    override fun setSource(surfaceToken: Long, sessionId: Int, uri: String) {
        // Authorize ownership BEFORE validating URI to prevent cross-surface existence oracles.
        val session = requireSession(surfaceToken, sessionId)
        val validatedUri = UriPolicy.validateMediaUri(uri)
        var loadFailureMessage: String? = null
        synchronized(session.lock) {
            requireLiveSessionLocked(session, sessionId)
            session.cancelProgressTimerLocked()
            session.sourceGeneration++
            val gen = session.sourceGeneration
            session.sourceUri = validatedUri
            session.prepared = false
            session.atEnd = false
            session.pendingPlay = session.autoplay
            session.pendingSeekOnPrepareMs = null
            session.pendingSeekPositionMs = null
            session.appliedPlaybackRate = 1.0f
            session.positionMs = 0L
            session.durationMs = 0L
            session.bufferedMs = 0L
            session.videoWidth = 0
            session.videoHeight = 0
            session.state = VideoPlaybackState.Loading

            session.backend.reset()
            session.wireBackendListenersLocked()
            session.activeHolder()?.let { session.backend.setDisplay(it) }
            session.applyAudioLocked()
            loadFailureMessage = session.loadValidatedSourceLocked(appContext, validatedUri, gen)
        }

        emitStateChangedIfScoped(session.ownerSurfaceToken, sessionId, VideoPlaybackState.Loading)
        loadFailureMessage?.let { msg ->
            emitErrorIfScoped(session.ownerSurfaceToken, sessionId, MediaPlayer.MEDIA_ERROR_UNKNOWN, msg)
            emitStateChangedIfScoped(session.ownerSurfaceToken, sessionId, VideoPlaybackState.Failed)
        }
    }

    override fun play(surfaceToken: Long, sessionId: Int) {
        val session = requireSession(surfaceToken, sessionId)
        var emitPlaying = false
        synchronized(session.lock) {
            requireLiveSessionLocked(session, sessionId)
            if (session.state == VideoPlaybackState.Failed) {
                throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "session $sessionId is in FAILED state")
            }
            if (!session.prepared) {
                session.pendingPlay = true
            } else {
                val restartFromEnd = session.state == VideoPlaybackState.Ended && session.atEnd
                if (restartFromEnd) {
                    session.positionMs = 0L
                    session.pendingSeekPositionMs = 0L
                    session.backend.seekTo(0)
                }
                session.atEnd = false
                session.pendingPlay = false
                emitPlaying = session.state != VideoPlaybackState.Playing
                session.state = VideoPlaybackState.Playing
                session.backend.start()
                session.applyRateIfNeededLocked()
                session.syncProgressTimerLocked()
            }
        }
        if (emitPlaying) {
            emitStateChangedIfScoped(session.ownerSurfaceToken, sessionId, VideoPlaybackState.Playing)
        }
    }

    override fun pause(surfaceToken: Long, sessionId: Int) {
        val session = requireSession(surfaceToken, sessionId)
        val changed = synchronized(session.lock) {
            requireLiveSessionLocked(session, sessionId)
            if (session.state == VideoPlaybackState.Failed) return
            session.pauseLocked()
        }
        if (changed) {
            emitStateChangedIfScoped(session.ownerSurfaceToken, sessionId, VideoPlaybackState.Paused)
        }
    }

    override fun seekMs(surfaceToken: Long, sessionId: Int, positionMs: Long) {
        val session = requireSession(surfaceToken, sessionId)
        synchronized(session.lock) {
            requireLiveSessionLocked(session, sessionId)
            val target = clampUnsignedSeekMs(positionMs, session.durationMs)
            session.positionMs = target
            session.atEnd = false
            if (session.prepared) {
                session.pendingSeekOnPrepareMs = null
                session.pendingSeekPositionMs = target
                session.backend.seekTo(target.coerceAtMost(Int.MAX_VALUE.toLong()).toInt())
            } else {
                session.pendingSeekOnPrepareMs = target
                session.pendingSeekPositionMs = null
            }
        }
    }

    override fun setVolume(surfaceToken: Long, sessionId: Int, volume: Float) {
        val session = requireSession(surfaceToken, sessionId)
        val validated = UriPolicy.validateVolume(volume)
        synchronized(session.lock) {
            requireLiveSessionLocked(session, sessionId)
            session.volume = validated
            val eff = session.effectiveVolume()
            session.backend.setVolume(eff, eff)
        }
    }

    override fun setMuted(surfaceToken: Long, sessionId: Int, muted: Boolean) {
        val session = requireSession(surfaceToken, sessionId)
        synchronized(session.lock) {
            requireLiveSessionLocked(session, sessionId)
            session.muted = muted
            val eff = session.effectiveVolume()
            session.backend.setVolume(eff, eff)
        }
    }

    override fun setLooping(surfaceToken: Long, sessionId: Int, looping: Boolean) {
        val session = requireSession(surfaceToken, sessionId)
        synchronized(session.lock) {
            requireLiveSessionLocked(session, sessionId)
            session.looping = looping
            session.backend.setLooping(false)
        }
    }

    override fun setPlaybackRate(surfaceToken: Long, sessionId: Int, rate: Float) {
        val session = requireSession(surfaceToken, sessionId)
        val validated = UriPolicy.validatePlaybackRate(rate)
        synchronized(session.lock) {
            requireLiveSessionLocked(session, sessionId)
            session.playbackRate = validated
            if (session.prepared && session.state == VideoPlaybackState.Playing) {
                session.applyRateIfNeededLocked()
            }
        }
    }

    override fun setAllowBackgroundAudio(surfaceToken: Long, sessionId: Int, allow: Boolean) {
        val session = requireSession(surfaceToken, sessionId)
        synchronized(session.lock) {
            requireLiveSessionLocked(session, sessionId)
            session.allowBackgroundAudio = allow
        }
    }

    override fun setProgressIntervalMs(surfaceToken: Long, sessionId: Int, intervalMs: Int) {
        val session = requireSession(surfaceToken, sessionId)
        val normalized = normalizeUnsignedIntervalMs(intervalMs)
        synchronized(session.lock) {
            requireLiveSessionLocked(session, sessionId)
            if (session.progressIntervalMs == normalized) return
            session.progressIntervalMs = normalized
            session.syncProgressTimerLocked()
        }
    }

    override fun playbackState(surfaceToken: Long, sessionId: Int): VideoPlaybackSnapshot {
        val session = requireSession(surfaceToken, sessionId)
        return synchronized(session.lock) {
            requireLiveSessionLocked(session, sessionId)
            session.snapshotLocked()
        }
    }

    override fun onSurfaceTeardown(surfaceToken: Long) {
        val canonical = canonicalizeSurfaceToken(surfaceToken)
        if (canonical == 0L) return
        val toClose = synchronized(lock) {
            sessions.values.filter { it.ownerSurfaceToken == canonical }.onEach { s ->
                sessions.remove(s.sessionId)
            }
        }
        for (s in toClose) releaseSession(s)
    }

    /**
     * Attaches a presentation surface (or view binding) to [sessionId], configures video scaling
     * mode for [fitMode], and binds [holder] to its [MediaBackend].
     */
    fun attachSessionSurface(
        sessionId: Int,
        holder: SurfaceHolder?,
        attachmentKey: Any = holder ?: Any(),
        sizeObserver: VideoSizeObserver? = null,
        fitMode: Int? = null,
    ): Boolean {
        val session = synchronized(lock) { sessions[sessionId] } ?: return false
        val dims = synchronized(session.lock) {
            if (session.released) return false
            val existing = session.attachments.firstOrNull { it.key === attachmentKey }
            if (existing != null) {
                existing.holder = holder
            } else {
                session.attachments.add(SurfaceAttachment(attachmentKey, holder, sizeObserver))
            }
            if (fitMode != null) {
                session.videoScalingMode = mediaScalingModeForFit(fitMode)
                session.applyScalingModeLocked()
            }
            if (holder != null) {
                session.backend.setDisplay(holder)
            }
            session.videoWidth to session.videoHeight
        }
        if (dims.first > 0 && dims.second > 0) {
            sizeObserver?.onVideoSizeChanged(dims.first, dims.second)
        }
        return true
    }

    /** Updates the `MediaPlayer` video scaling mode when `FIT` (`CONTAIN` / `COVER` / `FILL`) changes. */
    fun updateSessionFitMode(sessionId: Int, fitMode: Int) {
        val session = synchronized(lock) { sessions[sessionId] } ?: return
        synchronized(session.lock) {
            if (session.released) return
            val nextMode = mediaScalingModeForFit(fitMode)
            if (session.videoScalingMode != nextMode) {
                session.videoScalingMode = nextMode
                session.applyScalingModeLocked()
            }
        }
    }

    /** Updates the live [SurfaceHolder] when `surfaceCreated` / `surfaceDestroyed` fires. */
    fun updateSessionSurfaceHolder(sessionId: Int, attachmentKey: Any, holder: SurfaceHolder?) {
        val session = synchronized(lock) { sessions[sessionId] } ?: return
        val emitPaused = synchronized(session.lock) {
            if (session.released) return
            val existing = session.attachments.firstOrNull { it.key === attachmentKey } ?: return
            existing.holder = holder
            val fallback = holder ?: session.activeHolder()
            session.backend.setDisplay(fallback)
            session.maybeAutoPauseOnNoActiveSurfaceLocked(fallback)
        }
        if (emitPaused) {
            emitStateChangedIfScoped(session.ownerSurfaceToken, sessionId, VideoPlaybackState.Paused)
        }
    }

    /**
     * Detaches a presentation surface (or view binding) from [sessionId]. When no active surface
     * holder remains and `!allowBackgroundAudio`, active/buffering/pending playback pauses.
     */
    fun detachSessionSurface(sessionId: Int, attachmentKey: Any) {
        val session = synchronized(lock) { sessions[sessionId] } ?: return
        val emitPaused = synchronized(session.lock) {
            if (session.released) return
            session.attachments.removeAll { it.key === attachmentKey }
            val fallback = session.activeHolder()
            session.backend.setDisplay(fallback)
            session.maybeAutoPauseOnNoActiveSurfaceLocked(fallback)
        }
        if (emitPaused) {
            emitStateChangedIfScoped(session.ownerSurfaceToken, sessionId, VideoPlaybackState.Paused)
        }
    }

    /** Emits an authoritative Picture-in-Picture transition/rejection event for [sessionId]. */
    fun notifyPipChanged(sessionId: Int, active: Boolean, rejected: Boolean, requestGen: Int = 0) {
        val session = synchronized(lock) { sessions[sessionId] } ?: return
        val owner = synchronized(session.lock) { if (session.released) 0L else session.ownerSurfaceToken }
        if (owner != 0L) {
            eventSink.emitPipChanged(owner, sessionId, active, rejected, requestGen)
        }
    }

    override fun close() {
        val toRelease = synchronized(lock) {
            if (closed) return
            closed = true
            sessions.values.toList().also { sessions.clear() }
        }
        for (s in toRelease) releaseSession(s)
        detachEventSink()
    }

    private fun releaseSession(session: ManagedSession) {
        synchronized(session.lock) {
            if (session.released) return
            session.released = true
            session.cancelProgressTimerLocked()
            session.attachments.clear()
            session.backend.release()
        }
    }

    private fun emitStateChangedIfScoped(surfaceToken: Long, sessionId: Int, state: VideoPlaybackState) {
        if (surfaceToken != 0L) eventSink.emitStateChanged(surfaceToken, sessionId, state)
    }

    private fun emitErrorIfScoped(surfaceToken: Long, sessionId: Int, code: Int, message: String) {
        if (surfaceToken != 0L) eventSink.emitError(surfaceToken, sessionId, code, message)
    }

    private fun allocSessionIdLocked(): Int {
        var sid = nextSessionId
        while (sid == 0 || sessions.containsKey(sid)) {
            sid = if (sid == Int.MAX_VALUE) 1 else sid + 1
        }
        nextSessionId = if (sid == Int.MAX_VALUE) 1 else sid + 1
        return sid
    }

    private fun requireSession(surfaceToken: Long, sessionId: Int): ManagedSession =
        synchronized(lock) { requireSessionLocked(surfaceToken, sessionId) }

    private fun requireSessionLocked(surfaceToken: Long, sessionId: Int): ManagedSession {
        val s = sessions[sessionId]
            ?: throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "video session $sessionId not found")
        if (!matchesSurfaceToken(s.ownerSurfaceToken, surfaceToken)) {
            throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "video session $sessionId not owned by surface")
        }
        return s
    }

    private fun requireLiveSessionLocked(session: ManagedSession, sessionId: Int) {
        if (session.released) {
            throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "video session $sessionId closed")
        }
    }
}
