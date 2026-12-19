package io.github.nativeview.video

import android.media.MediaPlayer
import android.os.Handler
import android.os.Looper
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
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
        } catch (e: DirectException) {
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
    fun capabilitiesAdvertiseHonestAndroidMediaPlayerSupport() {
        val (host, _, _) = makeHost()
        val caps = host.capabilities(packSurface(1))
        assertTrue(caps.supported)
        assertTrue(caps.supportsHardwareDecode)
        assertFalse(caps.supportsExternalTexture)
        assertTrue(caps.supportsRateControl)
        assertFalse(caps.supportsPip)
        host.close()
    }

    @Test
    fun uriPolicyMatchesRustSingleSourceAllowlistMultibyteAndSurrogates() {
        assertEquals("https://example.com/v.mp4", UriPolicy.validateMediaUri("https://example.com/v.mp4"))
        assertEquals("HTTPS://Example.COM/a.mp4", UriPolicy.validateMediaUri("  HTTPS://Example.COM/a.mp4"))
        assertEquals("http://localhost:8080/a.mp4", UriPolicy.validateMediaUri("http://localhost:8080/a.mp4"))
        assertEquals("file:///tmp/demo.mp4", UriPolicy.validateMediaUri("file:///tmp/demo.mp4"))
        assertEquals("FILE:///tmp/demo.mp4", UriPolicy.validateMediaUri("FILE:///tmp/demo.mp4"))

        // Multibyte UTF-8 overflow: char length <= maxUriBytes, but UTF-8 byte length > maxUriBytes.
        val multiBytePrefix = "https://example.com/"
        val threeByteCharCount = (NvVideoPolicy.VIDEO_MAX_URI_BYTES - multiBytePrefix.length) / 3 + 1
        val oversizedUtf8 = multiBytePrefix + "\u4E2D".repeat(threeByteCharCount)
        assertTrue(oversizedUtf8.length <= NvVideoPolicy.VIDEO_MAX_URI_BYTES)
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG) { UriPolicy.validateMediaUri(oversizedUtf8) }

        val oversizedAscii = "https://example.com/" + "a".repeat(NvVideoPolicy.VIDEO_MAX_URI_BYTES)
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG) { UriPolicy.validateMediaUri(oversizedAscii) }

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
            "https://example.com/\uD800.mp4",
            "https://example.com/\uDC00.mp4",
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
    fun fullStateMachineSeekAfterEndedPauseSnapshotAndFailedNoEscape() {
        val (host, backends, sink) = makeHost()
        val s1 = packSurface(1)

        val sid = host.createSession(
            s1,
            VideoPlayerConfig(sourceUri = "", autoplay = false, volume = 0.8f, playbackRate = 0.0f),
        )
        assertEquals(VideoPlaybackState.Idle, host.playbackState(s1, sid).state)
        assertTrue(sink.events.isEmpty())

        // Uppercase scheme normalizes to lowercase for Android MediaPlayer.
        host.setSource(s1, sid, "  FILE:///tmp/clip.mp4")
        val backend = backends.single()
        assertEquals("file:///tmp/clip.mp4", backend.lastUri.toString())
        assertEquals(VideoPlaybackState.Loading, host.playbackState(s1, sid).state)

        // Pre-prepare seek queued and applied on prepare.
        host.seekMs(s1, sid, 5_000L)
        assertNull(backend.lastSeekMs)
        backend.triggerPrepared(durationMs = 60_000L, width = 1920, height = 1080)
        assertEquals(5_000, backend.lastSeekMs)
        assertEquals(VideoPlaybackState.Ready, host.playbackState(s1, sid).state)
        backend.triggerSeekComplete()

        // Pause snapshots live currentPositionMs even when progressIntervalMs == 0.
        host.play(s1, sid)
        backend.currentPositionMs = 14_250L
        host.pause(s1, sid)
        assertEquals(VideoPlaybackState.Paused, host.playbackState(s1, sid).state)
        assertEquals(14_250L, host.playbackState(s1, sid).positionMs)

        // Async seek snap-back guard: playbackState returns sought target until OnSeekComplete.
        host.play(s1, sid)
        host.seekMs(s1, sid, 22_000L)
        backend.currentPositionMs = 14_250L // simulate stale pre-seek MediaPlayer position
        assertEquals(22_000L, host.playbackState(s1, sid).positionMs)
        backend.currentPositionMs = 22_100L
        backend.triggerSeekComplete()
        assertEquals(22_100L, host.playbackState(s1, sid).positionMs)

        // Ended + seekMs(pos) + play() resumes at pos instead of overwriting with seekTo(0).
        backend.triggerCompletion()
        assertEquals(VideoPlaybackState.Ended, host.playbackState(s1, sid).state)
        host.seekMs(s1, sid, 12_000L)
        backend.triggerSeekComplete()
        host.play(s1, sid)
        assertEquals(12_000, backend.lastSeekMs)
        assertEquals(VideoPlaybackState.Playing, host.playbackState(s1, sid).state)

        // Ended without seek + play() restarts at 0.
        backend.triggerCompletion()
        assertEquals(VideoPlaybackState.Ended, host.playbackState(s1, sid).state)
        host.play(s1, sid)
        assertEquals(0, backend.lastSeekMs)
        assertEquals(VideoPlaybackState.Playing, host.playbackState(s1, sid).state)

        // Failed + pause() stays Failed (no Paused event) + play() throws INVALID_ARG.
        assertTrue(backend.triggerError(MediaPlayer.MEDIA_ERROR_SERVER_DIED, -32))
        assertEquals(VideoPlaybackState.Failed, host.playbackState(s1, sid).state)
        val eventsAfterFail = sink.events.size
        host.pause(s1, sid)
        assertEquals(VideoPlaybackState.Failed, host.playbackState(s1, sid).state)
        assertEquals(eventsAfterFail, sink.events.size)
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG) { host.play(s1, sid) }

        host.close()
        assertEquals(1, backend.releaseCount)
        assertFalse(backend.callLog.contains("stop"))
    }

    @Test
    fun rateRestoreToOneBufferingRateAndManualLooping() {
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
                progressIntervalMs = 200,
            ),
        )
        val backend = backends.single()
        // MediaPlayer.isLooping must always stay false so OnCompletionListener always fires.
        assertTrue(backend.loopingSetValues.all { !it })

        backend.triggerPrepared(20_000L, 1280, 720)
        assertEquals(VideoPlaybackState.Playing, host.playbackState(s1, sid).state)
        // start() must be invoked before setPlaybackRate().
        val startIdx = backend.callLog.indexOf("start")
        val rateIdx = backend.callLog.indexOf("setPlaybackRate:1.5")
        assertTrue(startIdx in 0 until rateIdx)
        assertEquals(listOf(1.5f), backend.rateHistory)

        // Restoring rate to 1.0f MUST invoke setPlaybackRate(1.0f).
        host.setPlaybackRate(s1, sid, 1.0f)
        assertEquals(listOf(1.5f, 1.0f), backend.rateHistory)

        // Rate changed during Buffering is applied on MEDIA_INFO_BUFFERING_END, and timer pauses while Buffering.
        assertTrue(host.hasActiveProgressTimer(sid))
        assertTrue(backend.triggerInfo(MediaPlayer.MEDIA_INFO_BUFFERING_START))
        assertEquals(VideoPlaybackState.Buffering, host.playbackState(s1, sid).state)
        assertFalse(host.hasActiveProgressTimer(sid))
        host.setPlaybackRate(s1, sid, 2.0f)
        assertEquals(listOf(1.5f, 1.0f), backend.rateHistory)
        assertTrue(backend.triggerInfo(MediaPlayer.MEDIA_INFO_BUFFERING_END))
        assertEquals(VideoPlaybackState.Playing, host.playbackState(s1, sid).state)
        assertEquals(listOf(1.5f, 1.0f, 2.0f), backend.rateHistory)
        assertTrue(host.hasActiveProgressTimer(sid))

        // Manual loop in OnCompletionListener emits Ended, seeks to 0, and stays Playing.
        host.setLooping(s1, sid, true)
        assertTrue(backend.loopingSetValues.all { !it })
        backend.triggerCompletion()
        assertEquals(VideoPlaybackState.Playing, host.playbackState(s1, sid).state)
        assertEquals(0, backend.lastSeekMs)
        assertEquals(1, sink.events.filterIsInstance<RecordedEvent.Ended>().size)

        host.close()
    }

    @Test
    fun staleSourceGenerationCallbacksAreIgnored() {
        val (host, backends, sink) = makeHost()
        val s1 = packSurface(1)

        val sid = host.createSession(
            s1,
            VideoPlayerConfig(sourceUri = "https://example.com/v1.mp4", autoplay = false, volume = 1.0f),
        )
        val backend = backends.single()
        val stalePrepared = backend.onPrepared!!
        val staleCompletion = backend.onCompletion!!
        val staleError = backend.onError!!
        val staleBuffering = backend.onBufferingUpdate!!
        val staleInfo = backend.onInfo!!

        // Replace source -> increments sourceGeneration.
        host.setSource(s1, sid, "https://example.com/v2.mp4")
        val eventsAfterSetSource = sink.events.size

        // Fire all stale callbacks from v1: every single one must be ignored.
        stalePrepared(99_000L, 800, 600)
        staleBuffering(80)
        staleInfo(MediaPlayer.MEDIA_INFO_BUFFERING_START, 0)
        staleCompletion()
        staleError(MediaPlayer.MEDIA_ERROR_IO, -1)

        assertEquals(VideoPlaybackState.Loading, host.playbackState(s1, sid).state)
        assertEquals(0L, host.playbackState(s1, sid).durationMs)
        assertEquals(0L, host.playbackState(s1, sid).bufferedMs)
        assertEquals(eventsAfterSetSource, sink.events.size)

        // Live v2 prepare succeeds normally.
        backend.triggerPrepared(15_000L, 1280, 720)
        assertEquals(VideoPlaybackState.Ready, host.playbackState(s1, sid).state)
        assertEquals(15_000L, host.playbackState(s1, sid).durationMs)
        host.close()
    }

    @Test
    fun surfaceDetachAutoPausesDuringBufferingLoadingPendingPlayAndNullHolderSibling() {
        val (host, backends, _) = makeHost()
        val s1 = packSurface(1)

        // Case 1: Detach during Buffering pauses.
        val sidBuf = host.createSession(
            s1,
            VideoPlayerConfig(sourceUri = "https://example.com/buf.mp4", autoplay = true, allowBackgroundAudio = false, volume = 1.0f),
        )
        backends[0].triggerPrepared(20_000L, 640, 360)
        val h1 = StubSurfaceHolder()
        val k1 = Any()
        host.attachSessionSurface(sidBuf, h1, k1)
        backends[0].triggerInfo(MediaPlayer.MEDIA_INFO_BUFFERING_START)
        assertEquals(VideoPlaybackState.Buffering, host.playbackState(s1, sidBuf).state)
        host.detachSessionSurface(sidBuf, k1)
        assertEquals(VideoPlaybackState.Paused, host.playbackState(s1, sidBuf).state)

        // Case 2: Detach during Loading(pendingPlay=true) cancels pendingPlay so prepare stays Ready.
        val sidLoad = host.createSession(
            s1,
            VideoPlayerConfig(sourceUri = "https://example.com/load.mp4", autoplay = true, allowBackgroundAudio = false, volume = 1.0f),
        )
        val h2 = StubSurfaceHolder()
        val k2 = Any()
        host.attachSessionSurface(sidLoad, h2, k2)
        host.detachSessionSurface(sidLoad, k2)
        backends[1].triggerPrepared(20_000L, 640, 360)
        assertEquals(VideoPlaybackState.Ready, host.playbackState(s1, sidLoad).state)
        assertEquals(0, backends[1].startCount)

        // Case 3: Detaching the only non-null holder while a null-holder sibling remains STILL pauses.
        val sidSib = host.createSession(
            s1,
            VideoPlayerConfig(sourceUri = "https://example.com/sib.mp4", autoplay = true, allowBackgroundAudio = false, volume = 1.0f),
        )
        backends[2].triggerPrepared(20_000L, 640, 360)
        val kReal = Any()
        val kNull = Any()
        host.attachSessionSurface(sidSib, StubSurfaceHolder(), kReal)
        host.attachSessionSurface(sidSib, null, kNull)
        host.detachSessionSurface(sidSib, kReal)
        assertNull(backends[2].displayHolder)
        assertEquals(VideoPlaybackState.Paused, host.playbackState(s1, sidSib).state)

        host.close()
    }

    @Test
    fun unsignedSaturation24BitSurfaceCanonicalizationAndZeroSurfaceEventSuppression() {
        val (host, backends, sink) = makeHost()
        val s1 = packSurface(1)

        // 24-bit SurfaceId canonicalization: slot index == 0 with non-zero upper gen bits -> 0L.
        assertEquals(0L, canonicalizeSurfaceToken(0x0100_0000L))
        assertEquals(0L, canonicalizeSurfaceToken(0x0100_0000L or (5L shl 32)))
        assertEquals(s1, canonicalizeSurfaceToken(s1))

        // Wildcard 0L session suppresses all eventSink emissions in Host.kt.
        val sidWild = host.createSession(
            0L,
            VideoPlayerConfig(sourceUri = "https://example.com/wild.mp4", autoplay = true, volume = 1.0f, progressIntervalMs = -1),
        )
        // Negative signed progressIntervalMs saturates to Int.MAX_VALUE (does NOT disable timer).
        backends[0].triggerPrepared(30_000L, 640, 360)
        assertTrue(host.hasActiveProgressTimer(sidWild))
        // Negative signed seekMs saturates as unsigned u64 to durationMs.
        host.seekMs(0L, sidWild, -1L)
        assertEquals(30_000, backends[0].lastSeekMs)
        assertEquals(30_000L, host.playbackState(0L, sidWild).positionMs)
        backends[0].triggerCompletion()
        assertTrue("wildcard 0L surface must suppress events", sink.events.isEmpty())

        // BridgeVideoEventSink suppresses when fnPtr == 0L or surfaceToken == 0L without touching JNI.
        val bridge = BridgeVideoEventSink(fnPtr = 0L, ctxPtr = 0L)
        bridge.emitReady(s1, sidWild, 1000L, 100, 100)
        bridge.emitStateChanged(s1, sidWild, VideoPlaybackState.Playing)
        bridge.emitProgress(s1, sidWild, 100L, 1000L, 500L)
        bridge.emitEnded(s1, sidWild)
        bridge.emitError(s1, sidWild, -1, "err")
        bridge.attach(fnPtr = 1234L, ctxPtr = 5678L)
        bridge.emitReady(0L, sidWild, 1000L, 100, 100)
        bridge.emitStateChanged(0L, sidWild, VideoPlaybackState.Playing)
        bridge.emitProgress(0L, sidWild, 100L, 1000L, 500L)
        bridge.emitEnded(0L, sidWild)
        bridge.emitError(0L, sidWild, -1, "err")

        host.close()
    }

    @Test
    fun progressTimerRunsOnlyWhilePlayingAndNeverLeaks() {
        val (host, backends, sink) = makeHost()
        val s1 = packSurface(1)
        val looper = shadowOf(Looper.getMainLooper())

        val sidTimed = host.createSession(
            s1,
            VideoPlayerConfig(sourceUri = "https://example.com/b.mp4", autoplay = false, volume = 1.0f, progressIntervalMs = 200),
        )
        assertFalse(host.hasActiveProgressTimer(sidTimed))
        backends[0].triggerPrepared(30_000L, 640, 480)
        assertFalse(host.hasActiveProgressTimer(sidTimed))

        host.play(s1, sidTimed)
        assertTrue(host.hasActiveProgressTimer(sidTimed))
        backends[0].currentPositionMs = 400L
        looper.idleFor(Duration.ofMillis(200))
        val firstTick = sink.events.filterIsInstance<RecordedEvent.Progress>().last()
        assertEquals(sidTimed, firstTick.sessionId)
        assertEquals(400L, firstTick.positionMs)

        val ticksBeforePause = sink.events.filterIsInstance<RecordedEvent.Progress>().size
        host.pause(s1, sidTimed)
        assertFalse(host.hasActiveProgressTimer(sidTimed))
        looper.idleFor(Duration.ofMillis(1_000))
        assertEquals(ticksBeforePause, sink.events.filterIsInstance<RecordedEvent.Progress>().size)

        host.play(s1, sidTimed)
        host.setProgressIntervalMs(s1, sidTimed, 0)
        assertFalse(host.hasActiveProgressTimer(sidTimed))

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
            VideoPlayerConfig(sourceUri = "https://example.com/s1.mp4", autoplay = true, volume = 1.0f),
        )
        val sid2 = host.createSession(
            s2,
            VideoPlayerConfig(sourceUri = "https://example.com/s2.mp4", autoplay = true, volume = 1.0f),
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

        host.onSurfaceTeardown(0L)
        assertEquals(2, host.sessionCount())
        host.onSurfaceTeardown(s1)
        assertEquals(1, host.sessionCount())
        assertEquals(1, backends[0].releaseCount)
        assertEquals(0, backends[1].releaseCount)
        assertDirectStatus(WireCodec.ModStatus.NOT_FOUND) { host.playbackState(s1, sid1) }
        assertEquals(VideoPlaybackState.Playing, host.playbackState(s2, sid2).state)
        host.close()
        assertEquals(1, backends[1].releaseCount)
    }
}
