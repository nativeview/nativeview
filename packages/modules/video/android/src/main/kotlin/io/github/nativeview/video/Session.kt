package io.github.nativeview.video

import android.content.Context
import android.media.MediaPlayer
import android.net.Uri
import android.os.Handler
import android.view.SurfaceHolder
import io.github.nativeview.hybrid.VideoPlaybackSnapshot
import io.github.nativeview.hybrid.VideoPlaybackState
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode

/**
 * Callback notified when a session's decoded video dimensions change so presentation views can
 * recompute aspect-ratio (`CONTAIN` / `COVER` / `FILL`) layout.
 */
fun interface VideoSizeObserver {
    fun onVideoSizeChanged(width: Int, height: Int)
}

internal class SurfaceAttachment(
    val key: Any,
    var holder: SurfaceHolder?,
    val sizeObserver: VideoSizeObserver?,
)

private data class ProgressTick(
    val surfaceToken: Long,
    val sessionId: Int,
    val positionMs: Long,
    val durationMs: Long,
    val bufferedMs: Long,
)

/**
 * Per-session mutable state and `MediaBackend` callback state machine serialized exclusively by
 * [lock].
 *
 * Lock ordering invariant: [ManagedSession.lock] may be held around leaf `AndroidVideoHost.lock`
 * map operations during `createSession`, while `AndroidVideoHost.lock` is NEVER held while
 * acquiring [ManagedSession.lock], invoking [MediaBackend] Binder IPC, or calling [VideoEventSink].
 */
internal class ManagedSession(
    var sessionId: Int,
    val ownerSurfaceToken: Long,
    val backend: MediaBackend,
    private val eventSink: VideoEventSink,
    private val progressHandler: Handler,
    var sourceUri: String,
    var autoplay: Boolean,
    var volume: Float,
    var muted: Boolean,
    var looping: Boolean,
    var playbackRate: Float,
    var allowBackgroundAudio: Boolean,
    var progressIntervalMs: Int,
    var state: VideoPlaybackState,
) {
    val lock = Any()

    var prepared: Boolean = false
    var pendingPlay: Boolean = false
    var atEnd: Boolean = false
    var pendingSeekOnPrepareMs: Long? = null
    var pendingSeekPositionMs: Long? = null
    var appliedPlaybackRate: Float = 1.0f
    var videoScalingMode: Int = MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT
    var positionMs: Long = 0L
    var durationMs: Long = 0L
    var bufferedMs: Long = 0L
    var videoWidth: Int = 0
    var videoHeight: Int = 0
    var released: Boolean = false
    var sourceGeneration: Long = 0L
    var progressTimerGeneration: Long = 0L
    var progressRunnable: Runnable? = null
    val attachments = ArrayList<SurfaceAttachment>()

    fun effectiveVolume(): Float = if (muted) 0.0f else volume

    fun isLiveSource(gen: Long): Boolean = !released && sourceGeneration == gen

    fun activeHolder(): SurfaceHolder? = attachments.lastOrNull { it.holder != null }?.holder

    fun applyAudioLocked() {
        val eff = effectiveVolume()
        backend.setVolume(eff, eff)
        // Always keep MediaPlayer's internal looping disabled so OnCompletionListener always fires
        // and we emit `Ended` consistently across platforms before looping manually.
        backend.setLooping(false)
    }

    fun applyRateIfNeededLocked() {
        if (appliedPlaybackRate != playbackRate) {
            if (backend.setPlaybackRate(playbackRate)) {
                appliedPlaybackRate = playbackRate
            }
        }
    }

    fun applyScalingModeLocked() {
        if (sourceUri.isNotEmpty() || prepared) {
            backend.setVideoScalingMode(videoScalingMode)
        }
    }

    fun cancelProgressTimerLocked() {
        progressTimerGeneration++
        progressRunnable?.let { progressHandler.removeCallbacks(it) }
        progressRunnable = null
    }

    fun pauseLocked(): Boolean {
        pendingPlay = false
        cancelProgressTimerLocked()
        if (prepared && pendingSeekOnPrepareMs == null && pendingSeekPositionMs == null) {
            positionMs = backend.currentPositionMs
        }
        val changed = state != VideoPlaybackState.Paused
        state = VideoPlaybackState.Paused
        if (prepared) {
            backend.pause()
        }
        return changed
    }

    fun maybeAutoPauseOnNoActiveSurfaceLocked(activeHolder: SurfaceHolder?): Boolean {
        if (activeHolder != null || allowBackgroundAudio) return false
        if (state == VideoPlaybackState.Playing || state == VideoPlaybackState.Buffering) {
            return pauseLocked()
        }
        if (pendingPlay) {
            pendingPlay = false
        }
        return false
    }

    fun loadValidatedSourceLocked(appContext: Context, uri: String, gen: Long): String? {
        return try {
            backend.setDataSource(appContext, Uri.parse(uri).normalizeScheme())
            applyScalingModeLocked()
            backend.prepareAsync()
            null
        } catch (t: Throwable) {
            handleLoadFailureLocked(gen, t.message ?: "Failed to load media source")
        }
    }

    private fun handleLoadFailureLocked(gen: Long, message: String): String? {
        if (!isLiveSource(gen)) return null
        cancelProgressTimerLocked()
        prepared = false
        pendingPlay = false
        atEnd = false
        pendingSeekOnPrepareMs = null
        pendingSeekPositionMs = null
        state = VideoPlaybackState.Failed
        return message
    }

    fun wireBackendListenersLocked() {
        val gen = sourceGeneration
        backend.setOnPreparedListener { d, w, h -> onBackendPrepared(gen, d, w, h) }
        backend.setOnCompletionListener { onBackendCompletion(gen) }
        backend.setOnBufferingUpdateListener { pct -> onBackendBufferingUpdate(gen, pct) }
        backend.setOnSeekCompleteListener { onBackendSeekComplete(gen) }
        backend.setOnVideoSizeChangedListener { w, h -> onBackendVideoSizeChanged(gen, w, h) }
        backend.setOnErrorListener { what, extra -> onBackendError(gen, what, extra) }
        backend.setOnInfoListener { what, extra -> onBackendInfo(gen, what, extra) }
    }

    fun syncProgressTimerLocked() {
        cancelProgressTimerLocked()
        val intervalMs = progressIntervalMs
        if (released || intervalMs <= 0 || state != VideoPlaybackState.Playing) return
        val gen = progressTimerGeneration
        val runnable = object : Runnable {
            override fun run() {
                val tick = synchronized(lock) {
                    if (released || progressTimerGeneration != gen ||
                        state != VideoPlaybackState.Playing || progressIntervalMs <= 0
                    ) {
                        if (progressTimerGeneration == gen) progressRunnable = null
                        return
                    }
                    val pos = if (prepared && pendingSeekPositionMs == null) {
                        backend.currentPositionMs
                    } else {
                        positionMs
                    }
                    positionMs = pos
                    val dur = durationMs.takeIf { it > 0L } ?: backend.durationMs
                    if (dur > 0L) durationMs = dur
                    progressHandler.postDelayed(this, progressIntervalMs.toLong())
                    ProgressTick(ownerSurfaceToken, sessionId, pos, durationMs, bufferedMs)
                }
                if (tick.surfaceToken != 0L) {
                    eventSink.emitProgress(tick.surfaceToken, tick.sessionId, tick.positionMs, tick.durationMs, tick.bufferedMs)
                }
            }
        }
        progressRunnable = runnable
        progressHandler.postDelayed(runnable, intervalMs.toLong())
    }

    fun snapshotLocked(): VideoPlaybackSnapshot {
        val livePos = if (prepared && pendingSeekOnPrepareMs == null && pendingSeekPositionMs == null && state == VideoPlaybackState.Playing) {
            backend.currentPositionMs.also { positionMs = it }
        } else {
            positionMs
        }
        return VideoPlaybackSnapshot(
            positionMs = livePos,
            durationMs = durationMs,
            bufferedMs = bufferedMs,
            volume = volume,
            playbackRate = playbackRate,
            videoWidth = videoWidth,
            videoHeight = videoHeight,
            state = state,
            muted = muted,
            looping = looping,
            allowBackgroundAudio = allowBackgroundAudio,
            reserved = 0,
        )
    }

    private fun onBackendPrepared(gen: Long, rawDurationMs: Long, rawWidth: Int, rawHeight: Int) {
        val normDur = rawDurationMs.coerceAtLeast(0L)
        val normW = rawWidth.coerceAtLeast(0)
        val normH = rawHeight.coerceAtLeast(0)
        val nextState: VideoPlaybackState
        val observers: List<VideoSizeObserver>
        val sid: Int
        synchronized(lock) {
            if (!isLiveSource(gen)) return
            sid = sessionId
            prepared = true
            atEnd = false
            durationMs = normDur
            videoWidth = normW
            videoHeight = normH
            val pendingSeek = pendingSeekOnPrepareMs?.let { t ->
                if (normDur > 0L) t.coerceAtMost(normDur) else t
            }
            pendingSeekOnPrepareMs = null
            applyAudioLocked()
            applyScalingModeLocked()
            if (pendingSeek != null) {
                positionMs = pendingSeek
                pendingSeekPositionMs = pendingSeek
                backend.seekTo(pendingSeek.coerceAtMost(Int.MAX_VALUE.toLong()).toInt())
            }
            val shouldStart = pendingPlay
            pendingPlay = false
            nextState = if (shouldStart) VideoPlaybackState.Playing else VideoPlaybackState.Ready
            state = nextState
            if (shouldStart) {
                backend.start()
                applyRateIfNeededLocked()
                syncProgressTimerLocked()
            } else {
                cancelProgressTimerLocked()
            }
            observers = attachments.mapNotNull { it.sizeObserver }
        }
        if (normW > 0 && normH > 0) for (obs in observers) obs.onVideoSizeChanged(normW, normH)
        if (ownerSurfaceToken != 0L) {
            eventSink.emitReady(ownerSurfaceToken, sid, normDur, normW, normH)
            eventSink.emitStateChanged(ownerSurfaceToken, sid, nextState)
        }
    }

    private fun onBackendCompletion(gen: Long) {
        val sid: Int
        val shouldLoop = synchronized(lock) {
            if (!isLiveSource(gen)) return
            sid = sessionId
            if (looping) {
                positionMs = 0L
                atEnd = false
                pendingSeekPositionMs = 0L
                state = VideoPlaybackState.Playing
                backend.seekTo(0)
                backend.start()
                applyRateIfNeededLocked()
                syncProgressTimerLocked()
                true
            } else {
                cancelProgressTimerLocked()
                atEnd = true
                pendingSeekPositionMs = null
                state = VideoPlaybackState.Ended
                if (durationMs > 0L) positionMs = durationMs
                false
            }
        }
        if (ownerSurfaceToken != 0L) {
            eventSink.emitEnded(ownerSurfaceToken, sid)
            if (!shouldLoop) {
                eventSink.emitStateChanged(ownerSurfaceToken, sid, VideoPlaybackState.Ended)
            }
        }
    }

    private fun onBackendBufferingUpdate(gen: Long, percent: Int) {
        synchronized(lock) {
            if (!isLiveSource(gen)) return
            val pct = percent.coerceIn(0, 100)
            val dur = durationMs.takeIf { it > 0L } ?: backend.durationMs
            if (dur > 0L) {
                durationMs = dur
                bufferedMs = (dur * pct) / 100L
            }
        }
    }

    private fun onBackendSeekComplete(gen: Long) {
        synchronized(lock) {
            if (!isLiveSource(gen)) return
            pendingSeekPositionMs = null
        }
    }

    private fun onBackendVideoSizeChanged(gen: Long, width: Int, height: Int) {
        val normW = width.coerceAtLeast(0)
        val normH = height.coerceAtLeast(0)
        val observers = synchronized(lock) {
            if (!isLiveSource(gen)) return
            videoWidth = normW
            videoHeight = normH
            attachments.mapNotNull { it.sizeObserver }
        }
        if (normW > 0 && normH > 0) for (obs in observers) obs.onVideoSizeChanged(normW, normH)
    }

    private fun onBackendError(gen: Long, what: Int, extra: Int): Boolean {
        val sid: Int
        synchronized(lock) {
            if (!isLiveSource(gen)) return true
            sid = sessionId
            cancelProgressTimerLocked()
            prepared = false
            pendingPlay = false
            atEnd = false
            pendingSeekOnPrepareMs = null
            pendingSeekPositionMs = null
            state = VideoPlaybackState.Failed
        }
        if (ownerSurfaceToken != 0L) {
            eventSink.emitError(ownerSurfaceToken, sid, what, "MediaPlayer error (what=$what, extra=$extra)")
            eventSink.emitStateChanged(ownerSurfaceToken, sid, VideoPlaybackState.Failed)
        }
        return true
    }

    private fun onBackendInfo(gen: Long, what: Int, extra: Int): Boolean {
        val sid: Int
        val nextState = synchronized(lock) {
            if (!isLiveSource(gen)) return false
            sid = sessionId
            when (what) {
                MediaPlayer.MEDIA_INFO_BUFFERING_START -> if (state == VideoPlaybackState.Playing) {
                    cancelProgressTimerLocked()
                    state = VideoPlaybackState.Buffering
                    VideoPlaybackState.Buffering
                } else null
                MediaPlayer.MEDIA_INFO_BUFFERING_END -> if (state == VideoPlaybackState.Buffering) {
                    state = VideoPlaybackState.Playing
                    applyRateIfNeededLocked()
                    syncProgressTimerLocked()
                    VideoPlaybackState.Playing
                } else null
                else -> null
            }
        } ?: return false
        if (ownerSurfaceToken != 0L) {
            eventSink.emitStateChanged(ownerSurfaceToken, sid, nextState)
        }
        return true
    }
}

/**
 * Canonicalizes a packed `NvSurfaceToken` (`low 32 = SurfaceId`, `high 32 = reload_gen`).
 * Matches Rust `SurfaceId::is_null()` where the 24-bit slot index (`0x00FF_FFFF`) == 0 is null.
 */
internal fun canonicalizeSurfaceToken(token: Long): Long =
    if ((token and 0x00FF_FFFFL) == 0L) 0L else token

internal fun matchesSurfaceToken(owner: Long, caller: Long): Boolean {
    val cOwner = canonicalizeSurfaceToken(owner)
    val cCaller = canonicalizeSurfaceToken(caller)
    return cOwner == 0L || cCaller == 0L || cOwner == cCaller
}

/** Saturates an unsigned wire `u32` (stored in signed Kotlin [Int]) into `0..Int.MAX_VALUE`. */
internal fun normalizeUnsignedIntervalMs(raw: Int): Int =
    if (raw < 0) Int.MAX_VALUE else raw

/** Saturates an unsigned wire `u64` (stored in signed Kotlin [Long]) against optional [durationMs]. */
internal fun clampUnsignedSeekMs(rawPositionMs: Long, durationMs: Long): Long {
    val saturated = if (rawPositionMs < 0L) Long.MAX_VALUE else rawPositionMs
    return if (durationMs > 0L) saturated.coerceAtMost(durationMs) else saturated
}

internal fun mediaScalingModeForFit(fitMode: Int): Int =
    if (fitMode == VideoResizeMode.COVER) {
        MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT_WITH_CROPPING
    } else {
        MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT
    }
