package io.github.nativeview.camera.flutter

import android.content.Context
import android.content.pm.PackageManager
import android.os.Handler
import android.os.Looper
import androidx.camera.core.Preview
import androidx.core.app.ActivityCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import io.github.nativeview.camera.AndroidCameraHost
import io.github.nativeview.camera.CameraActivityDelegate
import io.github.nativeview.camera.CameraEventObserver
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.CameraInterruptionReason
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraSessionState
import io.github.nativeview.hybrid.CameraThermalState
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.PhotoCaptureOptions
import io.github.nativeview.hybrid.RecordingOptions
import io.github.nativeview.hybrid.SnapshotOptions
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.embedding.engine.plugins.activity.ActivityAware
import io.flutter.embedding.engine.plugins.activity.ActivityPluginBinding
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.plugin.common.PluginRegistry
import io.flutter.view.TextureRegistry
import java.util.concurrent.Executor
import java.util.concurrent.atomic.AtomicLong

/**
 * Flutter-compatible [CameraActivityDelegate] working with standard `FlutterActivity` (which
 * extends `android.app.Activity`, NOT `ComponentActivity`), using `ActivityCompat.requestPermissions`
 * + `ActivityPluginBinding.addRequestPermissionsResultListener` and a managed [LifecycleOwner].
 */
private class FlutterActivityCameraDelegate(
    private val binding: ActivityPluginBinding,
    private val mainExecutor: Executor,
) : CameraActivityDelegate, PluginRegistry.RequestPermissionsResultListener, LifecycleOwner {

    private val ownedRegistry: LifecycleRegistry? =
        if (binding.activity is LifecycleOwner) null else LifecycleRegistry(this)

    @Volatile
    private var pendingCallback: ((Map<String, Boolean>) -> Unit)? = null

    override val lifecycle: Lifecycle
        get() = (binding.activity as? LifecycleOwner)?.lifecycle ?: ownedRegistry!!

    override val lifecycleOwner: LifecycleOwner
        get() = (binding.activity as? LifecycleOwner) ?: this

    init {
        binding.addRequestPermissionsResultListener(this)
        ownedRegistry?.let { reg ->
            mainExecutor.execute { reg.currentState = Lifecycle.State.RESUMED }
        }
    }

    override fun requestPermissions(permissions: Array<String>, onResult: (Map<String, Boolean>) -> Unit) {
        pendingCallback = onResult
        mainExecutor.execute {
            ActivityCompat.requestPermissions(binding.activity, permissions, PERMISSION_REQUEST_CODE)
        }
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ): Boolean {
        if (requestCode != PERMISSION_REQUEST_CODE) return false
        val cb = pendingCallback ?: return false
        pendingCallback = null
        val map = LinkedHashMap<String, Boolean>(permissions.size)
        for (i in permissions.indices) {
            map[permissions[i]] = i < grantResults.size && grantResults[i] == PackageManager.PERMISSION_GRANTED
        }
        cb(map)
        return true
    }

    override fun clearCallbacks() {
        pendingCallback = null
    }

    fun detach() {
        clearCallbacks()
        binding.removeRequestPermissionsResultListener(this)
        ownedRegistry?.let { reg ->
            mainExecutor.execute {
                if (reg.currentState != Lifecycle.State.DESTROYED) {
                    reg.currentState = Lifecycle.State.DESTROYED
                }
            }
        }
    }

    companion object {
        private const val PERMISSION_REQUEST_CODE = 0x4E56
    }
}

/**
 * Opt-in Android Flutter camera plugin delegating 100% of capture, discovery, permissions, and L4
 * controls to `packages/modules/camera/android/`'s [AndroidCameraHost] and exposing live frames via
 * `TextureRegistry.SurfaceProducer` (zero duplicate capture logic).
 */
class NvCameraFlutterPlugin : FlutterPlugin, ActivityAware, MethodChannel.MethodCallHandler {

    private data class ProducerSlot(
        val producer: TextureRegistry.SurfaceProducer,
        val surfaceProvider: Preview.SurfaceProvider,
        @Volatile var released: Boolean = false,
    )

    private var appContext: Context? = null
    private var textureRegistry: TextureRegistry? = null
    private var channel: MethodChannel? = null
    private var host: AndroidCameraHost? = null
    private var activityDelegate: FlutterActivityCameraDelegate? = null
    private val producers = LinkedHashMap<Int, ProducerSlot>()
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
                    surfaceArgs(targetToken) + mapOf("sessionId" to sessionId, "state" to state.rawValue),
                )
            }
            override fun onInterrupted(targetToken: Long, sessionId: Int, reason: CameraInterruptionReason) =
                invokeCallback(
                    "onInterrupted",
                    surfaceArgs(targetToken) + mapOf("sessionId" to sessionId, "reason" to reason.rawValue),
                )
            override fun onThermalStateChanged(state: CameraThermalState) =
                invokeCallback("onThermalStateChanged", mapOf("state" to state.rawValue))
            override fun onRecordingProgress(targetToken: Long, sessionId: Int, durationMs: Long, bytesWritten: Long) =
                invokeCallback(
                    "onRecordingProgress",
                    surfaceArgs(targetToken) + mapOf(
                        "sessionId" to sessionId,
                        "durationMs" to durationMs,
                        "bytesWritten" to bytesWritten,
                    ),
                )
            override fun onError(targetToken: Long, sessionId: Int, code: Int, message: String) =
                invokeCallback(
                    "onError",
                    surfaceArgs(targetToken) + mapOf("sessionId" to sessionId, "code" to code, "message" to message),
                )
            override fun onBarcodeDetected(targetToken: Long, barcode: io.github.nativeview.hybrid.BarcodeDetected) =
                invokeCallback(
                    "onBarcodeDetected",
                    surfaceArgs(targetToken) + mapOf(
                        "sessionId" to barcode.sessionId,
                        "format" to barcode.format.rawValue,
                        "value" to barcode.value,
                        "x" to barcode.x.toDouble(),
                        "y" to barcode.y.toDouble(),
                        "width" to barcode.width.toDouble(),
                        "height" to barcode.height.toDouble(),
                    ),
                )
        }
        host = camHost
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        channel?.setMethodCallHandler(null)
        channel = null
        detachActivityDelegate()
        val liveIds = synchronized(producers) { producers.keys.toList() }
        for (sid in liveIds) releaseProducer(sid)
        host?.close()
        host = null
        textureRegistry = null
        appContext = null
    }

    override fun onAttachedToActivity(binding: ActivityPluginBinding) {
        detachActivityDelegate()
        val del = FlutterActivityCameraDelegate(binding, mainExecutor)
        activityDelegate = del
        host?.attachActivityDelegate(del)
    }

    override fun onDetachedFromActivityForConfigChanges() = detachActivityDelegate()

    override fun onReattachedToActivityForConfigChanges(binding: ActivityPluginBinding) = onAttachedToActivity(binding)

    override fun onDetachedFromActivity() = detachActivityDelegate()

    private fun detachActivityDelegate() {
        val prev = activityDelegate
        activityDelegate = null
        host?.attachActivityDelegate(null)
        prev?.detach()
    }

    private fun invokeCallback(method: String, args: Map<String, Any?>) {
        mainExecutor.execute { channel?.invokeMethod(method, args) }
    }

    private fun replySuccess(result: MethodChannel.Result, value: Any?) {
        mainExecutor.execute { result.success(value) }
    }

    private fun replyError(result: MethodChannel.Result, status: Int, message: String?) {
        mainExecutor.execute { result.error("NV_$status", message ?: "status=$status", null) }
    }

    private fun packSurfaceToken(call: MethodCall): Long {
        val sid = (call.argument<Number>("surfaceId")?.toLong() ?: 0L) and 0xFFFF_FFFFL
        val gen = (call.argument<Number>("reloadGen")?.toLong() ?: 0L) and 0xFFFF_FFFFL
        return (gen shl 32) or sid
    }

    private fun resolveRequestId(call: MethodCall): Long {
        val caller = call.argument<Number>("requestId")?.toLong() ?: 0L
        return if (caller != 0L) caller else nextRequestId.getAndIncrement()
    }

    private fun effectiveOrientationDeg(sessionId: Int, producer: TextureRegistry.SurfaceProducer?): Int {
        val autoRotated = producer != null && runCatching { producer.handlesCropAndRotation() }.getOrDefault(false)
        return if (autoRotated) 0 else (host?.deviceOf(sessionId)?.sensorOrientationDeg ?: 0)
    }

    private fun surfaceArgs(token: Long): Map<String, Any> = mapOf(
        "surfaceId" to (token and 0xFFFF_FFFFL).toInt(),
        "reloadGen" to ((token ushr 32) and 0xFFFF_FFFFL).toInt(),
    )

    private fun acquireProducer(sessionId: Int, width: Int, height: Int): Long? {
        val reg = textureRegistry ?: return null
        val h = host ?: return null
        synchronized(producers) {
            producers[sessionId]?.takeIf { !it.released }?.let { return it.producer.id() }
        }
        val producer = reg.createSurfaceProducer()
        if (width > 0 && height > 0) {
            producer.setSize(width, height)
        }
        lateinit var slot: ProducerSlot
        val surfaceProvider = Preview.SurfaceProvider { req ->
            if (slot.released) {
                req.willNotProvideSurface()
                return@SurfaceProvider
            }
            val res = req.resolution
            producer.setSize(res.width, res.height)
            val dev = h.deviceOf(sessionId)
            val isFront = dev?.position == CameraPosition.Front
            val orientationDeg = effectiveOrientationDeg(sessionId, producer)
            invokeCallback(
                "onTextureGeometryChanged",
                mapOf(
                    "sessionId" to sessionId,
                    "width" to res.width,
                    "height" to res.height,
                    "orientationDeg" to orientationDeg,
                    "isMirrored" to isFront,
                ),
            )
            req.provideSurface(producer.surface, mainExecutor) {}
        }
        slot = ProducerSlot(producer, surfaceProvider)
        producer.setCallback(
            object : TextureRegistry.SurfaceProducer.Callback {
                override fun onSurfaceAvailable() {
                    if (!slot.released) {
                        host?.setPreviewSurfaceProvider(sessionId, slot.surfaceProvider)
                    }
                }

                override fun onSurfaceCleanup() {
                    host?.setPreviewSurfaceProvider(sessionId, null)
                }
            },
        )
        synchronized(producers) { producers[sessionId] = slot }
        h.setPreviewSurfaceProvider(sessionId, surfaceProvider)
        return producer.id()
    }

    private fun releaseProducer(sessionId: Int) {
        mainExecutor.execute {
            val removed = synchronized(producers) { producers.remove(sessionId) } ?: return@execute
            removed.released = true
            removed.producer.setCallback(null)
            // Detach CameraX Preview synchronously on main thread BEFORE releasing SurfaceProducer.
            host?.setPreviewSurfaceProvider(sessionId, null)
            runCatching { removed.producer.release() }
        }
    }

    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        val h = host
        if (h == null) {
            replyError(result, WireCodec.ModStatus.NULL_HANDLE.code, "camera host not attached")
            return
        }
        val tok = packSurfaceToken(call)
        try {
            when (call.method) {
                "refreshState" -> handleRefreshState(h, tok, result)
                "acquireTexture" -> {
                    val sid = call.argument<Int>("sessionId") ?: 0
                    val w = call.argument<Int>("width") ?: 0
                    val ht = call.argument<Int>("height") ?: 0
                    val texId = acquireProducer(sid, w, ht)
                    val dev = h.deviceOf(sid)
                    val prod = synchronized(producers) { producers[sid]?.producer }
                    replySuccess(
                        result,
                        if (texId != null) {
                            mapOf(
                                "textureId" to texId,
                                "width" to w,
                                "height" to ht,
                                "orientationDeg" to effectiveOrientationDeg(sid, prod),
                                "isMirrored" to (dev?.position == CameraPosition.Front),
                            )
                        } else {
                            null
                        },
                    )
                }
                "releaseTexture" -> {
                    releaseProducer(call.argument<Int>("sessionId") ?: 0)
                    replySuccess(result, null)
                }
                "requestPermission" -> {
                    val audio = call.argument<Boolean>("includeAudio") ?: false
                    h.requestPermission(tok, resolveRequestId(call), audio) { st, state ->
                        if (st < 0 || state == null) replyError(result, st, "requestPermission failed")
                        else replySuccess(result, state.rawValue)
                    }
                }
                "openSession" -> {
                    val cfgBytes = call.argument<ByteArray>("configWire") ?: ByteArray(0)
                    val cfg = CameraSessionConfig.decodeWire(WireCodec.Reader(cfgBytes))
                    h.openSession(tok, resolveRequestId(call), cfg) { st, sid ->
                        if (st < 0 || sid == null) {
                            replyError(result, st, "openSession failed")
                        } else {
                            mainExecutor.execute {
                                val texId = acquireProducer(sid, 0, 0)
                                val dev = h.deviceOf(sid)
                                val prod = synchronized(producers) { producers[sid]?.producer }
                                result.success(
                                    mapOf(
                                        "status" to st,
                                        "sessionId" to sid,
                                        "textureId" to texId,
                                        "orientationDeg" to effectiveOrientationDeg(sid, prod),
                                        "isMirrored" to (dev?.position == CameraPosition.Front),
                                    ),
                                )
                            }
                        }
                    }
                }
                "configureSession" -> {
                    val sid = call.argument<Int>("sessionId") ?: 0
                    val cfgBytes = call.argument<ByteArray>("configWire") ?: ByteArray(0)
                    val cfg = CameraSessionConfig.decodeWire(WireCodec.Reader(cfgBytes))
                    h.configureSession(tok, resolveRequestId(call), sid, cfg) { st ->
                        if (st < 0) replyError(result, st, "configureSession failed") else replySuccess(result, null)
                    }
                }
                "setActive" -> {
                    h.setActive(tok, call.argument<Int>("sessionId") ?: 0, call.argument<Boolean>("active") ?: false)
                    replySuccess(result, null)
                }
                "closeSession" -> {
                    val sid = call.argument<Int>("sessionId") ?: 0
                    h.closeSession(tok, sid)
                    releaseProducer(sid)
                    replySuccess(result, null)
                }
                "setZoom" -> {
                    h.setZoom(tok, call.argument<Int>("sessionId") ?: 0, (call.argument<Double>("zoom") ?: 1.0).toFloat())
                    replySuccess(result, null)
                }
                "setTorch" -> {
                    h.setTorch(tok, call.argument<Int>("sessionId") ?: 0, CameraTorchMode.fromRaw(call.argument<Int>("mode") ?: 0))
                    replySuccess(result, null)
                }
                "focusPoint" -> {
                    h.focusPoint(
                        tok,
                        call.argument<Int>("sessionId") ?: 0,
                        (call.argument<Double>("x") ?: 0.5).toFloat(),
                        (call.argument<Double>("y") ?: 0.5).toFloat(),
                    )
                    replySuccess(result, null)
                }
                "setExposureBias" -> {
                    h.setExposureBias(tok, call.argument<Int>("sessionId") ?: 0, (call.argument<Double>("ev") ?: 0.0).toFloat())
                    replySuccess(result, null)
                }
                "rampZoom" -> {
                    h.rampZoom(
                        tok,
                        call.argument<Int>("sessionId") ?: 0,
                        (call.argument<Double>("zoom") ?: 1.0).toFloat(),
                        (call.argument<Double>("rate") ?: 1.0).toFloat(),
                    )
                    replySuccess(result, null)
                }
                "cancelZoomRamp" -> {
                    h.cancelZoomRamp(tok, call.argument<Int>("sessionId") ?: 0)
                    replySuccess(result, null)
                }
                "setManualExposure" -> {
                    h.setManualExposure(
                        tok,
                        call.argument<Int>("sessionId") ?: 0,
                        (call.argument<Double>("iso") ?: 100.0).toFloat(),
                        call.argument<Number>("durationNs")?.toLong() ?: 0L,
                    )
                    replySuccess(result, null)
                }
                "setWhiteBalance" -> {
                    h.setWhiteBalance(
                        tok,
                        call.argument<Int>("sessionId") ?: 0,
                        CameraWhiteBalanceMode.fromRaw(call.argument<Int>("mode") ?: 0),
                        (call.argument<Double>("temperatureK") ?: 5500.0).toFloat(),
                        (call.argument<Double>("tint") ?: 0.0).toFloat(),
                    )
                    replySuccess(result, null)
                }
                "set3aLock" -> {
                    h.set3aLock(
                        tok,
                        call.argument<Int>("sessionId") ?: 0,
                        call.argument<Boolean>("lockAf") ?: false,
                        call.argument<Boolean>("lockAe") ?: false,
                        call.argument<Boolean>("lockAwb") ?: false,
                    )
                    replySuccess(result, null)
                }
                "takePhoto" -> {
                    val sid = call.argument<Int>("sessionId") ?: 0
                    val opts = PhotoCaptureOptions.decodeWire(WireCodec.Reader(call.argument<ByteArray>("optsWire") ?: ByteArray(0)))
                    h.takePhoto(tok, resolveRequestId(call), sid, opts) { st, photo ->
                        if (st < 0 || photo == null) {
                            replyError(result, st, "takePhoto failed")
                        } else {
                            val w = WireCodec.Writer()
                            photo.encodeWire(w)
                            replySuccess(result, w.toByteArray())
                        }
                    }
                }
                "takeSnapshot" -> {
                    val sid = call.argument<Int>("sessionId") ?: 0
                    val opts = SnapshotOptions.decodeWire(WireCodec.Reader(call.argument<ByteArray>("optsWire") ?: ByteArray(0)))
                    h.takeSnapshot(tok, resolveRequestId(call), sid, opts) { st, photo ->
                        if (st < 0 || photo == null) {
                            replyError(result, st, "takeSnapshot failed")
                        } else {
                            val w = WireCodec.Writer()
                            photo.encodeWire(w)
                            replySuccess(result, w.toByteArray())
                        }
                    }
                }
                "startRecording" -> {
                    val sid = call.argument<Int>("sessionId") ?: 0
                    val opts = RecordingOptions.decodeWire(WireCodec.Reader(call.argument<ByteArray>("optsWire") ?: ByteArray(0)))
                    h.startRecording(tok, resolveRequestId(call), sid, opts) { st ->
                        if (st < 0) replyError(result, st, "startRecording failed") else replySuccess(result, null)
                    }
                }
                "pauseRecording" -> {
                    h.pauseRecording(tok, call.argument<Int>("sessionId") ?: 0)
                    replySuccess(result, null)
                }
                "resumeRecording" -> {
                    h.resumeRecording(tok, call.argument<Int>("sessionId") ?: 0)
                    replySuccess(result, null)
                }
                "stopRecording" -> {
                    val sid = call.argument<Int>("sessionId") ?: 0
                    h.stopRecording(tok, resolveRequestId(call), sid) { st, video ->
                        if (st < 0 || video == null) {
                            replyError(result, st, "stopRecording failed")
                        } else {
                            val w = WireCodec.Writer()
                            video.encodeWire(w)
                            replySuccess(result, w.toByteArray())
                        }
                    }
                }
                "onSurfaceTeardown" -> {
                    h.onSurfaceTeardown(tok)
                    replySuccess(result, null)
                }
                "cancel" -> {
                    h.cancel(tok, call.argument<Number>("requestId")?.toLong() ?: 0L)
                    replySuccess(result, null)
                }
                else -> mainExecutor.execute { result.notImplemented() }
            }
        } catch (e: DirectException) {
            replyError(result, e.statusCode(), e.message)
        } catch (t: Throwable) {
            replyError(result, WireCodec.ModStatus.INTERNAL_ERROR.code, t.message)
        }
    }

    private fun handleRefreshState(h: AndroidCameraHost, tok: Long, result: MethodChannel.Result) {
        val capW = WireCodec.Writer()
        h.capabilities(tok).encodeWire(capW)
        val devices = h.listDevices(tok)
        val devW = WireCodec.Writer()
        devW.putU32(devices.size)
        for (d in devices) d.encodeWire(devW)
        val formatsMap = HashMap<String, ByteArray>(devices.size)
        for (d in devices) {
            val fmts = runCatching { h.listFormats(tok, d.id) }.getOrDefault(emptyList())
            val fw = WireCodec.Writer()
            fw.putU32(fmts.size)
            for (f in fmts) f.encodeWire(fw)
            formatsMap[d.id] = fw.toByteArray()
        }
        replySuccess(
            result,
            mapOf(
                "capabilities" to capW.toByteArray(),
                "cameraPermission" to h.checkPermission(tok, false).rawValue,
                "audioPermission" to h.checkPermission(tok, true).rawValue,
                "devices" to devW.toByteArray(),
                "formats" to formatsMap,
            ),
        )
    }

    companion object {
        const val CHANNEL_NAME = "io.github.nativeview.camera/flutter"
    }
}
