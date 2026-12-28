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
 * decoding while Robolectric tests can verify both real `ShadowMediaPlayer` and deterministic mocks.
 */
interface MediaBackend {
    fun setDataSource(context: Context, uri: Uri)
    fun prepareAsync()
    fun start()
    fun pause()
    fun reset()
    fun release()
    fun seekTo(msec: Int)
    fun setVolume(leftVolume: Float, rightVolume: Float)
    fun setLooping(looping: Boolean)
    fun setPlaybackRate(rate: Float): Boolean
    fun setVideoScalingMode(mode: Int)
    fun setDisplay(holder: SurfaceHolder?)

    val currentPositionMs: Long
    val durationMs: Long
    val videoWidth: Int
    val videoHeight: Int
    val isPlaying: Boolean

    fun setOnPreparedListener(listener: ((durationMs: Long, width: Int, height: Int) -> Unit)?)
    fun setOnCompletionListener(listener: (() -> Unit)?)
    fun setOnBufferingUpdateListener(listener: ((percent: Int) -> Unit)?)
    fun setOnSeekCompleteListener(listener: (() -> Unit)?)
    fun setOnVideoSizeChangedListener(listener: ((width: Int, height: Int) -> Unit)?)
    fun setOnErrorListener(listener: ((what: Int, extra: Int) -> Boolean)?)
    fun setOnInfoListener(listener: ((what: Int, extra: Int) -> Boolean)?)
}

fun interface MediaBackendFactory {
    fun create(): MediaBackend
}

/**
 * Production thread-safe [MediaBackend] backed directly by `android.media.MediaPlayer`.
 *
 * Every [MediaPlayer] call is serialized under [playerLock] and guarded against post-release or
 * out-of-state [IllegalStateException]s.
 */
class AndroidMediaBackend(
    private val player: MediaPlayer = MediaPlayer(),
) : MediaBackend {
    private val playerLock = Any()

    @Volatile
    private var released: Boolean = false
    private var loopbackDataSource: LoopbackMediaDataSource? = null

    override fun setDataSource(context: Context, uri: Uri) {
        synchronized(playerLock) {
            if (released) throw IllegalStateException("MediaPlayer already released")
            runCatching { loopbackDataSource?.close() }
            loopbackDataSource = null
            player.setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                    .build(),
            )
            val loopback = LoopbackMediaDataSource.fromUri(uri)
            if (loopback != null) {
                loopbackDataSource = loopback
                player.setDataSource(loopback)
            } else {
                player.setDataSource(context, uri)
            }
        }
    }

    override fun prepareAsync() {
        synchronized(playerLock) {
            if (released) throw IllegalStateException("MediaPlayer already released")
            player.prepareAsync()
        }
    }

    override fun start() {
        synchronized(playerLock) {
            if (released) return
            runCatching { player.start() }
        }
    }

    override fun pause() {
        synchronized(playerLock) {
            if (released) return
            runCatching {
                if (player.isPlaying) player.pause()
            }
        }
    }

    override fun reset() {
        synchronized(playerLock) {
            if (released) return
            runCatching { loopbackDataSource?.close() }
            loopbackDataSource = null
            runCatching { player.reset() }
        }
    }

    override fun release() {
        synchronized(playerLock) {
            if (released) return
            released = true
            runCatching { loopbackDataSource?.close() }
            loopbackDataSource = null
            runCatching {
                player.setOnPreparedListener(null)
                player.setOnCompletionListener(null)
                player.setOnBufferingUpdateListener(null)
                player.setOnSeekCompleteListener(null)
                player.setOnVideoSizeChangedListener(null)
                player.setOnErrorListener(null)
                player.setOnInfoListener(null)
                player.setDisplay(null)
                player.release()
            }
        }
    }

    override fun seekTo(msec: Int) {
        synchronized(playerLock) {
            if (released) return
            runCatching { player.seekTo(msec.coerceAtLeast(0)) }
        }
    }

    override fun setVolume(leftVolume: Float, rightVolume: Float) {
        synchronized(playerLock) {
            if (released) return
            runCatching { player.setVolume(leftVolume, rightVolume) }
        }
    }

    override fun setLooping(looping: Boolean) {
        synchronized(playerLock) {
            if (released) return
            runCatching { player.isLooping = looping }
        }
    }

    override fun setPlaybackRate(rate: Float): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) return false
        synchronized(playerLock) {
            if (released) return false
            return try {
                val params = player.playbackParams
                params.speed = rate
                player.playbackParams = params
                true
            } catch (_: Throwable) {
                false
            }
        }
    }

    override fun setVideoScalingMode(mode: Int) {
        synchronized(playerLock) {
            if (released) return
            runCatching { player.setVideoScalingMode(mode) }
        }
    }

    override fun setDisplay(holder: SurfaceHolder?) {
        synchronized(playerLock) {
            if (released) return
            runCatching { player.setDisplay(holder) }
        }
    }

    override val currentPositionMs: Long
        get() = synchronized(playerLock) {
            if (released) 0L else runCatching { player.currentPosition.toLong().coerceAtLeast(0L) }.getOrDefault(0L)
        }

    override val durationMs: Long
        get() = synchronized(playerLock) {
            if (released) 0L else runCatching { player.duration.toLong().coerceAtLeast(0L) }.getOrDefault(0L)
        }

    override val videoWidth: Int
        get() = synchronized(playerLock) {
            if (released) 0 else runCatching { player.videoWidth.coerceAtLeast(0) }.getOrDefault(0)
        }

    override val videoHeight: Int
        get() = synchronized(playerLock) {
            if (released) 0 else runCatching { player.videoHeight.coerceAtLeast(0) }.getOrDefault(0)
        }

    override val isPlaying: Boolean
        get() = synchronized(playerLock) {
            !released && runCatching { player.isPlaying }.getOrDefault(false)
        }

    override fun setOnPreparedListener(listener: ((durationMs: Long, width: Int, height: Int) -> Unit)?) {
        synchronized(playerLock) {
            if (released) return
            runCatching {
                player.setOnPreparedListener(
                    listener?.let { cb ->
                        MediaPlayer.OnPreparedListener { mp ->
                            val (dur, w, h) = synchronized(playerLock) {
                                if (released) return@OnPreparedListener
                                Triple(
                                    runCatching { mp.duration.toLong().coerceAtLeast(0L) }.getOrDefault(0L),
                                    runCatching { mp.videoWidth.coerceAtLeast(0) }.getOrDefault(0),
                                    runCatching { mp.videoHeight.coerceAtLeast(0) }.getOrDefault(0),
                                )
                            }
                            cb(dur, w, h)
                        }
                    },
                )
            }
        }
    }

    override fun setOnCompletionListener(listener: (() -> Unit)?) {
        synchronized(playerLock) {
            if (released) return
            runCatching {
                player.setOnCompletionListener(listener?.let { cb -> MediaPlayer.OnCompletionListener { cb() } })
            }
        }
    }

    override fun setOnBufferingUpdateListener(listener: ((percent: Int) -> Unit)?) {
        synchronized(playerLock) {
            if (released) return
            runCatching {
                player.setOnBufferingUpdateListener(
                    listener?.let { cb -> MediaPlayer.OnBufferingUpdateListener { _, percent -> cb(percent) } },
                )
            }
        }
    }

    override fun setOnSeekCompleteListener(listener: (() -> Unit)?) {
        synchronized(playerLock) {
            if (released) return
            runCatching {
                player.setOnSeekCompleteListener(listener?.let { cb -> MediaPlayer.OnSeekCompleteListener { cb() } })
            }
        }
    }

    override fun setOnVideoSizeChangedListener(listener: ((width: Int, height: Int) -> Unit)?) {
        synchronized(playerLock) {
            if (released) return
            runCatching {
                player.setOnVideoSizeChangedListener(
                    listener?.let { cb ->
                        MediaPlayer.OnVideoSizeChangedListener { _, width, height ->
                            cb(width.coerceAtLeast(0), height.coerceAtLeast(0))
                        }
                    },
                )
            }
        }
    }

    override fun setOnErrorListener(listener: ((what: Int, extra: Int) -> Boolean)?) {
        synchronized(playerLock) {
            if (released) return
            runCatching {
                player.setOnErrorListener(
                    listener?.let { cb -> MediaPlayer.OnErrorListener { _, what, extra -> cb(what, extra) } },
                )
            }
        }
    }

    override fun setOnInfoListener(listener: ((what: Int, extra: Int) -> Boolean)?) {
        synchronized(playerLock) {
            if (released) return
            runCatching {
                player.setOnInfoListener(
                    listener?.let { cb -> MediaPlayer.OnInfoListener { _, what, extra -> cb(what, extra) } },
                )
            }
        }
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
    fun emitPipChanged(surfaceToken: Long, sessionId: Int, active: Boolean, rejected: Boolean, requestGen: Int) {}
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

    override fun emitPipChanged(
        surfaceToken: Long,
        sessionId: Int,
        active: Boolean,
        rejected: Boolean,
        requestGen: Int,
    ) {
        val p = pointers ?: return
        if (surfaceToken == 0L) return
        VideoHostBridge.emitPipChanged(p.fnPtr, p.ctxPtr, surfaceToken, sessionId, active, rejected, requestGen)
    }
}
