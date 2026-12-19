package io.github.nativeview.video.flutter

import android.content.Context
import android.media.MediaPlayer
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.SurfaceHolder
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.video.AndroidMediaBackend
import io.github.nativeview.video.MediaBackend
import io.github.nativeview.video.MediaBackendFactory
import io.github.nativeview.video.UriPolicy
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode

/**
 * Android Flutter plugin implementing `io.github.nativeview.video/flutter` [MethodChannel] and
 * `io.github.nativeview.video/platform_view` [io.flutter.plugin.platform.PlatformViewFactory]
 * over `packages/modules/video/android`'s [MediaBackend] (`MediaPlayer`) and [UriPolicy].
 */
class NvVideoFlutterPlugin @JvmOverloads constructor(
    private val mediaFactory: MediaBackendFactory = AndroidMediaBackend.DEFAULT_FACTORY,
    private val mainHandler: Handler = Handler(Looper.getMainLooper()),
) : FlutterPlugin, MethodChannel.MethodCallHandler {

    private class PlayerSlot(
        val sessionId: Int,
        val backend: MediaBackend,
    ) {
        var sourceGen: Int = 0
        var activeSource: Boolean = false
        var prepared: Boolean = false
        var playing: Boolean = false
        var released: Boolean = false
        var effectiveVolume: Float = 1.0f
        var playbackRate: Float = 1.0f
        var appliedRate: Float = 1.0f
        var resizeMode: Int = VideoResizeMode.CONTAIN
        var resizeModeExplicitlySet: Boolean = false
        var controlsEnabled: Boolean = true
        var posterUri: String = ""
        var sampling: Int = 0
        var presentationExplicitlySet: Boolean = false
        var videoWidth: Int = 0
        var videoHeight: Int = 0
        var activeHolder: SurfaceHolder? = null
        var positionTick: Runnable? = null

        fun isLiveGeneration(gen: Int): Boolean = !released && activeSource && sourceGen == gen

        fun scalingMode(): Int = if (resizeMode == VideoResizeMode.COVER) {
            MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT_WITH_CROPPING
        } else {
            MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT
        }
    }

    private var appContext: Context? = null
    private var channel: MethodChannel? = null
    private var detached: Boolean = false
    private val slots = LinkedHashMap<Int, PlayerSlot>()
    private val viewsBySession = LinkedHashMap<Int, ArrayList<VideoPlatformView>>()

    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        enqueueMain {
            detached = false
            appContext = binding.applicationContext
            val methodChannel = MethodChannel(binding.binaryMessenger, CHANNEL_NAME)
            methodChannel.setMethodCallHandler(this)
            channel = methodChannel
            binding.platformViewRegistry.registerViewFactory(
                PLATFORM_VIEW_TYPE,
                VideoPlatformViewFactory(this),
            )
        }
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        enqueueMain {
            detached = true
            channel?.setMethodCallHandler(null)
            channel = null
            for (sid in ArrayList(slots.keys)) {
                releaseSlot(sid)
            }
            viewsBySession.clear()
            appContext = null
        }
    }

    internal fun activePlayerCount(): Int = slots.size

    internal fun registerPlatformView(sessionId: Int, view: VideoPlatformView) {
        enqueueMain {
            if (detached || sessionId <= 0) return@enqueueMain
            val list = viewsBySession.getOrPut(sessionId) { ArrayList() }
            if (list.none { it === view }) {
                list.add(view)
            }
            val slot = slots[sessionId]
            if (slot != null && !slot.released) {
                if (slot.resizeModeExplicitlySet) {
                    view.updateFit(slot.resizeMode)
                } else {
                    slot.resizeMode = view.fitMode
                    if (slot.activeSource || slot.prepared) {
                        slot.backend.setVideoScalingMode(slot.scalingMode())
                    }
                }
                if (slot.presentationExplicitlySet) {
                    view.updatePresentation(slot.controlsEnabled, slot.posterUri, slot.sampling)
                } else {
                    slot.controlsEnabled = view.controlsEnabled
                    slot.posterUri = view.posterUri
                    slot.sampling = view.sampling
                }
                if (slot.videoWidth > 0 && slot.videoHeight > 0) {
                    view.updateVideoSize(slot.videoWidth, slot.videoHeight)
                }
                syncDisplay(slot)
            }
        }
    }

    internal fun unregisterPlatformView(sessionId: Int, view: VideoPlatformView) {
        enqueueMain {
            val list = viewsBySession[sessionId]
            if (list != null) {
                list.removeAll { it === view }
                if (list.isEmpty()) viewsBySession.remove(sessionId)
            }
            val slot = slots[sessionId]
            if (slot != null && !slot.released) {
                syncDisplay(slot)
            }
        }
    }

    internal fun onPlatformSurfaceChanged(sessionId: Int, view: VideoPlatformView, holder: SurfaceHolder?) {
        enqueueMain {
            if (detached) return@enqueueMain
            val registered = viewsBySession[sessionId]?.any { it === view } == true
            if (!registered) return@enqueueMain
            if (holder != null && view.activeHolder !== holder) return@enqueueMain
            val slot = slots[sessionId] ?: return@enqueueMain
            if (slot.released) return@enqueueMain
            syncDisplay(slot)
        }
    }

    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        enqueueMain {
            if (detached || appContext == null) {
                result.error("NV_${WireCodec.ModStatus.NULL_HANDLE.code}", "Video plugin not attached", null)
                return@enqueueMain
            }
            try {
                handleVideoMethod(call, result)
            } catch (e: DirectException) {
                result.error("NV_${e.statusCode()}", e.message ?: "Video error", null)
            } catch (t: Throwable) {
                result.error("NV_${WireCodec.ModStatus.INTERNAL_ERROR.code}", t.message ?: "Video internal error", null)
            }
        }
    }

    private fun handleVideoMethod(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "capabilities" -> result.success(
                mapOf(
                    "supported" to true,
                    "supportsHardwareDecode" to true,
                    "supportsExternalTexture" to false,
                    "supportsRateControl" to (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M),
                    "supportsPip" to false,
                ),
            )
            "createPlayer" -> {
                val sid = call.argument<Number>("sessionId")?.toInt() ?: 0
                if (sid <= 0) {
                    throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "sessionId must be positive")
                }
                releaseSlot(sid)
                val slot = PlayerSlot(sid, mediaFactory.create())
                slots[sid] = slot
                viewsBySession[sid]?.lastOrNull()?.let { view ->
                    slot.resizeMode = view.fitMode
                    slot.controlsEnabled = view.controlsEnabled
                    slot.posterUri = view.posterUri
                    slot.sampling = view.sampling
                }
                slot.backend.setLooping(false)
                slot.backend.setVolume(slot.effectiveVolume, slot.effectiveVolume)
                syncDisplay(slot)
                result.success(null)
            }
            "loadSource" -> handleLoadSource(call, result)
            "resetPlayer" -> {
                val slot = requireLiveSlot(call)
                stopPositionTicks(slot)
                slot.activeSource = false
                slot.prepared = false
                slot.playing = false
                slot.videoWidth = 0
                slot.videoHeight = 0
                slot.appliedRate = 1.0f
                slot.backend.reset()
                slot.activeHolder = null
                viewsBySession[slot.sessionId]?.forEach { it.updateVideoSize(0, 0) }
                result.success(null)
            }
            "start" -> {
                val slot = requireLiveSlot(call)
                slot.playing = true
                slot.backend.start()
                applyRateIfNeeded(slot)
                startPositionTicks(slot)
                result.success(null)
            }
            "pause" -> {
                val slot = requireLiveSlot(call)
                slot.playing = false
                stopPositionTicks(slot)
                slot.backend.pause()
                emitPositionSnapshot(slot)
                result.success(null)
            }
            "seekTo" -> {
                val slot = requireLiveSlot(call)
                val rawMs = call.argument<Number>("positionMs")?.toLong() ?: 0L
                val clamped = rawMs.coerceIn(0L, Int.MAX_VALUE.toLong()).toInt()
                slot.backend.seekTo(clamped)
                result.success(null)
            }
            "setVolume" -> {
                val slot = requireLiveSlot(call)
                val raw = call.argument<Number>("volume")?.toFloat() ?: Float.NaN
                val validated = UriPolicy.validateVolume(raw)
                slot.effectiveVolume = validated
                slot.backend.setVolume(validated, validated)
                result.success(null)
            }
            "setPlaybackRate" -> {
                val slot = requireLiveSlot(call)
                val raw = call.argument<Number>("rate")?.toFloat() ?: Float.NaN
                val validated = UriPolicy.validatePlaybackRate(raw)
                slot.playbackRate = validated
                if (slot.prepared && slot.playing) {
                    applyRateIfNeeded(slot)
                }
                result.success(null)
            }
            "setResizeMode" -> {
                val slot = requireLiveSlot(call)
                val mode = call.argument<Number>("resizeMode")?.toInt() ?: VideoResizeMode.CONTAIN
                slot.resizeMode = mode
                slot.resizeModeExplicitlySet = true
                if (slot.activeSource || slot.prepared) {
                    slot.backend.setVideoScalingMode(slot.scalingMode())
                }
                viewsBySession[slot.sessionId]?.forEach { it.updateFit(mode) }
                result.success(null)
            }
            "setViewPresentation" -> {
                val slot = requireLiveSlot(call)
                slot.controlsEnabled = call.argument<Boolean>("controls") ?: true
                slot.posterUri = call.argument<String>("posterUri") ?: ""
                slot.sampling = call.argument<Number>("sampling")?.toInt() ?: 0
                slot.presentationExplicitlySet = true
                viewsBySession[slot.sessionId]?.forEach {
                    it.updatePresentation(slot.controlsEnabled, slot.posterUri, slot.sampling)
                }
                result.success(null)
            }
            "attachView" -> {
                val sid = call.argument<Number>("sessionId")?.toInt() ?: 0
                val hasMode = call.hasArgument("resizeMode")
                val mode = call.argument<Number>("resizeMode")?.toInt() ?: VideoResizeMode.CONTAIN
                slots[sid]?.takeIf { !it.released }?.let { slot ->
                    if (hasMode) {
                        slot.resizeMode = mode
                        slot.resizeModeExplicitlySet = true
                    }
                    if (slot.activeSource || slot.prepared) {
                        slot.backend.setVideoScalingMode(slot.scalingMode())
                    }
                    viewsBySession[sid]?.forEach { it.updateFit(slot.resizeMode) }
                    syncDisplay(slot)
                }
                result.success(null)
            }
            "detachView" -> result.success(null)
            "releasePlayer" -> {
                val sid = call.argument<Number>("sessionId")?.toInt() ?: 0
                releaseSlot(sid)
                result.success(null)
            }
            else -> result.notImplemented()
        }
    }

    private fun handleLoadSource(call: MethodCall, result: MethodChannel.Result) {
        val slot = requireLiveSlot(call)
        val gen = call.argument<Number>("sourceGen")?.toInt() ?: 0
        val rawUri = call.argument<String>("uri") ?: ""
        val validated = UriPolicy.validateMediaUri(rawUri)

        stopPositionTicks(slot)
        slot.sourceGen = gen
        slot.activeSource = true
        slot.prepared = false
        slot.playing = false
        slot.appliedRate = 1.0f
        slot.videoWidth = 0
        slot.videoHeight = 0
        viewsBySession[slot.sessionId]?.forEach { it.updateVideoSize(0, 0) }

        slot.backend.reset()
        slot.activeHolder = null
        wireBackendCallbacks(slot, gen)
        slot.backend.setLooping(false)
        slot.backend.setVolume(slot.effectiveVolume, slot.effectiveVolume)
        syncDisplay(slot)
        slot.backend.setVideoScalingMode(slot.scalingMode())

        try {
            slot.backend.setDataSource(appContext!!, Uri.parse(validated).normalizeScheme())
            slot.backend.prepareAsync()
        } catch (t: Throwable) {
            slot.activeSource = false
            emitEvent(
                "onError",
                mapOf(
                    "sessionId" to slot.sessionId,
                    "sourceGen" to gen,
                    "code" to MediaPlayer.MEDIA_ERROR_UNKNOWN,
                    "message" to (t.message ?: "Failed to load media source"),
                ),
            )
        }
        result.success(null)
    }

    private fun wireBackendCallbacks(slot: PlayerSlot, gen: Int) {
        slot.backend.setOnPreparedListener { durationMs, width, height ->
            enqueueMain {
                if (!slot.isLiveGeneration(gen)) return@enqueueMain
                slot.prepared = true
                slot.videoWidth = width.coerceAtLeast(0)
                slot.videoHeight = height.coerceAtLeast(0)
                slot.backend.setVideoScalingMode(slot.scalingMode())
                viewsBySession[slot.sessionId]?.forEach {
                    it.updateVideoSize(slot.videoWidth, slot.videoHeight)
                }
                emitEvent(
                    "onPrepared",
                    mapOf(
                        "sessionId" to slot.sessionId,
                        "sourceGen" to gen,
                        "durationMs" to durationMs.coerceAtLeast(0L),
                        "width" to slot.videoWidth,
                        "height" to slot.videoHeight,
                    ),
                )
            }
        }
        slot.backend.setOnCompletionListener {
            enqueueMain {
                if (!slot.isLiveGeneration(gen)) return@enqueueMain
                slot.playing = false
                stopPositionTicks(slot)
                emitEvent("onCompletion", mapOf("sessionId" to slot.sessionId, "sourceGen" to gen))
            }
        }
        slot.backend.setOnBufferingUpdateListener { percent ->
            enqueueMain {
                if (!slot.isLiveGeneration(gen)) return@enqueueMain
                emitEvent(
                    "onBufferingUpdate",
                    mapOf(
                        "sessionId" to slot.sessionId,
                        "sourceGen" to gen,
                        "percent" to percent.coerceIn(0, 100),
                    ),
                )
            }
        }
        slot.backend.setOnSeekCompleteListener {
            enqueueMain {
                if (!slot.isLiveGeneration(gen)) return@enqueueMain
                emitPositionSnapshot(slot)
                emitEvent("onSeekComplete", mapOf("sessionId" to slot.sessionId, "sourceGen" to gen))
            }
        }
        slot.backend.setOnVideoSizeChangedListener { width, height ->
            enqueueMain {
                if (!slot.isLiveGeneration(gen)) return@enqueueMain
                val w = width.coerceAtLeast(0)
                val h = height.coerceAtLeast(0)
                slot.videoWidth = w
                slot.videoHeight = h
                viewsBySession[slot.sessionId]?.forEach { it.updateVideoSize(w, h) }
                emitEvent(
                    "onVideoSizeChanged",
                    mapOf(
                        "sessionId" to slot.sessionId,
                        "sourceGen" to gen,
                        "width" to w,
                        "height" to h,
                    ),
                )
            }
        }
        slot.backend.setOnErrorListener { what, extra ->
            enqueueMain {
                if (!slot.isLiveGeneration(gen)) return@enqueueMain
                slot.activeSource = false
                slot.prepared = false
                slot.playing = false
                stopPositionTicks(slot)
                emitEvent(
                    "onError",
                    mapOf(
                        "sessionId" to slot.sessionId,
                        "sourceGen" to gen,
                        "code" to what,
                        "message" to "MediaPlayer error (what=$what, extra=$extra)",
                    ),
                )
            }
            true
        }
        slot.backend.setOnInfoListener { what, _ ->
            when (what) {
                MediaPlayer.MEDIA_INFO_BUFFERING_START -> {
                    enqueueMain {
                        if (!slot.isLiveGeneration(gen)) return@enqueueMain
                        emitEvent("onBufferingStart", mapOf("sessionId" to slot.sessionId, "sourceGen" to gen))
                    }
                    true
                }
                MediaPlayer.MEDIA_INFO_BUFFERING_END -> {
                    enqueueMain {
                        if (!slot.isLiveGeneration(gen)) return@enqueueMain
                        emitEvent("onBufferingEnd", mapOf("sessionId" to slot.sessionId, "sourceGen" to gen))
                    }
                    true
                }
                else -> false
            }
        }
    }

    private fun applyRateIfNeeded(slot: PlayerSlot) {
        if (slot.appliedRate != slot.playbackRate && slot.backend.setPlaybackRate(slot.playbackRate)) {
            slot.appliedRate = slot.playbackRate
        }
    }

    private fun startPositionTicks(slot: PlayerSlot) {
        stopPositionTicks(slot)
        if (slot.released) return
        val gen = slot.sourceGen
        val tick = object : Runnable {
            override fun run() {
                if (detached || !slot.playing || !slot.isLiveGeneration(gen)) {
                    slot.positionTick = null
                    return
                }
                emitPositionSnapshot(slot)
                mainHandler.postDelayed(this, POSITION_TICK_MS)
            }
        }
        slot.positionTick = tick
        mainHandler.postDelayed(tick, POSITION_TICK_MS)
    }

    private fun stopPositionTicks(slot: PlayerSlot) {
        slot.positionTick?.let { mainHandler.removeCallbacks(it) }
        slot.positionTick = null
    }

    private fun emitPositionSnapshot(slot: PlayerSlot) {
        if (slot.released || !slot.activeSource) return
        emitEvent(
            "onPositionUpdate",
            mapOf(
                "sessionId" to slot.sessionId,
                "sourceGen" to slot.sourceGen,
                "positionMs" to slot.backend.currentPositionMs.coerceAtLeast(0L),
                "durationMs" to slot.backend.durationMs.coerceAtLeast(0L),
            ),
        )
    }

    private fun releaseSlot(sessionId: Int) {
        val removed = slots.remove(sessionId) ?: return
        removed.released = true
        removed.activeSource = false
        removed.playing = false
        removed.activeHolder = null
        stopPositionTicks(removed)
        removed.backend.release()
    }

    private fun syncDisplay(slot: PlayerSlot) {
        val nextHolder = latestActiveHolder(slot.sessionId)
        if (nextHolder !== slot.activeHolder) {
            slot.activeHolder = nextHolder
            slot.backend.setDisplay(nextHolder)
        }
    }

    private fun latestActiveHolder(sessionId: Int): SurfaceHolder? =
        viewsBySession[sessionId]?.lastOrNull { it.activeHolder != null }?.activeHolder

    private fun requireLiveSlot(call: MethodCall): PlayerSlot {
        val sid = call.argument<Number>("sessionId")?.toInt() ?: 0
        val slot = slots[sid]
        if (slot == null || slot.released) {
            throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "unknown video session $sid")
        }
        return slot
    }

    private fun emitEvent(method: String, args: Map<String, Any?>) {
        enqueueMain {
            if (!detached) {
                channel?.invokeMethod(method, args)
            }
        }
    }

    private fun enqueueMain(action: () -> Unit) {
        if (Looper.myLooper() === mainHandler.looper) {
            action()
        } else {
            mainHandler.post(action)
        }
    }

    companion object {
        const val CHANNEL_NAME: String = "io.github.nativeview.video/flutter"
        const val PLATFORM_VIEW_TYPE: String = "io.github.nativeview.video/platform_view"
        private const val POSITION_TICK_MS: Long = 200L
    }
}
