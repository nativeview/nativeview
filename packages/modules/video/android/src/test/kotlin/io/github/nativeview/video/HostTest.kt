package io.github.nativeview.video

import android.media.MediaPlayer
import android.os.Handler
import android.os.Looper
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NvVideoPolicy
import io.github.nativeview.hybrid.VideoPlaybackState
import io.github.nativeview.hybrid.VideoPlayerConfig
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class HostTest {

    private fun packSurface(surfaceId: Int, reloadGen: Int = 1): Long =
        (surfaceId.toLong() and 0xFFFF_FFFFL) or ((reloadGen.toLong() and 0xFFFF_FFFFL) shl 32)

    private fun assertDirectStatus(expected: WireCodec.ModStatus, block: () -> Unit) {
        try {
            block()
            fail("Expected DirectException(${expected.code})")
        } catch (e: WireCodec.DirectException) {
            assertEquals("Expected status ${expected.name}", expected.code, e.statusCode())
        }
    }

    private fun makeHost(): Triple<AndroidVideoHost, MutableList<FakeMediaBackend>, RecordingEventSink> {
        val backends = ArrayList<FakeMediaBackend>()
        val sink = RecordingEventSink()
        val host = AndroidVideoHost(
            context = RuntimeEnvironment.getApplication(),
            mediaFactory = { FakeMediaBackend().also { backends.add(it) } },
            eventSink = sink,
            progressHandler = Handler(Looper.getMainLooper()),
        )
        return Triple(host, backends, sink)
    }

    @Test
    fun capabilitiesAdvertiseRealAndroidSupport() {
        val (host, _, _) = makeHost()
        val caps = host.capabilities(packSurface(1))
        assertTrue(caps.supported)
        assertTrue(caps.supportsHardwareDecode)
        assertTrue(caps.supportsExternalTexture)
        assertTrue(caps.supportsRateControl)
        assertTrue(caps.supportsPip)
        host.close()
    }

    @Test
    fun uriPolicyMatchesRustSingleSourceAllowlistAndDenylist() {
        assertEquals("https://example.com/v.mp4", UriPolicy.validateMediaUri("https://example.com/v.mp4"))
        assertEquals("HTTPS://Example.COM/a.mp4", UriPolicy.validateMediaUri("  HTTPS://Example.COM/a.mp4"))
        assertEquals("http://localhost:8080/a.mp4", UriPolicy.validateMediaUri("http://localhost:8080/a.mp4"))
        assertEquals("file:///tmp/demo.mp4", UriPolicy.validateMediaUri("file:///tmp/demo.mp4"))
        assertEquals("FILE:///tmp/demo.mp4", UriPolicy.validateMediaUri("FILE:///tmp/demo.mp4"))

        val oversizedAscii = "https://example.com/" + "a".repeat(NvVideoPolicy.VIDEO_MAX_URI_BYTES)
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG) { UriPolicy.validateMediaUri(oversizedAscii) }

        val oversizedWithLeadingSpaces = " ".repeat(10) + "https://example.com/" + "a".repeat(NvVideoPolicy.VIDEO_MAX_URI_BYTES - 25)
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG) { UriPolicy.validateMediaUri(oversizedWithLeadingSpaces) }

        val rejected = listOf(
            "",
            "   ",
            "blob:https://example.com/123",
            "blob:",
            "https://",
            "https:///path-no-host.mp4",
            "https://?query-no-host",
            "https://#frag-no-host",
            "https://   ",
            "http://",
            "http:///no-host",
            "file://",
            "file:///tmp/my video.mp4",
            "https://example.com/v.mp4 ",
            "javascript:alert(1)",
            "JAVASCRIPT:alert(1)",
            "data:video/mp4;base64,AAAA",
            "about:blank",
            "//evil.example/v.mp4",
            "ht tps://example.com/v.mp4",
            "\thttps://example.com/v.mp4",
            "\nhttps://example.com/v.mp4",
            "https://example.com/v.mp4\r\n",
            "https://example.com/v.mp4\u0001",
            "https://example.com/v.mp4\u007F",
            "https://a\u0000b.mp4",
        )
        for (bad in rejected) {
            assertFalse("should reject $bad", UriPolicy.isSafeMediaUri(bad))
            assertDirectStatus(WireCodec.ModStatus.INVALID_ARG) { UriPolicy.validateMediaUri(bad) }
        }
    }

    @Test
    fun volumeAndPlaybackRateValidationAndClamping() {
        assertEquals(0.5f, UriPolicy.validateVolume(0.5f), 1e-6f)
        assertEquals(0.0f, UriPolicy.validateVolume(-1.0f), 1e-6f)
        assertEquals(1.0f, UriPolicy.validateVolume(2.5f), 1e-6f)
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG) { UriPolicy.validateVolume(Float.NaN) }
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG) { UriPolicy.validateVolume(Float.POSITIVE_INFINITY) }
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG) { UriPolicy.validateVolume(Float.NEGATIVE_INFINITY) }

        assertEquals(1.0f, UriPolicy.validatePlaybackRate(1.0f), 1e-6f)
        assertEquals(UriPolicy.minPlaybackRate, UriPolicy.validatePlaybackRate(0.01f), 1e-6f)
        assertEquals(UriPolicy.maxPlaybackRate, UriPolicy.validatePlaybackRate(32.0f), 1e-6f)
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG) { UriPolicy.validatePlaybackRate(0.0f) }
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG) { UriPolicy.validatePlaybackRate(-1.0f) }
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG) { UriPolicy.validatePlaybackRate(Float.NaN) }
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG) { UriPolicy.validatePlaybackRate(Float.POSITIVE_INFINITY) }
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG) { UriPolicy.validatePlaybackRate(Float.NEGATIVE_INFINITY) }
    }

    @Test
    fun fullPlaybackStateMachineAndErrorRecovery() {
        val (host, backends, sink) = makeHost()
        val s1 = packSurface(1)

        // Empty source starts in IDLE with no events.
        val sid = host.createSession(
            s1,
            VideoPlayerConfig(sourceUri = "", autoplay = false, volume = 0.8f, playbackRate = 0.0f),
        )
        assertEquals(VideoPlaybackState.Idle, host.playbackState(s1, sid).state)
        assertEquals(1.0f, host.playbackState(s1, sid).playbackRate, 1e-6f)
        assertTrue(sink.events.isEmpty())

        // setSource -> LOADING.
        host.setSource(s1, sid, "  https://example.com/clip.mp4")
        val backend = backends.single()
        assertEquals("https://example.com/clip.mp4", backend.lastUri.toString())
        assertEquals(1, backend.prepareCount)
        assertEquals(VideoPlaybackState.Loading, host.playbackState(s1, sid).state)

        // Pre-prepare seek is queued and applied on prepare.
        host.seekMs(s1, sid, 5_000L)
        assertNull(backend.lastSeekMs)

        // Prepared -> emits ready + READY state and applies pending seek.
        backend.triggerPrepared(durationMs = 60_000L, width = 1920, height = 1080)
        assertEquals(5_000, backend.lastSeekMs)
        val readySnap = host.playbackState(s1, sid)
        assertEquals(VideoPlaybackState.Ready, readySnap.state)
        assertEquals(60_000L, readySnap.durationMs)
        assertEquals(1920, readySnap.videoWidth)
        assertEquals(1080, readySnap.videoHeight)
        assertEquals(5_000L, readySnap.positionMs)

        // Buffering update computes bufferedMs.
        backend.triggerBufferingUpdate(50)
        assertEquals(30_000L, host.playbackState(s1, sid).bufferedMs)

        // play -> PLAYING -> BUFFERING -> PLAYING -> PAUSED -> ENDED.
        host.play(s1, sid)
        assertEquals(VideoPlaybackState.Playing, host.playbackState(s1, sid).state)
        assertEquals(1, backend.startCount)

        assertTrue(backend.triggerInfo(MediaPlayer.MEDIA_INFO_BUFFERING_START))
        assertEquals(VideoPlaybackState.Buffering, host.playbackState(s1, sid).state)
        assertTrue(backend.triggerInfo(MediaPlayer.MEDIA_INFO_BUFFERING_END))
        assertEquals(VideoPlaybackState.Playing, host.playbackState(s1, sid).state)

        host.pause(s1, sid)
        assertEquals(VideoPlaybackState.Paused, host.playbackState(s1, sid).state)
        assertEquals(1, backend.pauseCount)

        host.play(s1, sid)
        backend.triggerCompletion()
        assertEquals(VideoPlaybackState.Ended, host.playbackState(s1, sid).state)
        assertTrue(sink.events.any { it is RecordedEvent.Ended && it.sessionId == sid })

        // Playing again after Ended seeks to 0 and restarts.
        host.play(s1, sid)
        assertEquals(0, backend.lastSeekMs)
        assertEquals(VideoPlaybackState.Playing, host.playbackState(s1, sid).state)

        // Error transitions to FAILED and blocks play until setSource resets it.
        assertTrue(backend.triggerError(MediaPlayer.MEDIA_ERROR_SERVER_DIED, -32))
        assertEquals(VideoPlaybackState.Failed, host.playbackState(s1, sid).state)
        val err = sink.events.filterIsInstance<RecordedEvent.Error>().single()
        assertEquals(MediaPlayer.MEDIA_ERROR_SERVER_DIED, err.code)
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG) { host.play(s1, sid) }

        // Recovery via setSource.
        host.setSource(s1, sid, "https://example.com/recovered.mp4")
        assertEquals(VideoPlaybackState.Loading, host.playbackState(s1, sid).state)
        backend.triggerPrepared(10_000L, 640, 360)
        assertEquals(VideoPlaybackState.Ready, host.playbackState(s1, sid).state)

        host.close()
        assertEquals(1, backend.releaseCount)
    }

    @Test
    fun autoplayDeferredPlayLoopingMutedVolumeAndPlaybackRate() {
        val (host, backends, sink) = makeHost()
        val s1 = packSurface(1)

        val sid = host.createSession(
            s1,
            VideoPlayerConfig(
                sourceUri = "https://example.com/auto.mp4",
                autoplay = true,
                muted = true,
                looping = true,
                volume = 0.7f,
                playbackRate = 1.5f,
            ),
        )
        val backend = backends.single()
        assertEquals(VideoPlaybackState.Loading, host.playbackState(s1, sid).state)
        assertEquals(0.0f, backend.leftVolume, 1e-6f)
        assertTrue(backend.loopingEnabled)

        // Rate is not applied to MediaPlayer before prepared/playing (prevents auto-start gotcha).
        assertNull(backend.appliedPlaybackRate)
        backend.triggerPrepared(20_000L, 1280, 720)
        assertEquals(VideoPlaybackState.Playing, host.playbackState(s1, sid).state)
        assertEquals(1, backend.startCount)
        assertEquals(1.5f, backend.appliedPlaybackRate!!, 1e-6f)

        // Unmuting restores logical volume; changing volume while muted keeps 0 output.
        host.setMuted(s1, sid, false)
        assertEquals(0.7f, backend.leftVolume, 1e-6f)
        host.setMuted(s1, sid, true)
        assertEquals(0.0f, backend.leftVolume, 1e-6f)
        host.setVolume(s1, sid, 0.4f)
        assertEquals(0.4f, host.playbackState(s1, sid).volume, 1e-6f)
        assertEquals(0.0f, backend.leftVolume, 1e-6f)
        host.setMuted(s1, sid, false)
        assertEquals(0.4f, backend.leftVolume, 1e-6f)

        // Looping completion emits Ended, seeks to 0, and remains Playing.
        backend.currentPositionMs = 19_500L
        backend.triggerCompletion()
        assertEquals(VideoPlaybackState.Playing, host.playbackState(s1, sid).state)
        assertEquals(0, backend.lastSeekMs)
        assertEquals(2, backend.startCount)
        assertEquals(1, sink.events.filterIsInstance<RecordedEvent.Ended>().size)

        // Clamped seek while playing.
        host.seekMs(s1, sid, 999_999L)
        assertEquals(20_000, backend.lastSeekMs)
        assertEquals(20_000L, host.playbackState(s1, sid).positionMs)
        host.seekMs(s1, sid, 0L)
        assertEquals(0, backend.lastSeekMs)
        assertEquals(0L, host.playbackState(s1, sid).positionMs)

        host.close()
    }

    @Test
    fun progressTimerRunsOnlyWhilePlayingAndNeverLeaks() {
        val (host, backends, sink) = makeHost()
        val s1 = packSurface(1)
        val looper = shadowOf(Looper.getMainLooper())

        val sidZero = host.createSession(
            s1,
            VideoPlayerConfig(sourceUri = "https://example.com/a.mp4", autoplay = true, volume = 1.0f, progressIntervalMs = 0),
        )
        backends[0].triggerPrepared(30_000L, 640, 480)
        assertFalse(host.hasActiveProgressTimer(sidZero))

        val sidTimed = host.createSession(
            s1,
            VideoPlayerConfig(sourceUri = "https://example.com/b.mp4", autoplay = false, volume = 1.0f, progressIntervalMs = 200),
        )
        assertFalse(host.hasActiveProgressTimer(sidTimed))
        backends[1].triggerPrepared(30_000L, 640, 480)
        assertFalse(host.hasActiveProgressTimer(sidTimed))

        host.play(s1, sidTimed)
        assertTrue(host.hasActiveProgressTimer(sidTimed))
        backends[1].currentPositionMs = 400L
        looper.idleFor(Duration.ofMillis(200))
        val firstTick = sink.events.filterIsInstance<RecordedEvent.Progress>().last()
        assertEquals(sidTimed, firstTick.sessionId)
        assertEquals(400L, firstTick.positionMs)
        assertEquals(30_000L, firstTick.durationMs)

        val ticksBeforePause = sink.events.filterIsInstance<RecordedEvent.Progress>().size
        host.pause(s1, sidTimed)
        assertFalse(host.hasActiveProgressTimer(sidTimed))
        looper.idleFor(Duration.ofMillis(1_000))
        assertEquals(ticksBeforePause, sink.events.filterIsInstance<RecordedEvent.Progress>().size)

        host.play(s1, sidTimed)
        assertTrue(host.hasActiveProgressTimer(sidTimed))
        host.setProgressIntervalMs(s1, sidTimed, 0)
        assertFalse(host.hasActiveProgressTimer(sidTimed))

        host.setProgressIntervalMs(s1, sidTimed, 150)
        assertTrue(host.hasActiveProgressTimer(sidTimed))
        backends[1].triggerCompletion()
        assertFalse(host.hasActiveProgressTimer(sidTimed))

        host.close()
    }

    @Test
    fun surfaceAttachDetachRespectsAllowBackgroundAudioAndMultiView() {
        val (host, backends, _) = makeHost()
        val s1 = packSurface(1)

        val sidNoBg = host.createSession(
            s1,
            VideoPlayerConfig(sourceUri = "https://example.com/no-bg.mp4", autoplay = true, allowBackgroundAudio = false, volume = 1.0f),
        )
        val sidBg = host.createSession(
            s1,
            VideoPlayerConfig(sourceUri = "https://example.com/bg.mp4", autoplay = true, allowBackgroundAudio = true, volume = 1.0f),
        )
        backends[0].triggerPrepared(10_000L, 640, 360)
        backends[1].triggerPrepared(10_000L, 640, 360)

        val h1 = StubSurfaceHolder()
        val h2 = StubSurfaceHolder()
        val k1 = Any()
        val k2 = Any()

        assertTrue(host.attachSessionSurface(sidNoBg, h1, k1))
        assertSame(h1, backends[0].displayHolder)
        assertTrue(host.attachSessionSurface(sidNoBg, h2, k2))
        assertSame(h2, backends[0].displayHolder)

        host.detachSessionSurface(sidNoBg, k1)
        assertEquals(VideoPlaybackState.Playing, host.playbackState(s1, sidNoBg).state)
        assertSame(h2, backends[0].displayHolder)

        host.detachSessionSurface(sidNoBg, k2)
        assertNull(backends[0].displayHolder)
        assertEquals(VideoPlaybackState.Paused, host.playbackState(s1, sidNoBg).state)

        val h3 = StubSurfaceHolder()
        val k3 = Any()
        assertTrue(host.attachSessionSurface(sidBg, h3, k3))
        assertSame(h3, backends[1].displayHolder)
        host.detachSessionSurface(sidBg, k3)
        assertNull(backends[1].displayHolder)
        assertEquals(VideoPlaybackState.Playing, host.playbackState(s1, sidBg).state)

        host.close()
    }

    @Test
    fun crossSurfaceIsolationAuthorizationOracleAndTeardown() {
        val (host, backends, _) = makeHost()
        val s1 = packSurface(1, 1)
        val s1Reloaded = packSurface(1, 2)
        val s2 = packSurface(2, 1)

        val sid1 = host.createSession(
            s1,
            VideoPlayerConfig(sourceUri = "https://example.com/s1.mp4", autoplay = true, volume = 1.0f, progressIntervalMs = 250),
        )
        val sid2 = host.createSession(
            s2,
            VideoPlayerConfig(sourceUri = "https://example.com/s2.mp4", autoplay = true, volume = 1.0f, progressIntervalMs = 250),
        )
        backends[0].triggerPrepared(15_000L, 640, 360)
        backends[1].triggerPrepared(15_000L, 640, 360)

        for (foreign in listOf(s2, s1Reloaded)) {
            assertDirectStatus(WireCodec.ModStatus.NOT_FOUND) { host.setSource(foreign, sid1, "javascript:alert(1)") }
            assertDirectStatus(WireCodec.ModStatus.NOT_FOUND) { host.setVolume(foreign, sid1, Float.NaN) }
            assertDirectStatus(WireCodec.ModStatus.NOT_FOUND) { host.setPlaybackRate(foreign, sid1, 0.0f) }
            assertDirectStatus(WireCodec.ModStatus.NOT_FOUND) { host.play(foreign, sid1) }
            assertDirectStatus(WireCodec.ModStatus.NOT_FOUND) { host.pause(foreign, sid1) }
            assertDirectStatus(WireCodec.ModStatus.NOT_FOUND) { host.seekMs(foreign, sid1, 100L) }
            assertDirectStatus(WireCodec.ModStatus.NOT_FOUND) { host.playbackState(foreign, sid1) }
            assertDirectStatus(WireCodec.ModStatus.NOT_FOUND) { host.closeSession(foreign, sid1) }
        }

        assertEquals(VideoPlaybackState.Playing, host.playbackState(0L, sid1).state)
        host.onSurfaceTeardown(0L)
        assertEquals(2, host.sessionCount())

        host.onSurfaceTeardown(s1)
        assertEquals(1, host.sessionCount())
        assertEquals(1, backends[0].stopCount)
        assertEquals(1, backends[0].releaseCount)
        assertEquals(0, backends[1].releaseCount)
        assertDirectStatus(WireCodec.ModStatus.NOT_FOUND) { host.playbackState(s1, sid1) }
        assertEquals(VideoPlaybackState.Playing, host.playbackState(s2, sid2).state)

        host.close()
        assertEquals(1, backends[1].releaseCount)
    }

    @Test
    fun realAndroidMediaPlayerBackendSmokeLifecycle() {
        val host = AndroidVideoHost(context = RuntimeEnvironment.getApplication())
        val s1 = packSurface(7)
        val sid = host.createSession(
            s1,
            VideoPlayerConfig(sourceUri = "", autoplay = false, muted = false, looping = true, volume = 0.5f, playbackRate = 1.0f),
        )
        assertEquals(VideoPlaybackState.Idle, host.playbackState(s1, sid).state)
        host.setVolume(s1, sid, 0.25f)
        host.setMuted(s1, sid, true)
        host.setLooping(s1, sid, false)
        host.pause(s1, sid)
        val snap = host.playbackState(s1, sid)
        assertEquals(0.25f, snap.volume, 1e-6f)
        assertTrue(snap.muted)
        assertFalse(snap.looping)
        assertEquals(VideoPlaybackState.Paused, snap.state)
        host.closeSession(s1, sid)
        assertEquals(0, host.sessionCount())
        host.close()
    }
}
