package dev.nve.camera.flutter

import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.camera.core.Preview
import dev.nve.camera.ActivityCameraDelegate
import dev.nve.camera.AndroidCameraHost
import dev.nve.camera.CameraEventObserver
import dev.nve.host.WireCodec
import dev.nve.hybrid.CameraInterruptionReason
import dev.nve.hybrid.CameraSessionConfig
import dev.nve.hybrid.CameraSessionState
import dev.nve.hybrid.CameraThermalState
import dev.nve.hybrid.CameraTorchMode
import dev.nve.hybrid.CameraWhiteBalanceMode
import dev.nve.hybrid.PhotoCaptureOptions
import dev.nve.hybrid.RecordingOptions
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.embedding.engine.plugins.activity.ActivityAware
import io.flutter.embedding.engine.plugins.activity.ActivityPluginBinding
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.view.TextureRegistry
import java.util.concurrent.Executor
import java.util.concurrent.atomic.AtomicLong

/**
 * Opt-in Android Flutter camera plugin delegating 100% of capture, discovery, permissions, and L4
 * controls to `packages/modules/camera/android/`'s [AndroidCameraHost] and exposing live frames via
 * `TextureRegistry.SurfaceProducer` (zero duplicate capture logic).
 */
class NveCameraFlutterPlugin : FlutterPlugin, ActivityAware, MethodChannel.MethodCallHandler {
    private var appContext: Context? = null
    private var textureRegistry: TextureRegistry? = null
    private var channel: MethodChannel? = null
    private var host: AndroidCameraHost? = null
    private val producers = LinkedHashMap<Int, TextureRegistry.SurfaceProducer>()
    private val nextRequestId = AtomicLong(1L)
    private val mainHandler = Handler(Looper.getMainLooper())
    private val mainExecutor = Executor { r ->
        if (Looper.myLooper() == Looper.getMainLooper()) r.run() else mainHandler.post(r)
    }

    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        val ctx = binding.applicationContext
        appContext = ctx
        textureRegistry = binding.textureRegistry
        val ch = MethodChannel(binding.binaryMessenger, CHANNEL_NAME)
        ch.setMethodCallHandler(this)
        channel = ch

        val camHost = AndroidCameraHost(ctx, mainExecutor = mainExecutor)
        camHost.events.observer = object : CameraEventObserver {
            override fun onDeviceListChanged() = invokeCallback("onDeviceListChanged", emptyMap())
            override fun onSessionStateChanged(targetToken: Long, sessionId: Int, state: CameraSessionState) {
                if (state == CameraSessionState.Closed) releaseProducer(sessionId)
                invokeCallback(
                    "onSessionStateChanged",
                    mapOf("surfaceId" to targetToken.toInt(), "sessionId" to sessionId, "state" to state.rawValue),
                )
            }
            override fun onInterrupted(targetToken: Long, sessionId: Int, reason: CameraInterruptionReason) =
                invokeCallback(
                    "onInterrupted",
                    mapOf("surfaceId" to targetToken.toInt(), "sessionId" to sessionId, "reason" to reason.rawValue),
                )
            override fun onThermalStateChanged(state: CameraThermalState) =
                invokeCallback("onThermalStateChanged", mapOf("state" to state.rawValue))
            override fun onRecordingProgress(targetToken: Long, sessionId: Int, durationMs: Long, bytesWritten: Long) =
                invokeCallback(
                    "onRecordingProgress",
                    mapOf(
                        "surfaceId" to targetToken.toInt(),
                        "sessionId" to sessionId,
                        "durationMs" to durationMs,
                        "bytesWritten" to bytesWritten,
                    ),
                )
            override fun onError(targetToken: Long, sessionId: Int, code: Int, message: String) =
                invokeCallback(
                    "onError",
                    mapOf("surfaceId" to targetToken.toInt(), "sessionId" to sessionId, "code" to code, "message" to message),
                )
        }
        host = camHost
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        channel?.setMethodCallHandler(null)
        channel = null
        synchronized(producers) {
            producers.values.forEach { runCatching { it.release() } }
            producers.clear()
        }
        host?.close()
        host = null
        textureRegistry = null
        appContext = null
    }

    override fun onAttachedToActivity(binding: ActivityPluginBinding) {
        val act = binding.activity as? ComponentActivity
        host?.attachActivityDelegate(act?.let { ActivityCameraDelegate(it) })
    }

    override fun onDetachedFromActivityForConfigChanges() {
        host?.attachActivityDelegate(null)
    }

    override fun onReattachedToActivityForConfigChanges(binding: ActivityPluginBinding) = onAttachedToActivity(binding)

    override fun onDetachedFromActivity() {
        host?.attachActivityDelegate(null)
    }

    private fun invokeCallback(method: String, args: Map<String, Any?>) {
        mainExecutor.execute { channel?.invokeMethod(method, args) }
    }

    private fun acquireProducer(sessionId: Int, width: Int, height: Int): Long? {
        val reg = textureRegistry ?: return null
        val h = host ?: return null
        val producer = synchronized(producers) {
            producers[sessionId] ?: reg.createSurfaceProducer().also { producers[sessionId] = it }
        }
        if (width > 0 && height > 0) {
            producer.setSize(width, height)
        }
        val surfaceProvider = Preview.SurfaceProvider { req ->
            val res = req.resolution
            producer.setSize(res.width, res.height)
            invokeCallback(
                "onTextureGeometryChanged",
                mapOf("sessionId" to sessionId, "width" to res.width, "height" to res.height),
            )
            req.provideSurface(producer.surface, mainExecutor) {}
        }
        h.setPreviewSurfaceProvider(sessionId, surfaceProvider)
        return producer.id()
    }

    private fun releaseProducer(sessionId: Int) {
        host?.setPreviewSurfaceProvider(sessionId, null)
        val removed = synchronized(producers) { producers.remove(sessionId) }
        removed?.release()
    }

    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        val h = host
        if (h == null) {
            result.error("UNAVAILABLE", "camera host not attached", null)
            return
        }
        try {
            when (call.method) {
                "refreshState" -> handleRefreshState(h, result)
                "acquireTexture" -> {
                    val sid = call.argument<Int>("sessionId") ?: 0
                    val w = call.argument<Int>("width") ?: 0
                    val ht = call.argument<Int>("height") ?: 0
                    val texId = acquireProducer(sid, w, ht)
                    result.success(if (texId != null) mapOf("textureId" to texId, "width" to w, "height" to ht) else null)
                }
                "releaseTexture" -> {
                    releaseProducer(call.argument<Int>("sessionId") ?: 0)
                    result.success(null)
                }
                "requestPermission" -> {
                    val surf = (call.argument<Int>("surfaceId") ?: 0).toLong()
                    val audio = call.argument<Boolean>("includeAudio") ?: false
                    h.requestPermission(surf, nextRequestId.getAndIncrement(), audio) { st, state ->
                        if (st < 0 || state == null) result.error("PERM", "status=$st", null)
                        else result.success(state.rawValue)
                    }
                }
                "openSession" -> {
                    val surf = (call.argument<Int>("surfaceId") ?: 0).toLong()
                    val cfgBytes = call.argument<ByteArray>("configWire") ?: ByteArray(0)
                    val cfg = CameraSessionConfig.decodeWire(WireCodec.Reader(cfgBytes))
                    h.openSession(surf, nextRequestId.getAndIncrement(), cfg) { st, sid ->
                        if (st < 0 || sid == null) {
                            result.success(mapOf("status" to st))
                        } else {
                            val texId = acquireProducer(sid, 0, 0)
                            result.success(mapOf("status" to st, "sessionId" to sid, "textureId" to texId))
                        }
                    }
                }
                "configureSession" -> {
                    val surf = (call.argument<Int>("surfaceId") ?: 0).toLong()
                    val sid = call.argument<Int>("sessionId") ?: 0
                    val cfgBytes = call.argument<ByteArray>("configWire") ?: ByteArray(0)
                    val cfg = CameraSessionConfig.decodeWire(WireCodec.Reader(cfgBytes))
                    h.configureSession(surf, nextRequestId.getAndIncrement(), sid, cfg) { st ->
                        if (st < 0) result.error("CFG", "status=$st", null) else result.success(null)
                    }
                }
                "setActive" -> {
                    h.setActive(0L, call.argument<Int>("sessionId") ?: 0, call.argument<Boolean>("active") ?: false)
                    result.success(null)
                }
                "closeSession" -> {
                    val sid = call.argument<Int>("sessionId") ?: 0
                    releaseProducer(sid)
                    h.closeSession(0L, sid)
                    result.success(null)
                }
                "setZoom" -> {
                    h.setZoom(0L, call.argument<Int>("sessionId") ?: 0, (call.argument<Double>("zoom") ?: 1.0).toFloat())
                    result.success(null)
                }
                "setTorch" -> {
                    h.setTorch(0L, call.argument<Int>("sessionId") ?: 0, CameraTorchMode.fromRaw(call.argument<Int>("mode") ?: 0))
                    result.success(null)
                }
                "focusPoint" -> {
                    h.focusPoint(
                        0L,
                        call.argument<Int>("sessionId") ?: 0,
                        (call.argument<Double>("x") ?: 0.5).toFloat(),
                        (call.argument<Double>("y") ?: 0.5).toFloat(),
                    )
                    result.success(null)
                }
                "setExposureBias" -> {
                    h.setExposureBias(0L, call.argument<Int>("sessionId") ?: 0, (call.argument<Double>("ev") ?: 0.0).toFloat())
                    result.success(null)
                }
                "rampZoom" -> {
                    h.rampZoom(
                        0L,
                        call.argument<Int>("sessionId") ?: 0,
                        (call.argument<Double>("zoom") ?: 1.0).toFloat(),
                        (call.argument<Double>("rate") ?: 1.0).toFloat(),
                    )
                    result.success(null)
                }
                "cancelZoomRamp" -> {
                    h.cancelZoomRamp(0L, call.argument<Int>("sessionId") ?: 0)
                    result.success(null)
                }
                "setManualExposure" -> {
                    h.setManualExposure(
                        0L,
                        call.argument<Int>("sessionId") ?: 0,
                        (call.argument<Double>("iso") ?: 100.0).toFloat(),
                        (call.argument<Number>("durationNs")?.toLong() ?: 0L),
                    )
                    result.success(null)
                }
                "setWhiteBalance" -> {
                    h.setWhiteBalance(
                        0L,
                        call.argument<Int>("sessionId") ?: 0,
                        CameraWhiteBalanceMode.fromRaw(call.argument<Int>("mode") ?: 0),
                        (call.argument<Double>("temperatureK") ?: 5500.0).toFloat(),
                        (call.argument<Double>("tint") ?: 0.0).toFloat(),
                    )
                    result.success(null)
                }
                "set3aLock" -> {
                    h.set3aLock(
                        0L,
                        call.argument<Int>("sessionId") ?: 0,
                        call.argument<Boolean>("lockAf") ?: false,
                        call.argument<Boolean>("lockAe") ?: false,
                        call.argument<Boolean>("lockAwb") ?: false,
                    )
                    result.success(null)
                }
                "takePhoto" -> {
                    val sid = call.argument<Int>("sessionId") ?: 0
                    val opts = PhotoCaptureOptions.decodeWire(WireCodec.Reader(call.argument<ByteArray>("optsWire") ?: ByteArray(0)))
                    h.takePhoto(0L, nextRequestId.getAndIncrement(), sid, opts) { st, photo ->
                        if (st < 0 || photo == null) result.error("PHOTO", "status=$st", null)
                        else {
                            val w = WireCodec.Writer()
                            photo.encodeWire(w)
                            result.success(w.toByteArray())
                        }
                    }
                }
                "startRecording" -> {
                    val sid = call.argument<Int>("sessionId") ?: 0
                    val opts = RecordingOptions.decodeWire(WireCodec.Reader(call.argument<ByteArray>("optsWire") ?: ByteArray(0)))
                    h.startRecording(0L, nextRequestId.getAndIncrement(), sid, opts) { st ->
                        if (st < 0) result.error("REC", "status=$st", null) else result.success(null)
                    }
                }
                "pauseRecording" -> {
                    h.pauseRecording(0L, call.argument<Int>("sessionId") ?: 0)
                    result.success(null)
                }
                "resumeRecording" -> {
                    h.resumeRecording(0L, call.argument<Int>("sessionId") ?: 0)
                    result.success(null)
                }
                "stopRecording" -> {
                    val sid = call.argument<Int>("sessionId") ?: 0
                    h.stopRecording(0L, nextRequestId.getAndIncrement(), sid) { st, video ->
                        if (st < 0 || video == null) result.error("REC", "status=$st", null)
                        else {
                            val w = WireCodec.Writer()
                            video.encodeWire(w)
                            result.success(w.toByteArray())
                        }
                    }
                }
                "onSurfaceTeardown" -> {
                    h.onSurfaceTeardown((call.argument<Int>("surfaceId") ?: 0).toLong())
                    result.success(null)
                }
                "cancel" -> {
                    h.cancel(0L, call.argument<Number>("requestId")?.toLong() ?: 0L)
                    result.success(null)
                }
                else -> result.notImplemented()
            }
        } catch (e: WireCodec.DirectException) {
            result.error("NVE_${e.statusCode()}", e.message, null)
        } catch (t: Throwable) {
            result.error("INTERNAL", t.message, null)
        }
    }

    private fun handleRefreshState(h: AndroidCameraHost, result: MethodChannel.Result) {
        val capW = WireCodec.Writer()
        h.capabilities(0L).encodeWire(capW)
        val devices = h.listDevices(0L)
        val devW = WireCodec.Writer()
        devW.putU32(devices.size)
        for (d in devices) d.encodeWire(devW)
        val formatsMap = HashMap<String, ByteArray>(devices.size)
        for (d in devices) {
            val fmts = runCatching { h.listFormats(0L, d.id) }.getOrDefault(emptyList())
            val fw = WireCodec.Writer()
            fw.putU32(fmts.size)
            for (f in fmts) f.encodeWire(fw)
            formatsMap[d.id] = fw.toByteArray()
        }
        result.success(
            mapOf(
                "capabilities" to capW.toByteArray(),
                "cameraPermission" to h.checkPermission(0L, false).rawValue,
                "audioPermission" to h.checkPermission(0L, true).rawValue,
                "devices" to devW.toByteArray(),
                "formats" to formatsMap,
            ),
        )
    }

    companion object {
        const val CHANNEL_NAME = "dev.nve.camera/flutter"
    }
}
