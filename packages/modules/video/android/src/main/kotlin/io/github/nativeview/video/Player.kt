package io.github.nativeview.video

import android.content.Context
import android.media.AudioAttributes
import android.media.MediaPlayer
import android.net.Uri
import android.os.Build
import android.view.SurfaceHolder
import io.github.nativeview.hybrid.VideoHostBridge
import io.github.nativeview.hybrid.VideoPlaybackState

/**
 * Thin player engine seam around [MediaPlayer] so production code uses real Android media
 * decoding while Robolectric tests can test both real [MediaPlayer] and deterministic callbacks.
 */
interface MediaBackend {
    fun setDataSource(context: Context, uri: Uri)
    fun prepareAsync()
    fun start()
    fun pause()
    fun stop()
    fun reset()
    fun release()
    fun seekTo(msec: Int)
    fun setVolume(leftVolume: Float, rightVolume: Float)
    fun setLooping(looping: Boolean)
    fun setPlaybackRate(rate: Float): Boolean
    fun setDisplay(holder: SurfaceHolder?)

    val currentPositionMs: Long
    val durationMs: Long
    val videoWidth: Int
    val videoHeight: Int
    val isPlaying: Boolean

    fun setOnPreparedListener(listener: ((durationMs: Long, width: Int, height: Int) -> Unit)?)
    fun setOnCompletionListener(listener: (() -> Unit)?)
    fun setOnBufferingUpdateListener(listener: ((percent: Int) -> Unit)?)
    fun setOnVideoSizeChangedListener(listener: ((width: Int, height: Int) -> Unit)?)
    fun setOnErrorListener(listener: ((what: Int, extra: Int) -> Boolean)?)
    fun setOnInfoListener(listener: ((what: Int, extra: Int) -> Boolean)?)
}

fun interface MediaBackendFactory {
    fun create(): MediaBackend
}

/** Production [MediaBackend] backed directly by `android.media.MediaPlayer`. */
class AndroidMediaBackend(
    private val player: MediaPlayer = MediaPlayer(),
) : MediaBackend {
    private var released = false

    override fun setDataSource(context: Context, uri: Uri) {
        if (released) return
        player.setAudioAttributes(
            AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                .build(),
        )
        player.setDataSource(context, uri)
    }

    override fun prepareAsync() {
        if (!released) player.prepareAsync()
    }

    override fun start() {
        if (!released) player.start()
    }

    override fun pause() {
        if (!released && runCatching { player.isPlaying }.getOrDefault(false)) {
            player.pause()
        }
    }

    override fun stop() {
        if (!released) runCatching { player.stop() }
    }

    override fun reset() {
        if (!released) runCatching { player.reset() }
    }

    override fun release() {
        if (released) return
        released = true
        runCatching {
            player.setOnPreparedListener(null)
            player.setOnCompletionListener(null)
            player.setOnBufferingUpdateListener(null)
            player.setOnVideoSizeChangedListener(null)
            player.setOnErrorListener(null)
            player.setOnInfoListener(null)
            player.setDisplay(null)
            player.release()
        }
    }

    override fun seekTo(msec: Int) {
        if (!released) player.seekTo(msec.coerceAtLeast(0))
    }

    override fun setVolume(leftVolume: Float, rightVolume: Float) {
        if (!released) player.setVolume(leftVolume, rightVolume)
    }

    override fun setLooping(looping: Boolean) {
        if (!released) player.isLooping = looping
    }

    override fun setPlaybackRate(rate: Float): Boolean {
        if (released || Build.VERSION.SDK_INT < Build.VERSION_CODES.M) return false
        return try {
            val params = player.playbackParams
            params.speed = rate
            player.playbackParams = params
            true
        } catch (_: Throwable) {
            false
        }
    }

    override fun setDisplay(holder: SurfaceHolder?) {
        if (!released) {
            runCatching { player.setDisplay(holder) }
        }
    }

    override val currentPositionMs: Long
        get() = if (released) 0L else runCatching { player.currentPosition.toLong().coerceAtLeast(0L) }.getOrDefault(0L)

    override val durationMs: Long
        get() = if (released) 0L else runCatching { player.duration.toLong().coerceAtLeast(0L) }.getOrDefault(0L)

    override val videoWidth: Int
        get() = if (released) 0 else runCatching { player.videoWidth.coerceAtLeast(0) }.getOrDefault(0)

    override val videoHeight: Int
        get() = if (released) 0 else runCatching { player.videoHeight.coerceAtLeast(0) }.getOrDefault(0)

    override val isPlaying: Boolean
        get() = !released && runCatching { player.isPlaying }.getOrDefault(false)

    override fun setOnPreparedListener(listener: ((durationMs: Long, width: Int, height: Int) -> Unit)?) {
        if (released) return
        player.setOnPreparedListener(
            listener?.let { cb ->
                MediaPlayer.OnPreparedListener { mp ->
                    val dur = runCatching { mp.duration.toLong().coerceAtLeast(0L) }.getOrDefault(0L)
                    val w = runCatching { mp.videoWidth.coerceAtLeast(0) }.getOrDefault(0)
                    val h = runCatching { mp.videoHeight.coerceAtLeast(0) }.getOrDefault(0)
                    cb(dur, w, h)
                }
            },
        )
    }

    override fun setOnCompletionListener(listener: (() -> Unit)?) {
        if (released) return
        player.setOnCompletionListener(listener?.let { cb -> MediaPlayer.OnCompletionListener { cb() } })
    }

    override fun setOnBufferingUpdateListener(listener: ((percent: Int) -> Unit)?) {
        if (released) return
        player.setOnBufferingUpdateListener(
            listener?.let { cb -> MediaPlayer.OnBufferingUpdateListener { _, percent -> cb(percent) } },
        )
    }

    override fun setOnVideoSizeChangedListener(listener: ((width: Int, height: Int) -> Unit)?) {
        if (released) return
        player.setOnVideoSizeChangedListener(
            listener?.let { cb ->
                MediaPlayer.OnVideoSizeChangedListener { _, width, height ->
                    cb(width.coerceAtLeast(0), height.coerceAtLeast(0))
                }
            },
        )
    }

    override fun setOnErrorListener(listener: ((what: Int, extra: Int) -> Boolean)?) {
        if (released) return
        player.setOnErrorListener(
            listener?.let { cb -> MediaPlayer.OnErrorListener { _, what, extra -> cb(what, extra) } },
        )
    }

    override fun setOnInfoListener(listener: ((what: Int, extra: Int) -> Boolean)?) {
        if (released) return
        player.setOnInfoListener(
            listener?.let { cb -> MediaPlayer.OnInfoListener { _, what, extra -> cb(what, extra) } },
        )
    }

    companion object {
        val DEFAULT_FACTORY: MediaBackendFactory = MediaBackendFactory { AndroidMediaBackend() }
    }
}

/** Injectable push-event sink for [AndroidVideoHost]. */
interface VideoEventSink {
    fun emitReady(surfaceToken: Long, sessionId: Int, durationMs: Long, width: Int, height: Int)
    fun emitStateChanged(surfaceToken: Long, sessionId: Int, state: VideoPlaybackState)
    fun emitProgress(surfaceToken: Long, sessionId: Int, positionMs: Long, durationMs: Long, bufferedMs: Long)
    fun emitEnded(surfaceToken: Long, sessionId: Int)
    fun emitError(surfaceToken: Long, sessionId: Int, code: Int, message: String)
}

/** Default [VideoEventSink] forwarding to JNI [VideoHostBridge] when sink pointers are attached. */
class BridgeVideoEventSink(
    fnPtr: Long = 0L,
    ctxPtr: Long = 0L,
) : VideoEventSink {
    data class SinkPointers(val fnPtr: Long, val ctxPtr: Long)

    @Volatile
    private var pointers: SinkPointers? = if (fnPtr != 0L) SinkPointers(fnPtr, ctxPtr) else null

    fun attach(fnPtr: Long, ctxPtr: Long = 0L) {
        pointers = if (fnPtr != 0L) SinkPointers(fnPtr, ctxPtr) else null
    }

    fun detach() {
        pointers = null
    }

    fun currentPointers(): SinkPointers? = pointers

    override fun emitReady(surfaceToken: Long, sessionId: Int, durationMs: Long, width: Int, height: Int) {
        val p = pointers ?: return
        if (surfaceToken == 0L) return
        VideoHostBridge.emitReady(p.fnPtr, p.ctxPtr, surfaceToken, sessionId, durationMs, width, height)
    }

    override fun emitStateChanged(surfaceToken: Long, sessionId: Int, state: VideoPlaybackState) {
        val p = pointers ?: return
        if (surfaceToken == 0L) return
        VideoHostBridge.emitStateChanged(p.fnPtr, p.ctxPtr, surfaceToken, sessionId, state)
    }

    override fun emitProgress(
        surfaceToken: Long,
        sessionId: Int,
        positionMs: Long,
        durationMs: Long,
        bufferedMs: Long,
    ) {
        val p = pointers ?: return
        if (surfaceToken == 0L) return
        VideoHostBridge.emitProgress(p.fnPtr, p.ctxPtr, surfaceToken, sessionId, positionMs, durationMs, bufferedMs)
    }

    override fun emitEnded(surfaceToken: Long, sessionId: Int) {
        val p = pointers ?: return
        if (surfaceToken == 0L) return
        VideoHostBridge.emitEnded(p.fnPtr, p.ctxPtr, surfaceToken, sessionId)
    }

    override fun emitError(surfaceToken: Long, sessionId: Int, code: Int, message: String) {
        val p = pointers ?: return
        if (surfaceToken == 0L) return
        VideoHostBridge.emitError(p.fnPtr, p.ctxPtr, surfaceToken, sessionId, code, message)
    }
}
