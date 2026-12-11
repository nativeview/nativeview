package io.github.nativeview.camera

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.hardware.camera2.CameraManager
import android.os.Handler
import android.os.Looper
import androidx.camera.core.Preview
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.*
import java.io.File
import java.util.concurrent.Executor
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.abs

/**
 * Full L4 Android CameraX 1.5.3 Direct-FFI camera host (`interface_id = 0x0019`, `surface_scoped = true`).
 *
 * Uses a swappable [CameraActivityDelegate] so process-wide registration never leaks an Activity,
 * and supports CameraX 1.5.3 preview binding for Compose (`CameraXViewfinder`), Android View
 * (`PreviewView`), and Flutter `TextureRegistry.SurfaceProducer` with zero duplicate capture logic.
 */
class AndroidCameraHost(
    context: Context,
    activityDelegate: CameraActivityDelegate? = null,
    private val discovery: CameraDiscoveryBackend = Camera2DiscoveryBackend(context),
    private val pipelineFactory: CameraSessionPipelineFactory = CameraXSessionPipeline.DEFAULT_FACTORY,
    private val diskSpaceProvider: CameraDiskSpaceProvider = StatFsDiskSpaceProvider,
    private val mainExecutor: Executor = defaultCameraMainExecutor(),
    rampScheduler: ScheduledExecutorService? = null,
    private val permissionChecker: (String) -> Int = { perm ->
        ContextCompat.checkSelfPermission(context.applicationContext ?: context, perm)
    },
    private val rampTickMs: Long = 16L,
    private val barcodeDecoder: CameraBarcodeDecoder = NativeBarcodeDecoder,
) : HybridCameraHost, AutoCloseable {

    private val ownsRampScheduler: Boolean = rampScheduler == null
    private val rampScheduler: ScheduledExecutorService = rampScheduler ?: defaultCameraRampScheduler()
    private val appContext: Context = context.applicationContext ?: context
    private val lock = Any()
    private val sessions = LinkedHashMap<Int, ManagedCameraSession>()
    private val pendingSurfaceProviders = HashMap<Int, Pair<Preview.SurfaceProvider, PreviewView?>>()
    private val pendingFrameCallbacks = HashMap<Int, CameraFrameCallback>()
    private val activePermissionCancels = HashMap<Long, PendingCameraPermission>()
    private var delegate: CameraActivityDelegate? = activityDelegate
    private var nextSessionId: Int = 1
    private var closed: Boolean = false
    private var availabilityRegistered: Boolean = false

    val events = CameraEventDispatcher()

    private val availabilityCallback = object : CameraManager.AvailabilityCallback() {
        override fun onCameraAvailable(cameraId: String) = events.emitDeviceListChanged()
        override fun onCameraUnavailable(cameraId: String) = events.emitDeviceListChanged()
    }

    init {
        val manager = appContext.getSystemService(Context.CAMERA_SERVICE) as? CameraManager
        if (manager != null) {
            availabilityRegistered = runCatching {
                manager.registerAvailabilityCallback(availabilityCallback, Handler(Looper.getMainLooper()))
                true
            }.getOrDefault(false)
        }
    }

    /** Swaps the active Activity/Lifecycle/Permission delegate across configuration changes. */
    fun attachActivityDelegate(newDelegate: CameraActivityDelegate?) {
        val prev: CameraActivityDelegate?
        val toCancel: List<() -> Unit>
        synchronized(lock) {
            if (delegate === newDelegate) return
            prev = delegate
            delegate = newDelegate
            toCancel = if (prev != null) {
                activePermissionCancels.values.map { it.cancel }.also { activePermissionCancels.clear() }
            } else {
                emptyList()
            }
        }
        prev?.clearCallbacks()
        for (cb in toCancel) cb()
    }

    fun attachEventSink(fnPtr: Long, ctxPtr: Long = 0L) = events.attachSink(fnPtr, ctxPtr)
    fun detachEventSink() = events.detachSink()

    /** Attaches or detaches a `Preview.SurfaceProvider` (PreviewView, CameraXViewfinder, or Flutter SurfaceProducer). */
    fun setPreviewSurfaceProvider(sessionId: Int, provider: Preview.SurfaceProvider?, previewView: PreviewView? = null) {
        val sess = synchronized(lock) {
            if (provider != null) pendingSurfaceProviders[sessionId] = provider to previewView else pendingSurfaceProviders.remove(sessionId)
            sessions[sessionId]?.also { it.surfaceProvider = provider; it.previewView = previewView }
        }
        sess?.pipeline?.setPreviewView(previewView)
        sess?.pipeline?.setSurfaceProvider(provider)
    }

    /** Attaches or detaches a backpressure-bounded frame callback (`ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST`). */
    fun setFrameCallback(sessionId: Int, callback: CameraFrameCallback?) {
        val (sess, effCb) = synchronized(lock) {
            if (callback != null) pendingFrameCallbacks[sessionId] = callback else pendingFrameCallbacks.remove(sessionId)
            val s = sessions[sessionId]?.also { it.frameCallback = callback }
            s to s?.let { BarcodeSessionScanner.composeFrameCallback(it, events) }
        }
        sess?.pipeline?.setFrameCallback(effCb)
    }

    fun notifyInterruption(sessionId: Int, reason: CameraInterruptionReason) {
        val target = synchronized(lock) {
            val sess = sessions[sessionId] ?: return
            sess.state = CameraSessionState.Interrupted
            sess.ownerSurfaceToken
        }
        events.emitInterrupted(target, sessionId, reason)
        events.emitSessionStateChanged(target, sessionId, CameraSessionState.Interrupted)
    }

    fun notifyThermalState(state: CameraThermalState) = events.emitThermalStateChanged(state)
    fun currentZoomOf(sessionId: Int): Float? = synchronized(lock) { sessions[sessionId]?.currentZoom }
    fun deviceOf(sessionId: Int): CameraDeviceInfo? = synchronized(lock) { sessions[sessionId]?.device }
    fun sessionCount(): Int = synchronized(lock) { sessions.size }

    override fun capabilities(surfaceToken: Long): CameraCapabilities = discovery.capabilities()

    override fun checkPermission(surfaceToken: Long, includeAudio: Boolean): CameraPermissionState {
        if (permissionChecker(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            return CameraPermissionState.Denied
        }
        if (includeAudio && permissionChecker(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            return CameraPermissionState.Denied
        }
        return CameraPermissionState.Granted
    }

    override fun requestPermission(
        surfaceToken: Long,
        requestId: Long,
        includeAudio: Boolean,
        onDone: (Int, CameraPermissionState?) -> Unit,
    ) {
        if (checkPermission(surfaceToken, includeAudio) == CameraPermissionState.Granted) {
            onDone(WireCodec.ModStatus.OK.code, CameraPermissionState.Granted)
            return
        }
        val activeDelegate: CameraActivityDelegate?
        val superseded: List<() -> Unit>
        synchronized(lock) {
            activeDelegate = delegate
            superseded = if (activeDelegate == null) {
                emptyList()
            } else {
                activePermissionCancels.values.map { it.cancel }.also {
                    activePermissionCancels.clear()
                    activePermissionCancels[requestId] = PendingCameraPermission(surfaceToken) {
                        onDone(WireCodec.ModStatus.CANCELLED.code, null)
                    }
                }
            }
        }
        if (activeDelegate == null) {
            onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
            return
        }
        for (cb in superseded) cb()

        val perms = if (includeAudio) {
            arrayOf(Manifest.permission.CAMERA, Manifest.permission.RECORD_AUDIO)
        } else {
            arrayOf(Manifest.permission.CAMERA)
        }
        mainExecutor.execute {
            val finish: (Int, CameraPermissionState?) -> Unit = { status, state ->
                if (synchronized(lock) { activePermissionCancels.remove(requestId) != null }) {
                    onDone(status, state)
                }
            }
            try {
                activeDelegate.requestPermissions(perms) { results ->
                    val camOk = results[Manifest.permission.CAMERA] == true ||
                        permissionChecker(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
                    val micOk = !includeAudio || results[Manifest.permission.RECORD_AUDIO] == true ||
                        permissionChecker(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
                    finish(WireCodec.ModStatus.OK.code, if (camOk && micOk) CameraPermissionState.Granted else CameraPermissionState.Denied)
                }
            } catch (_: Throwable) {
                finish(WireCodec.ModStatus.IO_ERROR.code, null)
            }
        }
    }

    override fun listDevices(surfaceToken: Long): List<CameraDeviceInfo> = discovery.listDevices()

    override fun listFormats(surfaceToken: Long, deviceId: String): List<CameraFormatInfo> =
        discovery.listFormats(deviceId)

    override fun openSession(
        surfaceToken: Long,
        requestId: Long,
        config: CameraSessionConfig,
        onDone: (Int, Int?) -> Unit,
    ) {
        try {
            CameraPolicySupport.validateSessionConfig(config)
        } catch (e: WireCodec.DirectException) {
            return onDone(e.statusCode(), null)
        }
        if (checkPermission(surfaceToken, config.enableAudio) != CameraPermissionState.Granted) {
            onDone(WireCodec.ModStatus.PERMISSION_DENIED.code, null)
            return
        }
        val devices = discovery.listDevices()
        val (device, format, resolveErr) = resolveCameraTarget(discovery, config, devices)
        if (resolveErr != null || device == null) return onDone(resolveErr ?: WireCodec.ModStatus.NOT_FOUND.code, null)
        val maxConcurrent = discovery.maxConcurrentSessions(devices).coerceAtLeast(1)

        var earlyErr: Int? = null
        var session: ManagedCameraSession? = null
        var owner: androidx.lifecycle.LifecycleOwner? = null
        synchronized(lock) {
            if (closed) {
                earlyErr = WireCodec.ModStatus.NULL_HANDLE.code
            } else if (sessions.size >= maxConcurrent) {
                earlyErr = WireCodec.ModStatus.INVALID_ARG.code
            } else {
                val sid = nextSessionId++
                if (nextSessionId <= 0) nextSessionId = 1
                owner = delegate?.lifecycleOwner
                val pendingSurf = pendingSurfaceProviders[sid]
                session = ManagedCameraSession(
                    sessionId = sid,
                    ownerSurfaceToken = surfaceToken,
                    config = config,
                    device = device,
                    format = format,
                    pipeline = pipelineFactory.create(appContext, diskSpaceProvider, mainExecutor),
                    state = if (config.active) CameraSessionState.Active else CameraSessionState.Ready,
                    currentZoom = CameraPolicySupport.clampZoom(config.zoom, device),
                    surfaceProvider = pendingSurf?.first,
                    previewView = pendingSurf?.second,
                    frameCallback = pendingFrameCallbacks[sid],
                    barcodeScanner = if (config.barcodeScan.enabled) BarcodeSessionScanner(config.barcodeScan, barcodeDecoder) else null,
                )
                sessions[sid] = session!!
            }
        }
        if (earlyErr != null) return onDone(earlyErr!!, null)
        val created = session!!
        val doneCalled = AtomicBoolean(false)
        try {
            if (created.previewView != null) created.pipeline.setPreviewView(created.previewView)
            val effFrameCb = BarcodeSessionScanner.composeFrameCallback(created, events)
            created.pipeline.bind(created.sessionId, config, device, format, owner, created.surfaceProvider, effFrameCb) { status ->
                doneCalled.set(true)
                if (status < 0) {
                    synchronized(lock) {
                        if (sessions[created.sessionId] === created) sessions.remove(created.sessionId)
                    }
                    created.pipeline.release()
                    onDone(status, null)
                } else {
                    val emitState = synchronized(lock) {
                        if (sessions[created.sessionId] === created) created.state else null
                    }
                    if (emitState != null) {
                        events.emitSessionStateChanged(surfaceToken, created.sessionId, emitState)
                        onDone(WireCodec.ModStatus.OK.code, created.sessionId)
                    } else {
                        onDone(WireCodec.ModStatus.CANCELLED.code, null)
                    }
                }
            }
        } catch (t: Throwable) {
            if (doneCalled.compareAndSet(false, true)) {
                synchronized(lock) {
                    if (sessions[created.sessionId] === created) sessions.remove(created.sessionId)
                }
                runCatching { created.pipeline.release() }
            }
            throw t
        }
    }

    override fun configureSession(
        surfaceToken: Long,
        requestId: Long,
        sessionId: Int,
        config: CameraSessionConfig,
        onDone: (Int) -> Unit,
    ) {
        try {
            CameraPolicySupport.validateSessionConfig(config)
        } catch (e: WireCodec.DirectException) {
            return onDone(e.statusCode())
        }
        val (device, format, resolveErr) = resolveCameraTarget(discovery, config, discovery.listDevices())
        if (resolveErr != null || device == null) return onDone(resolveErr ?: WireCodec.ModStatus.NOT_FOUND.code)

        val nextZoom = CameraPolicySupport.clampZoom(config.zoom, device)
        val nextState = if (config.active) CameraSessionState.Active else CameraSessionState.Ready
        var earlyErr: Int? = null
        var sess: ManagedCameraSession? = null
        var owner: androidx.lifecycle.LifecycleOwner? = null
        var surf: Preview.SurfaceProvider? = null
        var frameCb: CameraFrameCallback? = null
        synchronized(lock) {
            val s = sessions[sessionId]?.takeIf { it.ownerSurfaceToken == surfaceToken }
            when {
                s == null -> earlyErr = WireCodec.ModStatus.NOT_FOUND.code
                s.recordingActive -> earlyErr = WireCodec.ModStatus.INVALID_ARG.code
                else -> {
                    sess = s
                    owner = delegate?.lifecycleOwner
                    surf = s.surfaceProvider
                    frameCb = s.frameCallback
                }
            }
        }
        if (earlyErr != null) return onDone(earlyErr!!)
        val target = sess!!
        val nextScanner = if (config.barcodeScan.enabled) BarcodeSessionScanner(config.barcodeScan, barcodeDecoder) else null
        val effFrameCb = if (nextScanner != null) {
            CameraFrameCallback { sid, img ->
                nextScanner.processImageProxy(sid, img) { events.emitBarcodeDetected(target.ownerSurfaceToken, it) }
                frameCb?.onFrame(sid, img)
            }
        } else frameCb
        target.pipeline.bind(sessionId, config, device, format, owner, surf, effFrameCb) { status ->
            var emitState: CameraSessionState? = null
            var finalStatus = status
            if (status == WireCodec.ModStatus.OK.code) {
                synchronized(lock) {
                    if (sessions[sessionId] === target) {
                        target.commitReconfigure(config, device, format, nextZoom, nextState, nextScanner)
                        emitState = nextState
                    } else {
                        finalStatus = WireCodec.ModStatus.CANCELLED.code
                    }
                }
            } else if (!target.pipeline.isActive) {
                synchronized(lock) {
                    if (sessions[sessionId] === target && target.state != CameraSessionState.Ready) {
                        target.state = CameraSessionState.Ready
                        emitState = CameraSessionState.Ready
                    }
                }
            }
            if (emitState != null) events.emitSessionStateChanged(target.ownerSurfaceToken, sessionId, emitState!!)
            onDone(finalStatus)
        }
    }

    override fun setActive(surfaceToken: Long, sessionId: Int, active: Boolean) {
        val (sess, nextState) = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            val ns = if (active) CameraSessionState.Active else CameraSessionState.Ready
            s.state = ns
            s to ns
        }
        sess.pipeline.setActive(active)
        events.emitSessionStateChanged(sess.ownerSurfaceToken, sessionId, nextState)
    }

    override fun closeSession(surfaceToken: Long, sessionId: Int) {
        val removed = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            sessions.remove(sessionId)
            s.cancelRamp()
            pendingSurfaceProviders.remove(sessionId)
            pendingFrameCallbacks.remove(sessionId)
            s.state = CameraSessionState.Closed
            s
        }
        removed.pipeline.release()
        events.emitSessionStateChanged(removed.ownerSurfaceToken, sessionId, CameraSessionState.Closed)
    }

    override fun setZoom(surfaceToken: Long, sessionId: Int, zoom: Float) {
        if (!zoom.isFinite() || zoom <= 0f) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "zoom must be finite and > 0")
        }
        val (sess, clamped) = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            s.cancelRamp()
            CameraPolicySupport.clampZoom(zoom, s.device).also { s.currentZoom = it }.let { s to it }
        }
        sess.pipeline.setZoom(clamped)
    }

    override fun setTorch(surfaceToken: Long, sessionId: Int, mode: CameraTorchMode) {
        val sess = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            if (mode != CameraTorchMode.Off && !s.device.hasTorch) {
                throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "torch unsupported")
            }
            s
        }
        sess.pipeline.setTorch(mode)
    }

    override fun focusPoint(surfaceToken: Long, sessionId: Int, x: Float, y: Float) {
        if (!x.isFinite() || !y.isFinite() || x < 0f || x > 1f || y < 0f || y > 1f) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "focus point out of [0, 1]")
        }
        synchronized(lock) { requireSessionLocked(surfaceToken, sessionId) }.pipeline.focusPoint(x, y)
    }

    override fun setExposureBias(surfaceToken: Long, sessionId: Int, ev: Float) {
        if (!ev.isFinite()) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "exposure bias must be finite")
        }
        val (sess, clamped) = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            s to CameraPolicySupport.clampExposureBias(ev, s.device)
        }
        sess.pipeline.setExposureBias(clamped)
    }

    override fun rampZoom(surfaceToken: Long, sessionId: Int, zoom: Float, rate: Float) {
        synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            val clamped = CameraPolicySupport.validateAndClampZoomRamp(zoom, rate, s.device)
            if (abs(s.currentZoom - clamped.zoom) <= 1e-4f) {
                s.cancelRamp()
                return
            }
            s.startRamp(rampScheduler, clamped.zoom, clamped.rate, rampTickMs) { expectedGen ->
                val step = synchronized(lock) {
                    val cur = sessions[sessionId] ?: return@startRamp
                    val next = cur.advanceRamp(expectedGen) ?: return@startRamp
                    cur.pipeline to next
                }
                step.first.setZoom(step.second)
            }
        }
    }

    override fun cancelZoomRamp(surfaceToken: Long, sessionId: Int) {
        synchronized(lock) { requireSessionLocked(surfaceToken, sessionId).cancelRamp() }
    }

    override fun setManualExposure(surfaceToken: Long, sessionId: Int, iso: Float, durationNs: Long) {
        val (sess, clamped) = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            s to CameraPolicySupport.validateAndClampManualExposure(iso, durationNs, s.device)
        }
        sess.pipeline.setManualExposure(clamped.iso, clamped.durationNs)
    }

    override fun setWhiteBalance(
        surfaceToken: Long,
        sessionId: Int,
        mode: CameraWhiteBalanceMode,
        temperatureK: Float,
        tint: Float,
    ) {
        val (sess, clamped) = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            s to CameraPolicySupport.validateAndClampWhiteBalance(mode, temperatureK, tint, s.device)
        }
        sess.pipeline.setWhiteBalance(clamped.mode, clamped.temperatureK, clamped.tint)
    }

    override fun set3aLock(surfaceToken: Long, sessionId: Int, lockAf: Boolean, lockAe: Boolean, lockAwb: Boolean) {
        synchronized(lock) { requireSessionLocked(surfaceToken, sessionId) }.pipeline.set3aLock(lockAf, lockAe, lockAwb)
    }

    override fun takePhoto(
        surfaceToken: Long,
        requestId: Long,
        sessionId: Int,
        opts: PhotoCaptureOptions,
        onDone: (Int, CapturedPhoto?) -> Unit,
    ) {
        if (opts.quality !in 0..100) return onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
        val sess = synchronized(lock) {
            sessions[sessionId]?.takeIf { it.ownerSurfaceToken == surfaceToken }
        } ?: return onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
        sess.pipeline.takePhoto(opts, onDone)
    }

    override fun takeSnapshot(surfaceToken: Long, requestId: Long, sessionId: Int, opts: SnapshotOptions, onDone: (Int, CapturedPhoto?) -> Unit) {
        val sess = synchronized(lock) {
            sessions[sessionId]?.takeIf { it.ownerSurfaceToken == surfaceToken && it.state == CameraSessionState.Active }
        } ?: return onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
        sess.pipeline.takeSnapshot(opts, onDone)
    }

    override fun startRecording(
        surfaceToken: Long,
        requestId: Long,
        sessionId: Int,
        opts: RecordingOptions,
        onDone: (Int) -> Unit,
    ) {
        if (opts.outputPath.isBlank()) return onDone(WireCodec.ModStatus.INVALID_ARG.code)
        // Validate session ownership & idle recording state BEFORE querying disk space.
        val (sess, preErr) = lookupRecordingSession(surfaceToken, sessionId, expectActive = false, markActive = false)
        if (preErr != null) return onDone(preErr)
        val target = sess!!
        val outDir = File(opts.outputPath).parentFile ?: File(".")
        val availableBytes = diskSpaceProvider.availableBytes(outDir)
        if (availableBytes != null && availableBytes < CameraPolicySupport.minStartDiskBytes) {
            events.emitError(target.ownerSurfaceToken, sessionId, CameraErrorCode.DiskFull.rawValue, "insufficient disk space")
            return onDone(WireCodec.ModStatus.IO_ERROR.code)
        }
        val (_, claimErr) = lookupRecordingSession(surfaceToken, sessionId, expectActive = false, markActive = true)
        if (claimErr != null) return onDone(claimErr)
        target.pipeline.startRecording(
            opts = opts,
            onProgress = { d, b -> events.emitRecordingProgress(target.ownerSurfaceToken, sessionId, d, b) },
            onAutoStoppedDiskFull = {
                synchronized(lock) { target.recordingActive = false; target.recordingPaused = false }
                events.emitError(target.ownerSurfaceToken, sessionId, CameraErrorCode.DiskFull.rawValue, "disk full")
            },
            onRecordingFinalized = { synchronized(lock) { target.recordingActive = false; target.recordingPaused = false } },
            onStarted = { status ->
                if (status < 0) synchronized(lock) { target.recordingActive = false; target.recordingPaused = false }
                onDone(status)
            },
        )
    }

    override fun pauseRecording(surfaceToken: Long, sessionId: Int) = setRecordingPaused(surfaceToken, sessionId, true)
    override fun resumeRecording(surfaceToken: Long, sessionId: Int) = setRecordingPaused(surfaceToken, sessionId, false)

    private fun setRecordingPaused(surfaceToken: Long, sessionId: Int, paused: Boolean) {
        val sess = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            if (!s.recordingActive) throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "no active recording")
            s.recordingPaused = paused
            s
        }
        if (paused) sess.pipeline.pauseRecording() else sess.pipeline.resumeRecording()
    }

    override fun stopRecording(
        surfaceToken: Long,
        requestId: Long,
        sessionId: Int,
        onDone: (Int, RecordedVideo?) -> Unit,
    ) {
        val (sess, err) = lookupRecordingSession(surfaceToken, sessionId, expectActive = true, markActive = false)
        if (err != null) return onDone(err, null)
        val target = sess!!
        target.pipeline.stopRecording { status, video ->
            synchronized(lock) { target.recordingActive = false; target.recordingPaused = false }
            onDone(status, video)
        }
    }

    private fun lookupRecordingSession(
        surfaceToken: Long,
        sessionId: Int,
        expectActive: Boolean,
        markActive: Boolean,
    ): Pair<ManagedCameraSession?, Int?> = synchronized(lock) {
        val s = sessions[sessionId]?.takeIf { it.ownerSurfaceToken == surfaceToken }
            ?: return@synchronized null to WireCodec.ModStatus.NOT_FOUND.code
        if (s.recordingActive != expectActive) return@synchronized null to WireCodec.ModStatus.INVALID_ARG.code
        if (markActive) {
            s.recordingActive = true
            s.recordingPaused = false
        }
        s to null
    }

    override fun onSurfaceTeardown(surfaceToken: Long) {
        if (surfaceToken == 0L) return
        val toClose: List<ManagedCameraSession>
        val toCancel: List<() -> Unit>
        synchronized(lock) {
            toClose = sessions.values.filter { it.ownerSurfaceToken == surfaceToken }.onEach { s ->
                s.cancelRamp()
                sessions.remove(s.sessionId)
                pendingSurfaceProviders.remove(s.sessionId)
                pendingFrameCallbacks.remove(s.sessionId)
                s.state = CameraSessionState.Closed
            }
            val permKeys = activePermissionCancels.entries
                .filter { it.value.surfaceToken == surfaceToken }
                .map { it.key }
            toCancel = permKeys.mapNotNull { activePermissionCancels.remove(it)?.cancel }
        }
        for (cb in toCancel) cb()
        for (s in toClose) {
            s.pipeline.release()
            events.emitSessionStateChanged(surfaceToken, s.sessionId, CameraSessionState.Closed)
        }
    }

    private fun unsupportedVideoEffects(): Nothing =
        throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "video effects unsupported on Android")
    override fun getVideoEffects(surfaceToken: Long, sessionId: Int): CameraVideoEffectsState {
        if (sessionId != 0) synchronized(lock) { requireSessionLocked(surfaceToken, sessionId) }
        return CameraVideoEffectsState()
    }
    override fun setVideoEffectEnabled(surfaceToken: Long, sessionId: Int, effect: CameraVideoEffectKind, enabled: Boolean): Unit = unsupportedVideoEffects()
    override fun setVideoEffectIntensity(surfaceToken: Long, sessionId: Int, effect: CameraVideoEffectKind, value: Float): Unit = unsupportedVideoEffects()
    override fun setBackgroundReplacementUrl(surfaceToken: Long, sessionId: Int, url: String): Unit = unsupportedVideoEffects()
    override fun performReaction(surfaceToken: Long, sessionId: Int, reaction: CameraReactionKind): Unit = unsupportedVideoEffects()
    override fun showSystemVideoEffectsUi(surfaceToken: Long): Unit = unsupportedVideoEffects()

    override fun cancel(surfaceToken: Long, requestId: Long) {
        synchronized(lock) { activePermissionCancels.remove(requestId)?.cancel }?.invoke()
    }

    override fun close() {
        val toRelease: List<ManagedCameraSession>
        val toCancel: List<() -> Unit>
        synchronized(lock) {
            if (closed) return
            closed = true
            toRelease = sessions.values.toList().onEach { it.cancelRamp() }
            sessions.clear()
            pendingSurfaceProviders.clear()
            pendingFrameCallbacks.clear()
            toCancel = activePermissionCancels.values.map { it.cancel }
            activePermissionCancels.clear()
            delegate?.clearCallbacks()
            delegate = null
        }
        for (cb in toCancel) cb()
        for (s in toRelease) s.pipeline.release()
        if (availabilityRegistered) {
            val manager = appContext.getSystemService(Context.CAMERA_SERVICE) as? CameraManager
            runCatching { manager?.unregisterAvailabilityCallback(availabilityCallback) }
            availabilityRegistered = false
        }
        events.detachSink()
        if (ownsRampScheduler) {
            rampScheduler.shutdownNow()
        }
    }

    private fun requireSessionLocked(surfaceToken: Long, sessionId: Int): ManagedCameraSession {
        val s = sessions[sessionId]
            ?: throw WireCodec.DirectException(WireCodec.ModStatus.NOT_FOUND.code, "session $sessionId not found")
        if (s.ownerSurfaceToken != surfaceToken) {
            throw WireCodec.DirectException(WireCodec.ModStatus.NOT_FOUND.code, "session $sessionId not owned by surface")
        }
        return s
    }

}
