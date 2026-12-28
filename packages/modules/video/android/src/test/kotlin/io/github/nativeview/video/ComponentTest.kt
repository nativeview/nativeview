package io.github.nativeview.video

import android.app.Activity
import android.graphics.SurfaceTexture
import android.media.MediaPlayer
import android.os.Handler
import android.os.Looper
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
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
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.nio.ByteBuffer
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Robolectric verification of [NvVideoAndroidComponent] mounted through [NvSceneRenderer]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ComponentTest {

    private lateinit var root: FrameLayout
    private lateinit var renderer: NvSceneRenderer
    private lateinit var backends: ArrayList<FakeMediaBackend>
    private lateinit var videoHost: AndroidVideoHost
    private lateinit var component: NvVideoAndroidComponent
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
        component = NvVideoAndroidComponent(videoHost)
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
            .set(t, 2, VideoPlayer.POSITION_X, 0.5f)
            .set(t, 2, VideoPlayer.POSITION_Y, 0.5f)
            .set(t, 2, VideoPlayer.VIEW_X, 0.0f)
            .set(t, 2, VideoPlayer.VIEW_Y, 0.0f)
            .set(t, 2, VideoPlayer.VIEW_W, 1.0f)
            .set(t, 2, VideoPlayer.VIEW_H, 1.0f)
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

        // Padding applies to clipContainer; surfaceView sits at (0, 0) inside clipContainer.
        container.setPadding(10, 20, 10, 20)
        container.layout(0, 0, 400, 400)
        assertEquals(10, container.clipContainer.left)
        assertEquals(20, container.clipContainer.top)
        assertEquals(380, container.clipContainer.width)
        assertEquals(360, container.clipContainer.height)
        assertEquals(0, container.surfaceView.left)
        assertEquals(0, container.surfaceView.top)
        assertEquals(10, container.clipContainer.left + container.surfaceView.left)
        assertEquals(20, container.clipContainer.top + container.surfaceView.top)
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

    @Test
    fun synchronousSizeCallbackDuringReattachUpdatesDimensionsAndRelayouts() {
        val surfaceToken = 13L or (1L shl 32)
        val sid = videoHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/reattach.mp4", volume = 1.0f),
        )
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val hostParent = FrameLayout(activity)
        activity.setContentView(hostParent)

        val container = VideoPlayerContainerView(activity, videoHost)
        hostParent.addView(container)
        container.layout(0, 0, 400, 400)
        container.bind(sid, fit = VideoResizeMode.CONTAIN)
        assertEquals(0, container.videoWidth)
        assertEquals(0, container.videoHeight)

        // Detach from window, prepare session to 1920x1080 while detached, then re-attach to window.
        // `attachSessionSurface` fires `sizeObserver.onVideoSizeChanged` synchronously before returning.
        hostParent.removeView(container)
        backends.single().triggerPrepared(10_000L, 1920, 1080)
        assertEquals(0, container.videoWidth)
        assertEquals(0, container.videoHeight)

        hostParent.addView(container)
        assertEquals(1920, container.videoWidth)
        assertEquals(1080, container.videoHeight)
        assertEquals(400, container.surfaceView.width)
        assertEquals(225, container.surfaceView.height)

        // Same-session re-bind after window detach also picks up synchronous dimensions.
        hostParent.removeView(container)
        backends.single().triggerVideoSizeChanged(1080, 1920)
        container.bind(sid, fit = VideoResizeMode.CONTAIN)
        assertEquals(1080, container.videoWidth)
        assertEquals(1920, container.videoHeight)
        assertEquals(225, container.surfaceView.width)
        assertEquals(400, container.surfaceView.height)
    }

    @Test
    fun staleSizeObserverFromPriorSessionIsIgnoredAfterSwitchingSession() {
        val surfaceToken = 15L or (1L shl 32)
        val sid1 = videoHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/s1.mp4", volume = 1.0f),
        )
        val sid2 = videoHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/s2.mp4", volume = 1.0f),
        )
        backends[0].triggerPrepared(15_000L, 1920, 1080)
        backends[1].triggerPrepared(25_000L, 640, 480)

        val container = VideoPlayerContainerView(RuntimeEnvironment.getApplication(), videoHost)
        container.layout(0, 0, 400, 400)
        container.bind(sid1)
        assertEquals(1920, container.videoWidth)
        assertEquals(1080, container.videoHeight)

        val staleObserver = container.createSizeObserver(sid1, container.currentAttachGeneration())

        // Queue a background size callback for sid1 without draining the main looper, then switch to sid2.
        val latch = CountDownLatch(1)
        Thread {
            backends[0].triggerVideoSizeChanged(3840, 2160)
            latch.countDown()
        }.start()
        latch.await(2, TimeUnit.SECONDS)

        container.bind(sid2)
        assertEquals(sid2, container.boundSessionId)
        assertEquals(640, container.videoWidth)
        assertEquals(480, container.videoHeight)

        // Draining main looper must not apply the cancelled sid1 callback.
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(640, container.videoWidth)
        assertEquals(480, container.videoHeight)

        // Even an in-flight observer reference captured before sid1 detached is ignored on main & worker threads.
        staleObserver.onVideoSizeChanged(3840, 2160)
        val staleLatch = CountDownLatch(1)
        Thread {
            staleObserver.onVideoSizeChanged(2560, 1440)
            staleLatch.countDown()
        }.start()
        staleLatch.await(2, TimeUnit.SECONDS)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(640, container.videoWidth)
        assertEquals(480, container.videoHeight)
    }

    @Test
    fun rebindAfterDetachAndCleanupReattachesAlreadyValidSurfaceHolderWithoutSurfaceCreated() {
        val surfaceToken = 17L or (1L shl 32)
        val sid1 = videoHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/valid1.mp4", volume = 1.0f),
        )
        val sid2 = videoHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/valid2.mp4", volume = 1.0f),
        )

        val texture = SurfaceTexture(0)
        val validSurface = Surface(texture)
        try {
            val validHolder = ValidSurfaceHolder(validSurface)
            val customSurfaceView = object : SurfaceView(RuntimeEnvironment.getApplication()) {
                override fun getHolder(): SurfaceHolder = validHolder
            }

            val container = VideoPlayerContainerView(
                RuntimeEnvironment.getApplication(),
                videoHost,
                customSurfaceView,
            )
            container.bind(sid1)
            assertSame(validHolder, backends[0].displayHolder)

            container.detachAndCleanup()
            assertNull(backends[0].displayHolder)
            assertEquals(0, validHolder.callbacks.size)

            // Re-binding to sid2 with the already-valid surface immediately attaches displayHolder
            // without waiting for a new surfaceCreated callback.
            container.bind(sid2)
            assertEquals(1, validHolder.callbacks.size)
            assertSame(validHolder, backends[1].displayHolder)
        } finally {
            validSurface.release()
            texture.release()
        }
    }

    @Test
    fun reentrantBindDuringSurfaceDestroyedDoesNotResurrectDyingSurface() {
        val context = RuntimeEnvironment.getApplication()
        val localBackends = ArrayList<FakeMediaBackend>()
        val reentrantSink = PausedCallbackEventSink()
        val localHost = AndroidVideoHost(
            context = context,
            mediaFactory = { FakeMediaBackend().also { localBackends.add(it) } },
            eventSink = reentrantSink,
            progressHandler = Handler(Looper.getMainLooper()),
        )

        val surfaceToken = 19L or (1L shl 32)
        val sid1 = localHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/dying1.mp4", autoplay = true, allowBackgroundAudio = false, volume = 1.0f),
        )
        val sid2 = localHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/dying2.mp4", autoplay = true, allowBackgroundAudio = false, volume = 1.0f),
        )
        val sid3 = localHost.createSession(
            surfaceToken,
            VideoPlayerConfig(sourceUri = "https://example.com/dying3.mp4", autoplay = true, allowBackgroundAudio = false, volume = 1.0f),
        )
        localBackends[0].triggerPrepared(15_000L, 1280, 720)
        localBackends[1].triggerPrepared(15_000L, 1280, 720)
        localBackends[2].triggerPrepared(15_000L, 1280, 720)

        val texture = SurfaceTexture(0)
        val dyingSurface = Surface(texture)
        try {
            val validHolder = ValidSurfaceHolder(dyingSurface)
            val customSurfaceView = object : SurfaceView(context) {
                override fun getHolder(): SurfaceHolder = validHolder
            }

            val container = VideoPlayerContainerView(context, localHost, customSurfaceView)
            container.bind(sid1)
            assertSame(validHolder, localBackends[0].displayHolder)
            assertEquals(VideoPlaybackState.Playing, localHost.playbackState(surfaceToken, sid1).state)

            // Case 1: Re-entrant `bind(sid2)` from the synchronous `Paused` callback during `surfaceDestroyed`.
            // Per Android's SurfaceHolder contract, `dyingSurface.isValid` is still true during `surfaceDestroyed`.
            var reentrantBindCount = 0
            reentrantSink.onPaused = { pausedSid ->
                if (pausedSid == sid1) {
                    reentrantBindCount++
                    container.bind(sid2)
                }
            }
            for (cb in validHolder.callbacks.toList()) cb.surfaceDestroyed(validHolder)

            assertEquals(1, reentrantBindCount)
            assertEquals(sid2, container.boundSessionId)
            assertNull(localBackends[0].displayHolder)
            assertNull(localBackends[1].displayHolder)
            assertEquals(0, localBackends[1].displayHistory.count { it != null })

            // Deliver a fresh surfaceCreated -> sid2 now attaches cleanly and resumes.
            for (cb in validHolder.callbacks.toList()) cb.surfaceCreated(validHolder)
            assertSame(validHolder, localBackends[1].displayHolder)
            localHost.play(surfaceToken, sid2)
            assertEquals(VideoPlaybackState.Playing, localHost.playbackState(surfaceToken, sid2).state)

            // Case 2: Re-entrant `detachAndCleanup()` + `bind(sid3)` during `surfaceDestroyed`
            // (resets holderCallbackRegistered=false while still inside surfaceDestroyed).
            reentrantSink.onPaused = { pausedSid ->
                if (pausedSid == sid2) {
                    reentrantBindCount++
                    container.detachAndCleanup()
                    container.bind(sid3)
                }
            }
            for (cb in validHolder.callbacks.toList()) cb.surfaceDestroyed(validHolder)

            assertEquals(2, reentrantBindCount)
            assertEquals(sid3, container.boundSessionId)
            assertNull(localBackends[1].displayHolder)
            assertNull(localBackends[2].displayHolder)
            assertEquals(0, localBackends[2].displayHistory.count { it != null })

            // Subsequent surfaceCreated attaches sid3 to the new surface cleanly.
            for (cb in validHolder.callbacks.toList()) cb.surfaceCreated(validHolder)
            assertSame(validHolder, localBackends[2].displayHolder)
        } finally {
            localHost.close()
            dyingSurface.release()
            texture.release()
        }
    }

    @Test
    fun reentrantBindDuringDetachPathsPreservesReentrantBindingWithoutLeaks() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val hostParent = FrameLayout(activity)
        activity.setContentView(hostParent)

        val localBackends = ArrayList<FakeMediaBackend>()
        val reentrantSink = PausedCallbackEventSink()
        val localHost = AndroidVideoHost(
            context = activity,
            mediaFactory = { FakeMediaBackend().also { localBackends.add(it) } },
            eventSink = reentrantSink,
            progressHandler = Handler(Looper.getMainLooper()),
        )

        val surfaceToken = 23L or (1L shl 32)
        val cfg = { n: Int ->
            VideoPlayerConfig(sourceUri = "https://example.com/re$n.mp4", autoplay = true, allowBackgroundAudio = false, volume = 1.0f)
        }
        val sid1 = localHost.createSession(surfaceToken, cfg(1))
        val sid2 = localHost.createSession(surfaceToken, cfg(2))
        val sid3 = localHost.createSession(surfaceToken, cfg(3))
        localBackends[0].triggerPrepared(15_000L, 1280, 720)
        localBackends[1].triggerPrepared(15_000L, 640, 480)
        localBackends[2].triggerPrepared(15_000L, 1920, 1080)

        val texture = SurfaceTexture(0)
        val validSurface = Surface(texture)
        try {
            val validHolder = ValidSurfaceHolder(validSurface)
            val customSurfaceView = object : SurfaceView(activity) {
                override fun getHolder(): SurfaceHolder = validHolder
            }
            val container = VideoPlayerContainerView(activity, localHost, customSurfaceView)
            hostParent.addView(container)

            // 1. Re-entrant bind(sid3) triggered by Paused during bind(sid2).
            container.bind(sid1)
            assertSame(validHolder, localBackends[0].displayHolder)
            reentrantSink.onPaused = { pausedSid ->
                if (pausedSid == sid1) {
                    reentrantSink.onPaused = null
                    container.bind(sid3)
                }
            }
            container.bind(sid2)
            assertEquals(sid3, container.boundSessionId)
            assertEquals(1920, container.videoWidth)
            assertEquals(1080, container.videoHeight)
            assertNull(localBackends[0].displayHolder)
            assertNull(localBackends[1].displayHolder)
            assertEquals(0, localBackends[1].displayHistory.count { it != null })
            assertSame(validHolder, localBackends[2].displayHolder)

            // 2. Re-entrant bind(sid2) triggered by Paused during detachAndCleanup().
            reentrantSink.onPaused = { pausedSid ->
                if (pausedSid == sid3) {
                    reentrantSink.onPaused = null
                    container.bind(sid2)
                }
            }
            container.detachAndCleanup()
            assertEquals(sid2, container.boundSessionId)
            assertEquals(640, container.videoWidth)
            assertEquals(480, container.videoHeight)
            assertNull(localBackends[2].displayHolder)
            assertSame(validHolder, localBackends[1].displayHolder)
            assertEquals(1, validHolder.callbacks.size)

            // 3. Re-entrant bind(sid3) triggered by Paused during onDetachedFromWindow().
            localHost.play(surfaceToken, sid2)
            reentrantSink.onPaused = { pausedSid ->
                if (pausedSid == sid2) {
                    reentrantSink.onPaused = null
                    container.bind(sid3)
                }
            }
            hostParent.removeView(container)
            assertEquals(sid3, container.boundSessionId)
            assertNull(localBackends[1].displayHolder)
            assertSame(validHolder, localBackends[2].displayHolder)

            // Final cleanup detaches sid3 cleanly (proves attachedToHost remained true, zero leaks).
            container.detachAndCleanup()
            assertEquals(0, container.boundSessionId)
            assertNull(localBackends[0].displayHolder)
            assertNull(localBackends[1].displayHolder)
            assertNull(localBackends[2].displayHolder)
            assertEquals(0, validHolder.callbacks.size)
        } finally {
            localHost.close()
            validSurface.release()
            texture.release()
        }
    }
}
