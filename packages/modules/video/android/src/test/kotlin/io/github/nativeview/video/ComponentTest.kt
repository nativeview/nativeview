package io.github.nativeview.video

import android.media.MediaPlayer
import android.os.Handler
import android.os.Looper
import android.widget.FrameLayout
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.TestScene
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.hybrid.VideoPlaybackState
import io.github.nativeview.hybrid.VideoPlayerConfig
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode
import io.github.nativeview.video.generated.NvVideoTables.VideoPlayer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.nio.ByteBuffer
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Robolectric verification of [VideoComponent] mounted through [NvSceneRenderer]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ComponentTest {

    private lateinit var root: FrameLayout
    private lateinit var renderer: NvSceneRenderer
    private lateinit var backends: ArrayList<FakeMediaBackend>
    private lateinit var videoHost: AndroidVideoHost
    private lateinit var component: VideoComponent
    private lateinit var frameHost: FrameHost

    private class NoopFrameHost : FrameHost {
        override fun send(writer: FrameHost.EventWriter): Int = 0
        override fun dispatchesSynchronously(): Boolean = false
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = 0
        override fun pressHit(x: Float, y: Float): Long = 0L
        override fun resourceKind(): Key64 = Key64.ZERO
        override fun resource(id: Int): ByteBuffer? = null
    }

    @Before
    fun setUp() {
        val context = RuntimeEnvironment.getApplication()
        root = FrameLayout(context)
        backends = ArrayList()
        videoHost = AndroidVideoHost(
            context = context,
            mediaFactory = { FakeMediaBackend().also { backends.add(it) } },
            eventSink = RecordingEventSink(),
            progressHandler = Handler(Looper.getMainLooper()),
        )
        component = VideoComponent(videoHost)
        renderer = NvSceneRenderer(context, root, 1f)
        renderer.registerComponent(component)
        frameHost = NoopFrameHost()
    }

    private fun frame(
        frameId: Long,
        sessionId: Int,
        fit: Int = VideoResizeMode.CONTAIN,
        controls: Boolean = true,
        posterUri: String = "",
        initialSrc: String = "",
    ): TestScene {
        val s = TestScene(frameId = frameId, epoch = 1).node(2, 1, 0f, 0f, 400f, 400f)
        val t = s.table(VideoPlayer.KEY, VideoPlayer.WORDS)
        s.primary(2, 0)
            .set(t, 2, VideoPlayer.SESSION_ID, sessionId)
            .set(t, 2, VideoPlayer.FIT, fit)
            .set(t, 2, VideoPlayer.CONTROLS, if (controls) 1 else 0)
            .set(t, 2, VideoPlayer.POSTER_URI, posterUri)
            .set(t, 2, VideoPlayer.INITIAL_SRC, initialSrc)
        return s
    }

    private fun apply(s: TestScene): TestScene {
        renderer.apply(s.reader(), frameHost)
        return s
    }

    @Test
    fun mountSyncFitBoundedCoverWithHardwareCropAndRebind() {
        val surfaceToken = (1L) or (1L shl 32)
        val sid1 = videoHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/1.mp4", autoplay = true, allowBackgroundAudio = false, volume = 1.0f),
        )
        val sid2 = videoHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/2.mp4", autoplay = true, allowBackgroundAudio = true, volume = 1.0f),
        )
        backends[0].triggerPrepared(30_000L, 1920, 1080)
        backends[1].triggerPrepared(20_000L, 1080, 1920)

        // Mount node bound to sid1 with CONTAIN and perform initial container layout.
        val f1 = apply(frame(1, sessionId = sid1, fit = VideoResizeMode.CONTAIN, controls = false, posterUri = "https://example.com/p.jpg"))
        val container = renderer.viewOf(f1.id(2)) as VideoPlayerContainerView
        container.layout(0, 0, 400, 400)
        assertEquals(sid1, container.boundSessionId)
        assertEquals(MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT, backends[0].scalingMode)
        assertEquals(400, container.surfaceView.width)
        assertEquals(225, container.surfaceView.height)

        // Sync FIT -> COVER: SurfaceView MUST stay strictly within container bounds (400x400, NOT overflowing)
        // and configure MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT_WITH_CROPPING!
        apply(frame(2, sessionId = sid1, fit = VideoResizeMode.COVER))
        assertSame(container, renderer.viewOf(f1.id(2)))
        assertEquals(MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT_WITH_CROPPING, backends[0].scalingMode)
        assertEquals(400, container.surfaceView.width)
        assertEquals(400, container.surfaceView.height)

        // Padding is honored strictly for COVER too.
        container.setPadding(10, 20, 10, 20)
        container.layout(0, 0, 400, 400)
        assertEquals(10, container.surfaceView.left)
        assertEquals(20, container.surfaceView.top)
        assertEquals(380, container.surfaceView.width)
        assertEquals(360, container.surfaceView.height)

        // Sync FIT -> FILL: switches scaling back to SCALE_TO_FIT within padded bounds.
        apply(frame(3, sessionId = sid1, fit = VideoResizeMode.FILL))
        assertEquals(MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT, backends[0].scalingMode)
        assertEquals(380, container.surfaceView.width)
        assertEquals(360, container.surfaceView.height)

        // Rebind to sid2: sid1 detaches & pauses (allowBackgroundAudio=false) WITHOUT being closed.
        container.setPadding(0, 0, 0, 0)
        apply(frame(4, sessionId = sid2, fit = VideoResizeMode.CONTAIN))
        assertEquals(sid2, container.boundSessionId)
        assertEquals(VideoPlaybackState.Paused, videoHost.playbackState(surfaceToken, sid1).state)
        assertEquals(0, backends[0].releaseCount)
        assertEquals(225, container.surfaceView.width)
        assertEquals(400, container.surfaceView.height)

        // Unmount node: sid2 detaches (stays playing since allowBackgroundAudio=true) and is NOT closed.
        apply(TestScene(frameId = 5, epoch = 1).also { it.removed.add(it.id(2)) })
        assertEquals(0, component.liveViews())
        assertEquals(VideoPlaybackState.Playing, videoHost.playbackState(surfaceToken, sid2).state)
        assertEquals(2, videoHost.sessionCount())
    }

    @Test
    fun backgroundThreadVideoSizeUpdateMarshalsOntoMainLooper() {
        val surfaceToken = 3L or (1L shl 32)
        val sid = videoHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/async.mp4", volume = 1.0f),
        )
        val f1 = apply(frame(1, sessionId = sid, fit = VideoResizeMode.CONTAIN))
        val container = renderer.viewOf(f1.id(2)) as VideoPlayerContainerView
        container.layout(0, 0, 400, 400)

        val latch = CountDownLatch(1)
        Thread {
            backends.single().triggerVideoSizeChanged(1920, 1080)
            latch.countDown()
        }.start()
        latch.await(2, TimeUnit.SECONDS)

        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(1920, container.videoWidth)
        assertEquals(1080, container.videoHeight)
        assertEquals(400, container.surfaceView.width)
        assertEquals(225, container.surfaceView.height)
    }

    @Test
    fun unmanagedBootstrapLifecycleRecoveryAndClosedHostGracefulDegradation() {
        val fBad = apply(frame(1, sessionId = 0, initialSrc = "javascript:alert(1)"))
        val view = renderer.viewOf(fBad.id(2)) as VideoPlayerContainerView
        assertEquals(0, view.boundSessionId)
        assertEquals(0, videoHost.sessionCount())

        apply(frame(2, sessionId = 0, initialSrc = "https://example.com/ssr.mp4"))
        val bootSid = view.boundSessionId
        assertNotEquals(0, bootSid)
        assertEquals(1, videoHost.sessionCount())

        // If the bootstrap session is externally closed, changing initialSrc recreates it cleanly.
        videoHost.closeSession(0L, bootSid)
        assertEquals(0, videoHost.sessionCount())
        apply(frame(3, sessionId = 0, initialSrc = "https://example.com/ssr-recreated.mp4"))
        val recreatedSid = view.boundSessionId
        assertNotEquals(0, recreatedSid)
        assertNotEquals(bootSid, recreatedSid)
        assertEquals(1, videoHost.sessionCount())
        assertEquals("https://example.com/ssr-recreated.mp4", backends.last().lastUri.toString())

        // Hydrating to host-owned session closes the bootstrap session.
        val surfaceToken = 5L or (1L shl 32)
        val hostSid = videoHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/hydrated.mp4", volume = 1.0f),
        )
        apply(frame(4, sessionId = hostSid, initialSrc = "https://example.com/ssr-recreated.mp4"))
        assertEquals(hostSid, view.boundSessionId)
        assertEquals(1, videoHost.sessionCount())

        // Unmounting does not close hostSid; closed host bootstrap degrades gracefully to 0.
        apply(TestScene(frameId = 5, epoch = 1).also { it.removed.add(it.id(2)) })
        assertNotNull(videoHost.playbackState(surfaceToken, hostSid))
        videoHost.close()
        val fClosed = apply(frame(6, sessionId = 0, initialSrc = "https://example.com/after-close.mp4"))
        assertEquals(0, (renderer.viewOf(fClosed.id(2)) as VideoPlayerContainerView).boundSessionId)
    }

    @Test
    fun surfaceHolderCallbackBindsDisplayAndPausesOnDestroyWhenNoBackgroundAudio() {
        val surfaceToken = 9L or (1L shl 32)
        val sid = videoHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/holder.mp4", autoplay = true, allowBackgroundAudio = false, volume = 1.0f),
        )
        backends.single().triggerPrepared(12_000L, 1280, 720)

        val f1 = apply(frame(1, sessionId = sid))
        val container = renderer.viewOf(f1.id(2)) as VideoPlayerContainerView
        val holder = container.surfaceView.holder
        val shadowHolder = shadowOf(container.surfaceView).fakeSurfaceHolder

        for (cb in shadowHolder.callbacks) cb.surfaceCreated(holder)
        assertSame(holder, backends.single().displayHolder)
        assertEquals(VideoPlaybackState.Playing, videoHost.playbackState(surfaceToken, sid).state)

        for (cb in shadowHolder.callbacks) cb.surfaceDestroyed(holder)
        assertNull(backends.single().displayHolder)
        assertEquals(VideoPlaybackState.Paused, videoHost.playbackState(surfaceToken, sid).state)
    }

    @Test
    fun clearReleasesAllViewsAndBootstrapSessions() {
        apply(frame(1, sessionId = 0, initialSrc = "https://example.com/clear.mp4"))
        assertEquals(1, component.liveViews())
        assertEquals(1, videoHost.sessionCount())

        component.clear()
        assertEquals(0, component.liveViews())
        assertEquals(0, videoHost.sessionCount())
        assertEquals(1, backends.single().releaseCount)
    }

    @Test
    fun detachAndCleanupCancelsPendingSizeCallbacksZeroesDimensionsAndAllowsRebind() {
        val surfaceToken = 11L or (1L shl 32)
        val sid1 = videoHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/first.mp4", volume = 1.0f),
        )
        val sid2 = videoHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/second.mp4", volume = 1.0f),
        )
        backends[0].triggerPrepared(15_000L, 1280, 720)
        backends[1].triggerPrepared(25_000L, 640, 480)

        val container = VideoPlayerContainerView(RuntimeEnvironment.getApplication(), videoHost)
        container.layout(0, 0, 400, 400)
        container.bind(sid1)
        assertEquals(1280, container.videoWidth)
        assertEquals(720, container.videoHeight)

        // Post a background-thread video size callback without flushing the main looper yet.
        val latch = CountDownLatch(1)
        Thread {
            backends[0].triggerVideoSizeChanged(1920, 1080)
            latch.countDown()
        }.start()
        latch.await(2, TimeUnit.SECONDS)

        // detachAndCleanup cancels pending mainHandler callbacks, zeroes dimensions, and removes holder callback.
        container.detachAndCleanup()
        assertEquals(0, container.boundSessionId)
        assertEquals(0, container.videoWidth)
        assertEquals(0, container.videoHeight)
        val shadowHolder = shadowOf(container.surfaceView).fakeSurfaceHolder
        assertEquals(0, shadowHolder.callbacks.size)

        // Flushing the main looper must NOT resurrect stale dimensions from the cancelled callback.
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(0, container.videoWidth)
        assertEquals(0, container.videoHeight)

        // Subsequent bind(sid2) re-registers the SurfaceHolder.Callback so surfaceCreated attaches display cleanly.
        container.bind(sid2)
        assertEquals(sid2, container.boundSessionId)
        assertEquals(640, container.videoWidth)
        assertEquals(480, container.videoHeight)
        assertEquals(1, shadowHolder.callbacks.size)

        val holder = container.surfaceView.holder
        for (cb in shadowHolder.callbacks) cb.surfaceCreated(holder)
        assertSame(holder, backends[1].displayHolder)
    }
}
