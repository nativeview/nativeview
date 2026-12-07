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
import io.github.nativeview.video.MediaBackend
import io.github.nativeview.video.MediaBackendFactory
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode
import org.junit.Assert.assertEquals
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
import java.nio.ByteBuffer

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
    }

    override fun setOnPreparedListener(listener: ((Long, Int, Int) -> Unit)?) { onPrepared = listener }
    override fun setOnCompletionListener(listener: (() -> Unit)?) { onCompletion = listener }
    override fun setOnBufferingUpdateListener(listener: ((Int) -> Unit)?) { onBufferingUpdate = listener }
    override fun setOnSeekCompleteListener(listener: (() -> Unit)?) { onSeekComplete = listener }
    override fun setOnVideoSizeChangedListener(listener: ((Int, Int) -> Unit)?) { onVideoSizeChanged = listener }
    override fun setOnErrorListener(listener: ((Int, Int) -> Boolean)?) { onError = listener }
    override fun setOnInfoListener(listener: ((Int, Int) -> Boolean)?) { onInfo = listener }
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
        val ctor = FlutterPlugin.FlutterPluginBinding::class.java.constructors.first { it.parameterCount == 7 }
        binding = ctor.newInstance(
            context,
            null,
            messenger,
            null,
            registry,
            null,
            null,
        ) as FlutterPlugin.FlutterPluginBinding
        plugin.onAttachedToEngine(binding)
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
    fun drivesPlaybackLifecycleSourceGenGuardingAndReverseCallbacks() {
        assertTrue(invoke("createPlayer", mapOf("sessionId" to 5)).ok)
        val backend = createdBackends.single()

        assertTrue(
            invoke(
                "loadSource",
                mapOf("sessionId" to 5, "sourceGen" to 1, "uri" to "https://cdn.example/a.mp4"),
            ).ok,
        )
        val stalePrepared = backend.onPrepared!!
        assertEquals("https://cdn.example/a.mp4", backend.lastUri.toString())

        // Load a second source with sourceGen = 2; stale callbacks from sourceGen = 1 MUST be dropped!
        assertTrue(
            invoke(
                "loadSource",
                mapOf("sessionId" to 5, "sourceGen" to 2, "uri" to "https://cdn.example/b.mp4"),
            ).ok,
        )
        stalePrepared.invoke(9999L, 320, 240)
        shadowOf(context.mainLooper).idle()
        assertTrue(messenger.calls.isEmpty())

        // Live sourceGen = 2 callbacks emit cleanly.
        backend.durationMs = 15_000L
        backend.onPrepared?.invoke(15_000L, 1920, 1080)
        backend.onVideoSizeChanged?.invoke(1920, 1080)
        backend.onBufferingUpdate?.invoke(40)
        backend.onInfo?.invoke(MediaPlayer.MEDIA_INFO_BUFFERING_START, 0)
        backend.onInfo?.invoke(MediaPlayer.MEDIA_INFO_BUFFERING_END, 0)
        assertTrue(invoke("setVolume", mapOf("sessionId" to 5, "volume" to 0.5)).ok)
        assertTrue(invoke("setPlaybackRate", mapOf("sessionId" to 5, "rate" to 1.5)).ok)
        assertTrue(invoke("start", mapOf("sessionId" to 5)).ok)
        assertEquals(1.5f, backend.rate)
        assertEquals(0.5f, backend.volume)

        assertTrue(invoke("seekTo", mapOf("sessionId" to 5, "positionMs" to 4000)).ok)
        backend.onSeekComplete?.invoke()
        assertTrue(invoke("pause", mapOf("sessionId" to 5)).ok)
        backend.onCompletion?.invoke()
        shadowOf(context.mainLooper).idle()

        val methods = messenger.calls.map { it.method }
        assertTrue(
            methods.containsAll(
                listOf(
                    "onPrepared",
                    "onVideoSizeChanged",
                    "onBufferingUpdate",
                    "onBufferingStart",
                    "onBufferingEnd",
                    "onSeekComplete",
                    "onPositionUpdate",
                    "onCompletion",
                ),
            ),
        )
        val prep = messenger.calls.first { it.method == "onPrepared" }.arguments as Map<*, *>
        assertEquals(2, prep["sourceGen"])
        assertEquals(15_000L, prep["durationMs"])
        assertEquals(1920, prep["width"])

        // Error callback and release cleanup.
        backend.onError?.invoke(MediaPlayer.MEDIA_ERROR_SERVER_DIED, -1)
        shadowOf(context.mainLooper).idle()
        assertTrue(messenger.calls.any { it.method == "onError" })

        assertTrue(invoke("releasePlayer", mapOf("sessionId" to 5)).ok)
        assertEquals(0, plugin.activePlayerCount())
        assertTrue(backend.released)
    }

    @Test
    fun bindsPlatformViewSurfaceUpdatesFitAndPresentationAndDetachesSafely() {
        val factory = registry.factories[NvVideoFlutterPlugin.PLATFORM_VIEW_TYPE]!!
        // Create PlatformView BEFORE createPlayer arrives.
        val pv = factory.create(
            context,
            20,
            mapOf(
                "sessionId" to 3,
                "fit" to VideoResizeMode.CONTAIN,
                "controls" to false,
                "posterUri" to "https://cdn.example/p.jpg",
                "sampling" to 1,
            ),
        ) as VideoPlatformView
        shadowOf(context.mainLooper).idle()

        assertTrue(invoke("createPlayer", mapOf("sessionId" to 3)).ok)
        val backend = createdBackends.single()

        // Simulate SurfaceHolder creation & resizeMode + presentation updates.
        val holder = pv.surfaceView.holder
        plugin.onPlatformSurfaceChanged(3, pv, holder)
        shadowOf(context.mainLooper).idle()
        assertEquals(holder, backend.displayHolder)

        assertTrue(invoke("setResizeMode", mapOf("sessionId" to 3, "resizeMode" to VideoResizeMode.COVER)).ok)
        assertEquals(VideoResizeMode.COVER, pv.fitMode)

        assertTrue(
            invoke(
                "setViewPresentation",
                mapOf("sessionId" to 3, "controls" to true, "posterUri" to "https://cdn.example/p2.jpg", "sampling" to 2),
            ).ok,
        )
        assertEquals(true, pv.controlsEnabled)
        assertEquals("https://cdn.example/p2.jpg", pv.posterUri)
        assertEquals(2, pv.sampling)

        // Disposing PlatformView detaches display without releasing the player.
        pv.dispose()
        shadowOf(context.mainLooper).idle()
        assertNull(backend.displayHolder)
        assertEquals(1, plugin.activePlayerCount())

        // Engine detach releases every player.
        plugin.onDetachedFromEngine(binding)
        shadowOf(context.mainLooper).idle()
        assertEquals(0, plugin.activePlayerCount())
        assertTrue(backend.released)
    }
}
