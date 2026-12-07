package io.github.nativeview.video

import android.media.MediaPlayer
import android.net.Uri
import android.os.Handler
import android.os.Looper
import io.github.nativeview.hybrid.VideoPlaybackState
import io.github.nativeview.hybrid.VideoPlayerConfig
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowMediaPlayer
import org.robolectric.shadows.util.DataSource

/**
 * End-to-end verification of the REAL [AndroidMediaBackend] wrapping `android.media.MediaPlayer`
 * driven by Robolectric's [ShadowMediaPlayer] (no mocks).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class RealBackendTest {

    private fun packSurface(surfaceId: Int, reloadGen: Int = 1): Long =
        (surfaceId.toLong() and 0xFFFF_FFFFL) or ((reloadGen.toLong() and 0xFFFF_FFFFL) shl 32)

    @Test
    fun realMediaPlayerEndToEndLifecycleWithShadowMediaPlayer() {
        val context = RuntimeEnvironment.getApplication()
        val normalizedFileUri = Uri.parse("file:///tmp/demo.mp4")
        val secondUri = Uri.parse("https://example.com/second.mp4")

        val ds1 = DataSource.toDataSource(context, normalizedFileUri)
        val ds2 = DataSource.toDataSource(context, secondUri)
        ShadowMediaPlayer.addMediaInfo(ds1, ShadowMediaPlayer.MediaInfo(/* duration= */ 15_000, /* preparationDelay= */ 0))
        ShadowMediaPlayer.addMediaInfo(ds2, ShadowMediaPlayer.MediaInfo(/* duration= */ 25_000, /* preparationDelay= */ 0))

        val players = ArrayList<MediaPlayer>()
        val sink = RecordingEventSink()
        val host = AndroidVideoHost(
            context = context,
            mediaFactory = {
                val mp = MediaPlayer()
                players.add(mp)
                AndroidMediaBackend(mp)
            },
            eventSink = sink,
            progressHandler = Handler(Looper.getMainLooper()),
        )

        val surface = packSurface(4)
        // Uppercase FILE:// exercises normalizeScheme() against real MediaPlayer + ShadowMediaPlayer.
        val sid = host.createSession(
            surface,
            VideoPlayerConfig(
                sourceUri = "FILE:///tmp/demo.mp4",
                autoplay = false,
                muted = false,
                looping = true,
                volume = 0.8f,
                playbackRate = 1.0f,
            ),
        )
        val mp = players.single()
        val shadowMp = shadowOf(mp)
        assertEquals(normalizedFileUri, shadowMp.sourceUri)

        // Drive Robolectric's async prepare completion.
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(ShadowMediaPlayer.State.PREPARED, shadowMp.state)
        assertEquals(VideoPlaybackState.Ready, host.playbackState(surface, sid).state)
        assertEquals(15_000L, host.playbackState(surface, sid).durationMs)
        assertTrue(sink.events.any { it is RecordedEvent.Ready && it.durationMs == 15_000L })

        // Surface display + scaling mode wiring on real MediaPlayer.
        val holder = StubSurfaceHolder()
        val key = Any()
        assertTrue(host.attachSessionSurface(sid, holder, key, fitMode = VideoResizeMode.COVER))
        host.updateSessionFitMode(sid, VideoResizeMode.CONTAIN)

        // Play, rate change 1.5f -> 1.0f, async seekTo + OnSeekComplete, and pause.
        host.play(surface, sid)
        assertEquals(ShadowMediaPlayer.State.STARTED, shadowMp.state)
        assertEquals(VideoPlaybackState.Playing, host.playbackState(surface, sid).state)
        assertTrue(mp.isPlaying)
        assertFalse("MediaPlayer.isLooping stays false for manual completion loop", mp.isLooping)

        host.setPlaybackRate(surface, sid, 1.5f)
        assertEquals(1.5f, host.playbackState(surface, sid).playbackRate, 1e-6f)
        host.setPlaybackRate(surface, sid, 1.0f)
        assertEquals(1.0f, host.playbackState(surface, sid).playbackRate, 1e-6f)

        shadowMp.seekDelay = 100
        host.seekMs(surface, sid, 4_000L)
        // Before OnSeekComplete, playbackState reports sought target without snapping back.
        assertEquals(4_000L, host.playbackState(surface, sid).positionMs)
        shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(100))
        assertEquals(4_000L, host.playbackState(surface, sid).positionMs)

        host.pause(surface, sid)
        assertEquals(ShadowMediaPlayer.State.PAUSED, shadowMp.state)
        assertEquals(VideoPlaybackState.Paused, host.playbackState(surface, sid).state)
        assertFalse(mp.isPlaying)

        // Looping completion via real OnCompletionListener emits Ended and restarts Playing.
        host.play(surface, sid)
        shadowMp.invokeCompletionListener()
        assertEquals(1, sink.events.filterIsInstance<RecordedEvent.Ended>().size)
        assertEquals(VideoPlaybackState.Playing, host.playbackState(surface, sid).state)
        assertEquals(ShadowMediaPlayer.State.STARTED, shadowMp.state)

        // Non-looping completion transitions to Ended.
        host.setLooping(surface, sid, false)
        shadowMp.invokeCompletionListener()
        assertEquals(VideoPlaybackState.Ended, host.playbackState(surface, sid).state)

        // Real OnErrorListener transitions to Failed and emits Error.
        shadowMp.invokeErrorListener(MediaPlayer.MEDIA_ERROR_IO, -1004)
        assertEquals(VideoPlaybackState.Failed, host.playbackState(surface, sid).state)
        assertTrue(sink.events.any { it is RecordedEvent.Error && it.code == MediaPlayer.MEDIA_ERROR_IO })

        // setSource resets real MediaPlayer and prepares the second source cleanly.
        host.setSource(surface, sid, "https://example.com/second.mp4")
        assertEquals(secondUri, shadowMp.sourceUri)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(ShadowMediaPlayer.State.PREPARED, shadowMp.state)
        assertEquals(VideoPlaybackState.Ready, host.playbackState(surface, sid).state)
        assertEquals(25_000L, host.playbackState(surface, sid).durationMs)

        // Release transitions ShadowMediaPlayer to END cleanly (without calling stop()).
        host.closeSession(surface, sid)
        assertEquals(ShadowMediaPlayer.State.END, shadowMp.state)
        assertEquals(0, host.sessionCount())
        host.close()
    }
}
