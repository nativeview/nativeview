package io.github.nativeview.video

import android.view.SurfaceHolder
import io.github.nativeview.hybrid.VideoPlaybackSnapshot
import io.github.nativeview.hybrid.VideoPlaybackState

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

internal class ManagedSession(
    val sessionId: Int,
    val ownerSurfaceToken: Long,
    val backend: MediaBackend,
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
    var prepared: Boolean = false
    var pendingPlay: Boolean = false
    var pendingSeekMs: Long? = null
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

    fun snapshot(): VideoPlaybackSnapshot {
        val livePos = if (prepared && pendingSeekMs == null && state == VideoPlaybackState.Playing) {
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

    fun activeHolder(): SurfaceHolder? = attachments.lastOrNull { it.holder != null }?.holder
}

internal fun canonicalizeSurfaceToken(token: Long): Long =
    if ((token and 0xFFFF_FFFFL) == 0L) 0L else token

internal fun matchesSurfaceToken(owner: Long, caller: Long): Boolean {
    val cOwner = canonicalizeSurfaceToken(owner)
    val cCaller = canonicalizeSurfaceToken(caller)
    return cOwner == 0L || cCaller == 0L || cOwner == cCaller
}
