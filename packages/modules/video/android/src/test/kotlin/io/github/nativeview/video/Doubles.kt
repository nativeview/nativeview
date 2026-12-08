package io.github.nativeview.video

import android.content.Context
import android.media.MediaPlayer
import android.net.Uri
import android.view.Surface
import android.view.SurfaceHolder
import io.github.nativeview.hybrid.VideoPlaybackState

/** Deterministic [MediaBackend] test double that lets tests drive exact MediaPlayer callbacks. */
internal class FakeMediaBackend : MediaBackend {
    var lastUri: Uri? = null
    var prepareCount: Int = 0
    var startCount: Int = 0
    var pauseCount: Int = 0
    var resetCount: Int = 0
    var releaseCount: Int = 0
    var lastSeekMs: Int? = null
    var leftVolume: Float = 1.0f
    var rightVolume: Float = 1.0f
    var loopingSetValues = ArrayList<Boolean>()
    var appliedPlaybackRate: Float? = null
    val rateHistory = ArrayList<Float>()
    val callLog = ArrayList<String>()
    var scalingMode: Int = MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT
    var displayHolder: SurfaceHolder? = null
    var displayHistory = ArrayList<SurfaceHolder?>()
    var failSetDataSource: Throwable? = null

    override var currentPositionMs: Long = 0L
    override var durationMs: Long = 0L
    override var videoWidth: Int = 0
    override var videoHeight: Int = 0
    override var isPlaying: Boolean = false

    var onPrepared: ((Long, Int, Int) -> Unit)? = null
        private set
    var onCompletion: (() -> Unit)? = null
        private set
    var onBufferingUpdate: ((Int) -> Unit)? = null
        private set
    var onSeekComplete: (() -> Unit)? = null
        private set
    var onVideoSizeChanged: ((Int, Int) -> Unit)? = null
        private set
    var onError: ((Int, Int) -> Boolean)? = null
        private set
    var onInfo: ((Int, Int) -> Boolean)? = null
        private set

    override fun setDataSource(context: Context, uri: Uri) {
        failSetDataSource?.let { throw it }
        lastUri = uri
        callLog.add("setDataSource:$uri")
    }

    override fun prepareAsync() {
        prepareCount++
        callLog.add("prepareAsync")
    }

    override fun start() {
        startCount++
        isPlaying = true
        callLog.add("start")
    }

    override fun pause() {
        pauseCount++
        isPlaying = false
        callLog.add("pause")
    }

    override fun reset() {
        resetCount++
        isPlaying = false
        currentPositionMs = 0L
        durationMs = 0L
        videoWidth = 0
        videoHeight = 0
        callLog.add("reset")
    }

    override fun release() {
        releaseCount++
        isPlaying = false
        callLog.add("release")
    }

    override fun seekTo(msec: Int) {
        lastSeekMs = msec
        currentPositionMs = msec.toLong()
        callLog.add("seekTo:$msec")
    }

    override fun setVolume(leftVolume: Float, rightVolume: Float) {
        this.leftVolume = leftVolume
        this.rightVolume = rightVolume
    }

    override fun setLooping(looping: Boolean) {
        loopingSetValues.add(looping)
    }

    override fun setPlaybackRate(rate: Float): Boolean {
        appliedPlaybackRate = rate
        rateHistory.add(rate)
        callLog.add("setPlaybackRate:$rate")
        return true
    }

    override fun setVideoScalingMode(mode: Int) {
        scalingMode = mode
        callLog.add("setVideoScalingMode:$mode")
    }

    override fun setDisplay(holder: SurfaceHolder?) {
        displayHolder = holder
        displayHistory.add(holder)
    }

    override fun setOnPreparedListener(listener: ((Long, Int, Int) -> Unit)?) {
        onPrepared = listener
    }

    override fun setOnCompletionListener(listener: (() -> Unit)?) {
        onCompletion = listener
    }

    override fun setOnBufferingUpdateListener(listener: ((Int) -> Unit)?) {
        onBufferingUpdate = listener
    }

    override fun setOnSeekCompleteListener(listener: (() -> Unit)?) {
        onSeekComplete = listener
    }

    override fun setOnVideoSizeChangedListener(listener: ((Int, Int) -> Unit)?) {
        onVideoSizeChanged = listener
    }

    override fun setOnErrorListener(listener: ((Int, Int) -> Boolean)?) {
        onError = listener
    }

    override fun setOnInfoListener(listener: ((Int, Int) -> Boolean)?) {
        onInfo = listener
    }

    fun triggerPrepared(durationMs: Long, width: Int, height: Int) {
        this.durationMs = durationMs
        this.videoWidth = width
        this.videoHeight = height
        onPrepared?.invoke(durationMs, width, height)
    }

    fun triggerCompletion() {
        isPlaying = false
        onCompletion?.invoke()
    }

    fun triggerBufferingUpdate(percent: Int) {
        onBufferingUpdate?.invoke(percent)
    }

    fun triggerSeekComplete() {
        onSeekComplete?.invoke()
    }

    fun triggerVideoSizeChanged(width: Int, height: Int) {
        this.videoWidth = width
        this.videoHeight = height
        onVideoSizeChanged?.invoke(width, height)
    }

    fun triggerError(what: Int, extra: Int): Boolean {
        isPlaying = false
        return onError?.invoke(what, extra) ?: false
    }

    fun triggerInfo(what: Int, extra: Int = 0): Boolean = onInfo?.invoke(what, extra) ?: false
}

internal sealed interface RecordedEvent {
    val surfaceToken: Long
    val sessionId: Int

    data class Ready(
        override val surfaceToken: Long,
        override val sessionId: Int,
        val durationMs: Long,
        val width: Int,
        val height: Int,
    ) : RecordedEvent

    data class StateChanged(
        override val surfaceToken: Long,
        override val sessionId: Int,
        val state: VideoPlaybackState,
    ) : RecordedEvent

    data class Progress(
        override val surfaceToken: Long,
        override val sessionId: Int,
        val positionMs: Long,
        val durationMs: Long,
        val bufferedMs: Long,
    ) : RecordedEvent

    data class Ended(
        override val surfaceToken: Long,
        override val sessionId: Int,
    ) : RecordedEvent

    data class Error(
        override val surfaceToken: Long,
        override val sessionId: Int,
        val code: Int,
        val message: String,
    ) : RecordedEvent
}

internal class RecordingEventSink : VideoEventSink {
    val events = ArrayList<RecordedEvent>()

    override fun emitReady(surfaceToken: Long, sessionId: Int, durationMs: Long, width: Int, height: Int) {
        events.add(RecordedEvent.Ready(surfaceToken, sessionId, durationMs, width, height))
    }

    override fun emitStateChanged(surfaceToken: Long, sessionId: Int, state: VideoPlaybackState) {
        events.add(RecordedEvent.StateChanged(surfaceToken, sessionId, state))
    }

    override fun emitProgress(surfaceToken: Long, sessionId: Int, positionMs: Long, durationMs: Long, bufferedMs: Long) {
        events.add(RecordedEvent.Progress(surfaceToken, sessionId, positionMs, durationMs, bufferedMs))
    }

    override fun emitEnded(surfaceToken: Long, sessionId: Int) {
        events.add(RecordedEvent.Ended(surfaceToken, sessionId))
    }

    override fun emitError(surfaceToken: Long, sessionId: Int, code: Int, message: String) {
        events.add(RecordedEvent.Error(surfaceToken, sessionId, code, message))
    }
}

internal class StubSurfaceHolder : SurfaceHolder {
    override fun addCallback(callback: SurfaceHolder.Callback) {}
    override fun removeCallback(callback: SurfaceHolder.Callback) {}
    override fun isCreating(): Boolean = false
    @Deprecated("Deprecated in Java")
    override fun setType(type: Int) {}
    override fun setFixedSize(width: Int, height: Int) {}
    override fun setSizeFromLayout() {}
    override fun setFormat(format: Int) {}
    override fun setKeepScreenOn(screenOn: Boolean) {}
    override fun lockCanvas(): android.graphics.Canvas? = null
    override fun lockCanvas(dirty: android.graphics.Rect?): android.graphics.Canvas? = null
    override fun unlockCanvasAndPost(canvas: android.graphics.Canvas?) {}
    override fun getSurfaceFrame(): android.graphics.Rect = android.graphics.Rect()
    override fun getSurface(): Surface? = null
}

internal class ValidSurfaceHolder(private val validSurface: Surface) : SurfaceHolder {
    val callbacks = ArrayList<SurfaceHolder.Callback>()
    override fun addCallback(callback: SurfaceHolder.Callback) {
        callbacks.add(callback)
    }
    override fun removeCallback(callback: SurfaceHolder.Callback) {
        callbacks.remove(callback)
    }
    override fun isCreating(): Boolean = false
    @Deprecated("Deprecated in Java")
    override fun setType(type: Int) {}
    override fun setFixedSize(width: Int, height: Int) {}
    override fun setSizeFromLayout() {}
    override fun setFormat(format: Int) {}
    override fun setKeepScreenOn(screenOn: Boolean) {}
    override fun lockCanvas(): android.graphics.Canvas? = null
    override fun lockCanvas(dirty: android.graphics.Rect?): android.graphics.Canvas? = null
    override fun unlockCanvasAndPost(canvas: android.graphics.Canvas?) {}
    override fun getSurfaceFrame(): android.graphics.Rect = android.graphics.Rect()
    override fun getSurface(): Surface = validSurface
}

internal class PausedCallbackEventSink(
    var onPaused: ((Int) -> Unit)? = null,
) : VideoEventSink {
    override fun emitReady(surfaceToken: Long, sessionId: Int, durationMs: Long, width: Int, height: Int) {}
    override fun emitStateChanged(surfaceToken: Long, sessionId: Int, state: VideoPlaybackState) {
        if (state == VideoPlaybackState.Paused) onPaused?.invoke(sessionId)
    }
    override fun emitProgress(surfaceToken: Long, sessionId: Int, positionMs: Long, durationMs: Long, bufferedMs: Long) {}
    override fun emitEnded(surfaceToken: Long, sessionId: Int) {}
    override fun emitError(surfaceToken: Long, sessionId: Int, code: Int, message: String) {}
}
