package io.github.nativeview.video.flutter

import android.content.Context
import android.media.MediaPlayer
import android.net.Uri
import android.view.SurfaceHolder
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.plugin.common.StandardMethodCodec
import io.flutter.plugin.platform.PlatformViewFactory
import io.flutter.plugin.platform.PlatformViewRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.video.AndroidMediaBackend
import io.github.nativeview.video.MediaBackend
import io.github.nativeview.video.MediaBackendFactory
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowMediaPlayer
import org.robolectric.shadows.util.DataSource
import java.nio.ByteBuffer
import java.time.Duration

private class VideoTestMessenger : BinaryMessenger {
    val calls = ArrayList<MethodCall>()

    override fun send(channel: String, message: ByteBuffer?) {
        send(channel, message, null)
    }

    override fun send(channel: String, message: ByteBuffer?, callback: BinaryMessenger.BinaryReply?) {
        if (message != null) {
            message.rewind()
            calls.add(StandardMethodCodec.INSTANCE.decodeMethodCall(message))
        }
        callback?.reply(null)
    }

    override fun setMessageHandler(channel: String, handler: BinaryMessenger.BinaryMessageHandler?) {}
}

private class VideoTestViewRegistry : PlatformViewRegistry {
    val factories = HashMap<String, PlatformViewFactory>()

    override fun registerViewFactory(viewTypeId: String, factory: PlatformViewFactory): Boolean {
        factories[viewTypeId] = factory
        return true
    }
}

private class VideoTestResult : MethodChannel.Result {
    var ok = false
    var value: Any? = null
    var errorCode: String? = null
    var notImplemented = false

    override fun success(result: Any?) {
        ok = true
        value = result
    }

    override fun error(errorCode: String, errorMessage: String?, errorDetails: Any?) {
        this.errorCode = errorCode
    }

    override fun notImplemented() {
        notImplemented = true
    }
}

private class FakeVideoMediaBackend : MediaBackend {
    var lastUri: Uri? = null
    var preparedCalled = false
    var started = false
    var released = false
    var resetCount = 0
    var seekPos = 0
    var volume = 1.0f
    var rate = 1.0f
    var scalingMode = MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT
    var displayHolder: SurfaceHolder? = null
    val setDisplayHistory = ArrayList<SurfaceHolder?>()
    var throwOnDataSource: RuntimeException? = null

    override var currentPositionMs: Long = 0L
    override var durationMs: Long = 0L
    override var videoWidth: Int = 0
    override var videoHeight: Int = 0
    override val isPlaying: Boolean get() = started && !released

    var onPrepared: ((Long, Int, Int) -> Unit)? = null
    var onCompletion: (() -> Unit)? = null
    var onBufferingUpdate: ((Int) -> Unit)? = null
    var onSeekComplete: (() -> Unit)? = null
    var onVideoSizeChanged: ((Int, Int) -> Unit)? = null
    var onError: ((Int, Int) -> Boolean)? = null
    var onInfo: ((Int, Int) -> Boolean)? = null

    override fun setDataSource(context: Context, uri: Uri) {
        throwOnDataSource?.let { throw it }
        lastUri = uri
    }

    override fun prepareAsync() {
        preparedCalled = true
    }

    override fun start() {
        started = true
    }

    override fun pause() {
        started = false
    }

    override fun reset() {
        resetCount++
        started = false
    }

    override fun release() {
        released = true
        started = false
    }

    override fun seekTo(msec: Int) {
        seekPos = msec
        currentPositionMs = msec.toLong()
    }

    override fun setVolume(leftVolume: Float, rightVolume: Float) {
        volume = leftVolume
    }

    override fun setLooping(looping: Boolean) {}

    override fun setPlaybackRate(rate: Float): Boolean {
        this.rate = rate
        return true
    }

    override fun setVideoScalingMode(mode: Int) {
        scalingMode = mode
    }

    override fun setDisplay(holder: SurfaceHolder?) {
        displayHolder = holder
        setDisplayHistory.add(holder)
    }

    override fun setOnPreparedListener(listener: ((Long, Int, Int) -> Unit)?) { onPrepared = listener }
    override fun setOnCompletionListener(listener: (() -> Unit)?) { onCompletion = listener }
    override fun setOnBufferingUpdateListener(listener: ((Int) -> Unit)?) { onBufferingUpdate = listener }
    override fun setOnSeekCompleteListener(listener: (() -> Unit)?) { onSeekComplete = listener }
    override fun setOnVideoSizeChangedListener(listener: ((Int, Int) -> Unit)?) { onVideoSizeChanged = listener }
    override fun setOnErrorListener(listener: ((Int, Int) -> Boolean)?) { onError = listener }
    override fun setOnInfoListener(listener: ((Int, Int) -> Boolean)?) { onInfo = listener }
}

private fun makePluginBinding(
    context: Context,
    messenger: BinaryMessenger,
    registry: PlatformViewRegistry,
): FlutterPlugin.FlutterPluginBinding {
    val ctor = FlutterPlugin.FlutterPluginBinding::class.java.constructors.first { it.parameterCount == 7 }
    return ctor.newInstance(context, null, messenger, null, registry, null, null) as FlutterPlugin.FlutterPluginBinding
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvVideoFlutterPluginTest {
    private lateinit var context: Context
    private lateinit var messenger: VideoTestMessenger
    private lateinit var registry: VideoTestViewRegistry
    private lateinit var binding: FlutterPlugin.FlutterPluginBinding
    private lateinit var plugin: NvVideoFlutterPlugin
    private val createdBackends = ArrayList<FakeVideoMediaBackend>()

    @Before
    fun setUp() {
        context = RuntimeEnvironment.getApplication()
        messenger = VideoTestMessenger()
        registry = VideoTestViewRegistry()
        createdBackends.clear()
        plugin = NvVideoFlutterPlugin(
            mediaFactory = MediaBackendFactory { FakeVideoMediaBackend().also { createdBackends.add(it) } },
        )
        binding = makePluginBinding(context, messenger, registry)
        plugin.onAttachedToEngine(binding)
        shadowOf(context.mainLooper).idle()
    }

    private fun invoke(method: String, args: Map<String, Any?>? = null): VideoTestResult {
        val res = VideoTestResult()
        plugin.onMethodCall(MethodCall(method, args), res)
        shadowOf(context.mainLooper).idle()
        return res
    }

    @Test
    fun reportsCapabilitiesAndValidatesUriVolumeAndRate() {
        assertNotNull(registry.factories[NvVideoFlutterPlugin.PLATFORM_VIEW_TYPE])
        val caps = invoke("capabilities")
        assertTrue(caps.ok)
        @Suppress("UNCHECKED_CAST")
        val map = caps.value as Map<String, Any?>
        assertEquals(true, map["supported"])
        assertEquals(true, map["supportsHardwareDecode"])
        assertEquals(true, map["supportsRateControl"])

        assertTrue(invoke("createPlayer", mapOf("sessionId" to 1)).ok)
        assertEquals(1, plugin.activePlayerCount())

        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("loadSource", mapOf("sessionId" to 1, "sourceGen" to 1, "uri" to "javascript:alert(1)")).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("loadSource", mapOf("sessionId" to 1, "sourceGen" to 1, "uri" to "file:/etc/passwd")).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("setVolume", mapOf("sessionId" to 1, "volume" to Double.NaN)).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("setPlaybackRate", mapOf("sessionId" to 1, "rate" to 0.0)).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.NOT_FOUND.code}",
            invoke("start", mapOf("sessionId" to 999)).errorCode,
        )
    }

    @Test
    fun drivesPlaybackLifecycleSourceGenGuardingDataSourceFailureAndReset() {
        val factory = registry.factories[NvVideoFlutterPlugin.PLATFORM_VIEW_TYPE]!!
        val pv = factory.create(context, 1, mapOf("sessionId" to 5, "fit" to VideoResizeMode.CONTAIN)) as VideoPlatformView
        shadowOf(context.mainLooper).idle()

        assertTrue(invoke("createPlayer", mapOf("sessionId" to 5)).ok)
        val backend = createdBackends.single()

        // Exercise FakeVideoMediaBackend.throwOnDataSource -> emits onError with matching sourceGen.
        backend.throwOnDataSource = RuntimeException("disk I/O failure")
        assertTrue(
            invoke("loadSource", mapOf("sessionId" to 5, "sourceGen" to 1, "uri" to "https://cdn.example/bad.mp4")).ok,
        )
        val ioErr = messenger.calls.single { it.method == "onError" }.arguments as Map<*, *>
        assertEquals(1, ioErr["sourceGen"])
        assertEquals("disk I/O failure", ioErr["message"])
        messenger.calls.clear()
        backend.throwOnDataSource = null

        // Load sourceGen = 2 then supersede with sourceGen = 3; stale callbacks MUST be dropped.
        assertTrue(
            invoke("loadSource", mapOf("sessionId" to 5, "sourceGen" to 2, "uri" to "https://cdn.example/a.mp4")).ok,
        )
        val stalePrepared = backend.onPrepared!!
        assertTrue(
            invoke("loadSource", mapOf("sessionId" to 5, "sourceGen" to 3, "uri" to "https://cdn.example/b.mp4")).ok,
        )
        stalePrepared.invoke(9999L, 320, 240)
        shadowOf(context.mainLooper).idle()
        assertTrue(messenger.calls.isEmpty())

        // Live sourceGen = 3 callbacks emit cleanly and update PlatformView video dimensions.
        backend.durationMs = 15_000L
        backend.onPrepared?.invoke(15_000L, 1920, 1080)
        shadowOf(context.mainLooper).idle()
        assertEquals(1920, pv.videoWidth)
        assertEquals(1080, pv.videoHeight)

        // resetPlayer resets backend AND clears PlatformView aspect ratio back to (0, 0).
        val resetsBefore = backend.resetCount
        assertTrue(invoke("resetPlayer", mapOf("sessionId" to 5)).ok)
        assertEquals(resetsBefore + 1, backend.resetCount)
        assertEquals(0, pv.videoWidth)
        assertEquals(0, pv.videoHeight)
        pv.container.layout(0, 0, 400, 200)
        assertEquals(400, pv.surfaceView.width)
        assertEquals(200, pv.surfaceView.height)

        assertTrue(invoke("releasePlayer", mapOf("sessionId" to 5)).ok)
        assertEquals(0, plugin.activePlayerCount())
        assertTrue(backend.released)
    }

    @Test
    fun drivesRealSurfaceHolderCallbacksLayoutAttachDetachAndMultiViewSetDisplayDedup() {
        val factory = registry.factories[NvVideoFlutterPlugin.PLATFORM_VIEW_TYPE]!!
        // Create PlatformView with fit = COVER BEFORE createPlayer; createPlayer must adopt COVER.
        val pv1 = factory.create(
            context,
            20,
            mapOf(
                "sessionId" to 3,
                "fit" to VideoResizeMode.COVER,
                "controls" to false,
                "posterUri" to "https://cdn.example/p.jpg",
                "sampling" to 1,
            ),
        ) as VideoPlatformView
        shadowOf(context.mainLooper).idle()

        assertTrue(invoke("createPlayer", mapOf("sessionId" to 3)).ok)
        val backend = createdBackends.single()
        assertTrue(
            invoke("loadSource", mapOf("sessionId" to 3, "sourceGen" to 1, "uri" to "https://cdn.example/v.mp4")).ok,
        )
        assertEquals(
            "createPlayer must adopt PV initial fit=COVER so MediaPlayer scalingMode matches",
            MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT_WITH_CROPPING,
            backend.scalingMode,
        )

        // Drive real SurfaceHolder.Callback.surfaceCreated on pv1.
        val holder1 = pv1.surfaceView.holder
        shadowOf(pv1.surfaceView).fakeSurfaceHolder.callbacks.toList().forEach { it.surfaceCreated(holder1) }
        shadowOf(context.mainLooper).idle()
        assertEquals(holder1, backend.displayHolder)

        // Drive real View.layout() with 1920x1080 video in 400x400 container across COVER / CONTAIN / FILL.
        backend.onPrepared?.invoke(10_000L, 1920, 1080)
        shadowOf(context.mainLooper).idle()
        pv1.container.layout(0, 0, 400, 400)
        assertEquals(400, pv1.surfaceView.width)
        assertEquals(400, pv1.surfaceView.height)
        assertEquals(MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT_WITH_CROPPING, backend.scalingMode)

        assertTrue(invoke("attachView", mapOf("sessionId" to 3, "viewId" to 1L, "resizeMode" to VideoResizeMode.CONTAIN)).ok)
        pv1.container.layout(0, 0, 400, 400)
        assertEquals(400, pv1.surfaceView.width)
        assertEquals(225, pv1.surfaceView.height)
        assertEquals(MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT, backend.scalingMode)

        assertTrue(invoke("setResizeMode", mapOf("sessionId" to 3, "resizeMode" to VideoResizeMode.FILL)).ok)
        pv1.container.layout(0, 0, 400, 400)
        assertEquals(400, pv1.surfaceView.width)
        assertEquals(400, pv1.surfaceView.height)

        // Mount a second view pv2: explicit session resizeMode (FILL) must NOT be clobbered by pv2 creationParams (CONTAIN).
        val pv2 = factory.create(context, 21, mapOf("sessionId" to 3, "fit" to VideoResizeMode.CONTAIN)) as VideoPlatformView
        shadowOf(context.mainLooper).idle()
        assertEquals(VideoResizeMode.FILL, pv2.fitMode)

        val holder2 = pv2.surfaceView.holder
        shadowOf(pv2.surfaceView).fakeSurfaceHolder.callbacks.toList().forEach { it.surfaceCreated(holder2) }
        shadowOf(context.mainLooper).idle()
        assertEquals(holder2, backend.displayHolder)
        val setDisplayCountAfterPv2 = backend.setDisplayHistory.size

        // Destroying pv1's surface while pv2 is still active must NOT redundantly call setDisplay(holder2) again.
        shadowOf(pv1.surfaceView).fakeSurfaceHolder.callbacks.toList().forEach { it.surfaceDestroyed(holder1) }
        shadowOf(context.mainLooper).idle()
        assertEquals(holder2, backend.displayHolder)
        assertEquals(setDisplayCountAfterPv2, backend.setDisplayHistory.size)

        // Disposing pv2 detaches display; stale onPlatformSurfaceChanged for disposed pv2 must be ignored.
        pv2.dispose()
        shadowOf(context.mainLooper).idle()
        assertNull(backend.displayHolder)
        val countAfterDispose = backend.setDisplayHistory.size
        plugin.onPlatformSurfaceChanged(3, pv2, holder2)
        shadowOf(context.mainLooper).idle()
        assertNull(backend.displayHolder)
        assertEquals(countAfterDispose, backend.setDisplayHistory.size)

        assertTrue(invoke("detachView", mapOf("sessionId" to 3, "viewId" to 1L)).ok)
        pv1.dispose()
        shadowOf(context.mainLooper).idle()
    }

    @Test
    fun positionTicksEmitWhilePlayingAndStopOnPauseReleaseAndDetach() {
        assertTrue(invoke("createPlayer", mapOf("sessionId" to 6)).ok)
        val backend = createdBackends.single()
        assertTrue(
            invoke("loadSource", mapOf("sessionId" to 6, "sourceGen" to 1, "uri" to "https://cdn.example/tick.mp4")).ok,
        )
        backend.durationMs = 20_000L
        backend.currentPositionMs = 500L
        backend.onPrepared?.invoke(20_000L, 640, 360)
        shadowOf(context.mainLooper).idle()

        assertTrue(invoke("start", mapOf("sessionId" to 6)).ok)
        messenger.calls.clear()
        shadowOf(context.mainLooper).idleFor(Duration.ofMillis(250))
        assertTrue(
            "position ticks must emit onPositionUpdate while playing",
            messenger.calls.any { it.method == "onPositionUpdate" },
        )

        // Pause stops periodic ticks.
        assertTrue(invoke("pause", mapOf("sessionId" to 6)).ok)
        messenger.calls.clear()
        shadowOf(context.mainLooper).idleFor(Duration.ofMillis(1_000))
        assertFalse(
            "position ticks must stop after pause",
            messenger.calls.any { it.method == "onPositionUpdate" },
        )

        // Start again then detach engine -> stops ticks and releases backend.
        assertTrue(invoke("start", mapOf("sessionId" to 6)).ok)
        plugin.onDetachedFromEngine(binding)
        shadowOf(context.mainLooper).idle()
        messenger.calls.clear()
        shadowOf(context.mainLooper).idleFor(Duration.ofMillis(1_000))
        assertFalse(
            "position ticks must stop after engine detach",
            messenger.calls.any { it.method == "onPositionUpdate" },
        )
        assertTrue(backend.released)
    }

    @Test
    fun realAndroidMediaBackendEndToEndWithShadowMediaPlayer() {
        val realMessenger = VideoTestMessenger()
        val realRegistry = VideoTestViewRegistry()
        val players = ArrayList<MediaPlayer>()
        val realPlugin = NvVideoFlutterPlugin(
            mediaFactory = MediaBackendFactory {
                val mp = MediaPlayer()
                players.add(mp)
                AndroidMediaBackend(mp)
            },
        )
        val realBinding = makePluginBinding(context, realMessenger, realRegistry)
        realPlugin.onAttachedToEngine(realBinding)
        shadowOf(context.mainLooper).idle()

        fun callReal(method: String, args: Map<String, Any?>? = null): VideoTestResult {
            val res = VideoTestResult()
            realPlugin.onMethodCall(MethodCall(method, args), res)
            shadowOf(context.mainLooper).idle()
            return res
        }

        val normalizedFileUri = Uri.parse("file:///tmp/flutter_video_e2e.mp4")
        val ds = DataSource.toDataSource(context, normalizedFileUri)
        ShadowMediaPlayer.addMediaInfo(ds, ShadowMediaPlayer.MediaInfo(/* duration= */ 12_000, /* preparationDelay= */ 0))

        assertTrue(callReal("createPlayer", mapOf("sessionId" to 11)).ok)
        val mp = players.single()
        val shadowMp = shadowOf(mp)

        // Uppercase FILE:// exercises normalizeScheme() against real MediaPlayer + ShadowMediaPlayer.
        assertTrue(
            callReal("loadSource", mapOf("sessionId" to 11, "sourceGen" to 1, "uri" to "FILE:///tmp/flutter_video_e2e.mp4")).ok,
        )
        assertEquals(normalizedFileUri, shadowMp.sourceUri)
        assertEquals(ShadowMediaPlayer.State.PREPARED, shadowMp.state)
        val prepared = realMessenger.calls.first { it.method == "onPrepared" }.arguments as Map<*, *>
        assertEquals(12_000L, prepared["durationMs"])

        assertTrue(callReal("start", mapOf("sessionId" to 11)).ok)
        assertEquals(ShadowMediaPlayer.State.STARTED, shadowMp.state)
        assertTrue(mp.isPlaying)

        assertTrue(callReal("setVolume", mapOf("sessionId" to 11, "volume" to 0.75)).ok)
        assertTrue(callReal("setPlaybackRate", mapOf("sessionId" to 11, "rate" to 1.5)).ok)

        shadowMp.seekDelay = 50
        assertTrue(callReal("seekTo", mapOf("sessionId" to 11, "positionMs" to 3_000)).ok)
        shadowOf(context.mainLooper).idleFor(Duration.ofMillis(100))
        assertTrue(realMessenger.calls.any { it.method == "onSeekComplete" })

        assertTrue(callReal("pause", mapOf("sessionId" to 11)).ok)
        assertEquals(ShadowMediaPlayer.State.PAUSED, shadowMp.state)

        shadowMp.invokeCompletionListener()
        shadowOf(context.mainLooper).idle()
        assertTrue(realMessenger.calls.any { it.method == "onCompletion" })

        shadowMp.invokeErrorListener(MediaPlayer.MEDIA_ERROR_IO, -1004)
        shadowOf(context.mainLooper).idle()
        assertTrue(realMessenger.calls.any { it.method == "onError" })

        assertTrue(callReal("releasePlayer", mapOf("sessionId" to 11)).ok)
        assertEquals(ShadowMediaPlayer.State.END, shadowMp.state)
        realPlugin.onDetachedFromEngine(realBinding)
        shadowOf(context.mainLooper).idle()
    }
}
