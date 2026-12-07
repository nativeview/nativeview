package io.github.nativeview.video

import android.os.Handler
import android.os.Looper
import android.view.View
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
import org.robolectric.annotation.Config
import java.nio.ByteBuffer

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
    fun mountSyncFitLayoutAndRebindWithoutClosingHostOwnedSessions() {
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

        // Mount node bound to sid1 with CONTAIN.
        val f1 = apply(frame(1, sessionId = sid1, fit = VideoResizeMode.CONTAIN, controls = false, posterUri = "https://example.com/p.jpg"))
        val container = renderer.viewOf(f1.id(2)) as VideoPlayerContainerView
        assertEquals(sid1, container.boundSessionId)
        assertEquals(VideoResizeMode.CONTAIN, container.fitMode)
        assertEquals(false, container.controlsEnabled)
        assertEquals("https://example.com/p.jpg", container.posterUri)
        assertEquals(1920, container.videoWidth)
        assertEquals(1080, container.videoHeight)

        // Layout check for CONTAIN: 16:9 inside 400x400 -> 400x225 centered vertically.
        container.layout(0, 0, 400, 400)
        assertEquals(400, container.surfaceView.width)
        assertEquals(225, container.surfaceView.height)

        // Sync FIT -> COVER: 16:9 inside 400x400 -> 711x400.
        apply(frame(2, sessionId = sid1, fit = VideoResizeMode.COVER))
        assertSame(container, renderer.viewOf(f1.id(2)))
        assertEquals(VideoResizeMode.COVER, container.fitMode)
        container.layout(0, 0, 400, 400)
        assertEquals(711, container.surfaceView.width)
        assertEquals(400, container.surfaceView.height)

        // Sync FIT -> FILL: fills 400x400 exactly.
        apply(frame(3, sessionId = sid1, fit = VideoResizeMode.FILL))
        container.layout(0, 0, 400, 400)
        assertEquals(400, container.surfaceView.width)
        assertEquals(400, container.surfaceView.height)

        // Rebind to sid2: sid1 detaches & pauses (allowBackgroundAudio=false) WITHOUT being closed.
        apply(frame(4, sessionId = sid2, fit = VideoResizeMode.CONTAIN))
        assertEquals(sid2, container.boundSessionId)
        assertEquals(VideoPlaybackState.Paused, videoHost.playbackState(surfaceToken, sid1).state)
        assertEquals(0, backends[0].releaseCount)
        assertEquals(1080, container.videoWidth)
        assertEquals(1920, container.videoHeight)
        container.layout(0, 0, 400, 400)
        assertEquals(225, container.surfaceView.width)
        assertEquals(400, container.surfaceView.height)

        // Unmount node: sid2 detaches (stays playing since allowBackgroundAudio=true) and is NOT closed.
        apply(TestScene(frameId = 5, epoch = 1).also { it.removed.add(it.id(2)) })
        assertEquals(0, component.liveViews())
        assertEquals(VideoPlaybackState.Playing, videoHost.playbackState(surfaceToken, sid2).state)
        assertEquals(2, videoHost.sessionCount())
        assertEquals(0, backends[1].releaseCount)
    }

    @Test
    fun unmanagedBootstrapSessionLifecycleAndUnsafeInitialSrcRejection() {
        // Unsafe initial_src must NOT create a bootstrap session.
        val fBad = apply(frame(1, sessionId = 0, initialSrc = "javascript:alert(1)"))
        val view = renderer.viewOf(fBad.id(2)) as VideoPlayerContainerView
        assertEquals(0, view.boundSessionId)
        assertEquals(0, videoHost.sessionCount())

        // Valid initial_src with session_id == 0 creates an unmanaged bootstrap session.
        apply(frame(2, sessionId = 0, initialSrc = "https://example.com/ssr.mp4"))
        val bootSid = view.boundSessionId
        assertNotEquals(0, bootSid)
        assertEquals(1, videoHost.sessionCount())
        assertEquals("https://example.com/ssr.mp4", backends.single().lastUri.toString())

        // Changing initial_src updates the same bootstrap session source in place.
        apply(frame(3, sessionId = 0, initialSrc = "https://example.com/ssr-v2.mp4"))
        assertEquals(bootSid, view.boundSessionId)
        assertEquals(1, videoHost.sessionCount())
        assertEquals("https://example.com/ssr-v2.mp4", backends.single().lastUri.toString())

        // Hydrating to a host-owned sessionId closes the unmanaged bootstrap session and binds the host session.
        val surfaceToken = 5L or (1L shl 32)
        val hostSid = videoHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/hydrated.mp4", volume = 1.0f),
        )
        apply(frame(4, sessionId = hostSid, initialSrc = "https://example.com/ssr-v2.mp4"))
        assertEquals(hostSid, view.boundSessionId)
        assertEquals(1, videoHost.sessionCount())
        assertEquals(1, backends[0].releaseCount)

        // Switching back to session_id == 0 + initial_src creates a new bootstrap session, closed on unmount.
        apply(frame(5, sessionId = 0, initialSrc = "https://example.com/fallback.mp4"))
        val bootSid2 = view.boundSessionId
        assertNotEquals(0, bootSid2)
        assertNotEquals(hostSid, bootSid2)
        assertEquals(2, videoHost.sessionCount())

        apply(TestScene(frameId = 6, epoch = 1).also { it.removed.add(it.id(2)) })
        assertEquals(0, component.liveViews())
        // Host-owned session remains open; bootstrap session is closed and released.
        assertEquals(1, videoHost.sessionCount())
        assertNotNull(videoHost.playbackState(surfaceToken, hostSid))
        assertEquals(1, backends.last().releaseCount)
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

        // Drive SurfaceHolder.Callback registered by VideoPlayerContainerView directly via Robolectric's FakeSurfaceHolder.
        val shadowHolder = org.robolectric.Shadows.shadowOf(container.surfaceView).fakeSurfaceHolder
        for (cb in shadowHolder.callbacks) {
            cb.surfaceCreated(holder)
        }
        assertSame(holder, backends.single().displayHolder)
        assertEquals(VideoPlaybackState.Playing, videoHost.playbackState(surfaceToken, sid).state)

        for (cb in shadowHolder.callbacks) {
            cb.surfaceDestroyed(holder)
        }
        assertNull(backends.single().displayHolder)
        assertEquals(VideoPlaybackState.Paused, videoHost.playbackState(surfaceToken, sid).state)
    }

    @Test
    fun surfaceSizeGeometryEdgeCases() {
        assertEquals(0 to 0, VideoPlayerContainerView.computeSurfaceSize(0, 0, 1920, 1080, VideoResizeMode.CONTAIN))
        assertEquals(300 to 200, VideoPlayerContainerView.computeSurfaceSize(300, 200, 0, 0, VideoResizeMode.CONTAIN))
        assertEquals(300 to 200, VideoPlayerContainerView.computeSurfaceSize(300, 200, 1920, 1080, VideoResizeMode.FILL))
    }
}
