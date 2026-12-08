package io.github.nativeview.video.example

import android.content.Context
import android.media.MediaPlayer
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.view.SurfaceHolder
import io.github.nativeview.hybrid.VideoPlaybackState
import io.github.nativeview.video.MediaBackend
import io.github.nativeview.video.VideoEventSink

/**
 * Forwarding [VideoEventSink] that routes push events from [io.github.nativeview.video.AndroidVideoHost]
 * to a detachable UI controller and clears cleanly in `onDestroy`.
 */
class DetachableVideoEventSink(
    @Volatile var delegate: VideoEventSink? = null,
    private val mainHandler: Handler? = null,
) : VideoEventSink {

    fun detach() {
        delegate = null
    }

    private inline fun deliver(crossinline action: (VideoEventSink) -> Unit) {
        val target = delegate ?: return
        val handler = mainHandler
        if (handler == null || Looper.myLooper() == handler.looper) {
            action(target)
        } else {
            handler.post {
                val active = delegate ?: return@post
                action(active)
            }
        }
    }

    override fun emitReady(surfaceToken: Long, sessionId: Int, durationMs: Long, width: Int, height: Int) {
        deliver { it.emitReady(surfaceToken, sessionId, durationMs, width, height) }
    }

    override fun emitStateChanged(surfaceToken: Long, sessionId: Int, state: VideoPlaybackState) {
        deliver { it.emitStateChanged(surfaceToken, sessionId, state) }
    }

    override fun emitProgress(
        surfaceToken: Long,
        sessionId: Int,
        positionMs: Long,
        durationMs: Long,
        bufferedMs: Long,
    ) {
        deliver { it.emitProgress(surfaceToken, sessionId, positionMs, durationMs, bufferedMs) }
    }

    override fun emitEnded(surfaceToken: Long, sessionId: Int) {
        deliver { it.emitEnded(surfaceToken, sessionId) }
    }

    override fun emitError(surfaceToken: Long, sessionId: Int, code: Int, message: String) {
        deliver { it.emitError(surfaceToken, sessionId, code, message) }
    }
}

/**
 * Deterministic in-process [MediaBackend] used in Offline Driver mode so the full
 * [io.github.nativeview.video.AndroidVideoHost] state machine, [io.github.nativeview.video.VideoPlayerContainerView],
 * [io.github.nativeview.video.SurfaceSizing], and [VideoEventSink] run interactively without network access.
 */
class OfflineMediaBackend(
    private val mainHandler: Handler = Handler(Looper.getMainLooper()),
    private val defaultDurationMs: Long = DEFAULT_DURATION_MS,
    private val defaultWidth: Int = DEFAULT_VIDEO_WIDTH,
    private val defaultHeight: Int = DEFAULT_VIDEO_HEIGHT,
) : MediaBackend {

    private val lock = Any()
    private var released: Boolean = false
    private var sourceGeneration: Long = 0L

    var lastUri: Uri? = null
        private set
    var leftVolume: Float = 1.0f
        private set
    var rightVolume: Float = 1.0f
        private set
    var appliedRate: Float = 1.0f
        private set
    var scalingMode: Int = MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT
        private set
    var displayHolder: SurfaceHolder? = null
        private set

    override var currentPositionMs: Long = 0L
        private set
    override var durationMs: Long = 0L
        private set
    override var videoWidth: Int = 0
        private set
    override var videoHeight: Int = 0
        private set
    override var isPlaying: Boolean = false
        private set

    private var onPrepared: ((Long, Int, Int) -> Unit)? = null
    private var onCompletion: (() -> Unit)? = null
    private var onBufferingUpdate: ((Int) -> Unit)? = null
    private var onSeekComplete: (() -> Unit)? = null
    private var onVideoSizeChanged: ((Int, Int) -> Unit)? = null
    private var onError: ((Int, Int) -> Boolean)? = null
    private var onInfo: ((Int, Int) -> Boolean)? = null

    override fun setDataSource(context: Context, uri: Uri) {
        synchronized(lock) {
            check(!released) { "OfflineMediaBackend already released" }
            lastUri = uri
            sourceGeneration++
            currentPositionMs = 0L
        }
    }

    override fun prepareAsync() {
        val gen: Long
        val preparedCb: ((Long, Int, Int) -> Unit)?
        val bufferingCb: ((Int) -> Unit)?
        synchronized(lock) {
            check(!released) { "OfflineMediaBackend already released" }
            gen = sourceGeneration
            durationMs = defaultDurationMs
            videoWidth = defaultWidth
            videoHeight = defaultHeight
            preparedCb = onPrepared
            bufferingCb = onBufferingUpdate
        }
        val deliver = {
            val shouldDeliver = synchronized(lock) { !released && sourceGeneration == gen }
            if (shouldDeliver) {
                preparedCb?.invoke(defaultDurationMs, defaultWidth, defaultHeight)
                bufferingCb?.invoke(50)
            }
        }
        // Always post asynchronously so AndroidVideoHost emits Loading before Ready,
        // matching real android.media.MediaPlayer.prepareAsync() ordering.
        mainHandler.post(deliver)
    }

    override fun start() {
        synchronized(lock) {
            if (released) return
            isPlaying = true
        }
    }

    override fun pause() {
        synchronized(lock) {
            if (released) return
            isPlaying = false
        }
    }

    override fun reset() {
        synchronized(lock) {
            if (released) return
            sourceGeneration++
            isPlaying = false
            currentPositionMs = 0L
            durationMs = 0L
            videoWidth = 0
            videoHeight = 0
        }
    }

    override fun release() {
        synchronized(lock) {
            if (released) return
            released = true
            isPlaying = false
            displayHolder = null
            onPrepared = null
            onCompletion = null
            onBufferingUpdate = null
            onSeekComplete = null
            onVideoSizeChanged = null
            onError = null
            onInfo = null
        }
    }

    override fun seekTo(msec: Int) {
        val cb = synchronized(lock) {
            if (released) return
            val clamped = msec.toLong().coerceAtLeast(0L)
            currentPositionMs = if (durationMs > 0L) clamped.coerceAtMost(durationMs) else clamped
            onSeekComplete
        }
        cb?.invoke()
    }

    override fun setVolume(leftVolume: Float, rightVolume: Float) {
        synchronized(lock) {
            if (released) return
            this.leftVolume = leftVolume
            this.rightVolume = rightVolume
        }
    }

    override fun setLooping(looping: Boolean) {
        // AndroidVideoHost intentionally keeps native MediaPlayer looping disabled and handles
        // looping through OnCompletionListener so Ended events remain uniform across platforms.
    }

    override fun setPlaybackRate(rate: Float): Boolean {
        synchronized(lock) {
            if (released) return false
            appliedRate = rate
            return true
        }
    }

    override fun setVideoScalingMode(mode: Int) {
        synchronized(lock) {
            if (released) return
            scalingMode = mode
        }
    }

    override fun setDisplay(holder: SurfaceHolder?) {
        synchronized(lock) {
            if (released) return
            displayHolder = holder
        }
    }

    override fun setOnPreparedListener(listener: ((durationMs: Long, width: Int, height: Int) -> Unit)?) {
        synchronized(lock) { onPrepared = listener }
    }

    override fun setOnCompletionListener(listener: (() -> Unit)?) {
        synchronized(lock) { onCompletion = listener }
    }

    override fun setOnBufferingUpdateListener(listener: ((percent: Int) -> Unit)?) {
        synchronized(lock) { onBufferingUpdate = listener }
    }

    override fun setOnSeekCompleteListener(listener: (() -> Unit)?) {
        synchronized(lock) { onSeekComplete = listener }
    }

    override fun setOnVideoSizeChangedListener(listener: ((width: Int, height: Int) -> Unit)?) {
        synchronized(lock) { onVideoSizeChanged = listener }
    }

    override fun setOnErrorListener(listener: ((what: Int, extra: Int) -> Boolean)?) {
        synchronized(lock) { onError = listener }
    }

    override fun setOnInfoListener(listener: ((what: Int, extra: Int) -> Boolean)?) {
        synchronized(lock) { onInfo = listener }
    }

    fun simulateAdvance(deltaMs: Long) {
        synchronized(lock) {
            if (released || !isPlaying) return
            val next = (currentPositionMs + deltaMs).coerceAtLeast(0L)
            currentPositionMs = if (durationMs > 0L) next.coerceAtMost(durationMs) else next
        }
    }

    fun simulateCompletion() {
        val cb = synchronized(lock) {
            if (released) return
            isPlaying = false
            onCompletion
        }
        cb?.invoke()
    }

    fun simulateVideoSize(width: Int, height: Int) {
        val cb = synchronized(lock) {
            if (released) return
            videoWidth = width.coerceAtLeast(0)
            videoHeight = height.coerceAtLeast(0)
            onVideoSizeChanged
        }
        cb?.invoke(width, height)
    }

    fun simulateError(what: Int = MediaPlayer.MEDIA_ERROR_IO, extra: Int = -1004) {
        val cb = synchronized(lock) {
            if (released) return
            isPlaying = false
            onError
        }
        cb?.invoke(what, extra)
    }

    companion object {
        const val DEFAULT_DURATION_MS: Long = 90_000L
        const val DEFAULT_VIDEO_WIDTH: Int = 1920
        const val DEFAULT_VIDEO_HEIGHT: Int = 1080
    }
}
