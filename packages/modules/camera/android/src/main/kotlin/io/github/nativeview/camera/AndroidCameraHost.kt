package io.github.nativeview.camera

import android.content.Context
import android.content.pm.PackageManager
import android.hardware.camera2.CameraManager
import android.os.Handler
import android.os.Looper
import androidx.camera.core.Preview
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.*
import java.io.File
import java.util.concurrent.Executor
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.withLock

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
    private val rampScheduler: ScheduledExecutorService? = null,
    permissionChecker: (String) -> Int = { perm ->
        ContextCompat.checkSelfPermission(context.applicationContext ?: context, perm)
    },
    private val rampTickMs: Long = 16L,
    private val barcodeDecoder: CameraBarcodeDecoder = NativeBarcodeDecoder,
) : CameraProvider, AutoCloseable {

    private val appContext: Context = context.applicationContext ?: context
    private val lock = Any()
    private val sessions = LinkedHashMap<Int, ManagedCameraSession>()
    private val pendingSurfaceProviders = HashMap<Int, Pair<Preview.SurfaceProvider, PreviewView?>>()
    private val pendingFrameCallbacks = HashMap<Int, CameraFrameCallback>()
    private val permissions = CameraPermissions(lock, activityDelegate, permissionChecker, mainExecutor)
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

    fun attachActivityDelegate(newDelegate: CameraActivityDelegate?) = permissions.attach(newDelegate)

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
            s to s?.let { BarcodeSessionScanner.composeFrameCallback(it, lock, events) }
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
    fun currentZoomOf(sessionId: Int): Float? = synchronized(lock) { sessions[sessionId]?.zoom?.current }
    fun deviceOf(sessionId: Int): CameraDeviceInfo? = synchronized(lock) { sessions[sessionId]?.device }
    fun sessionCount(): Int = synchronized(lock) { sessions.size }

    override fun capabilities(surfaceToken: Long): CameraCapabilities = discovery.capabilities()

    override fun checkPermission(surfaceToken: Long, includeAudio: Boolean) = permissions.check(includeAudio)

    override fun requestPermission(
        surfaceToken: Long,
        requestId: Long,
        includeAudio: Boolean,
        onDone: (Int, CameraPermissionState?) -> Unit,
    ) = permissions.request(surfaceToken, requestId, includeAudio, onDone)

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
        } catch (e: DirectException) {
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
                owner = permissions.delegate?.lifecycleOwner
                val pendingSurf = pendingSurfaceProviders[sid]
                session = ManagedCameraSession(
                    sessionId = sid,
                    ownerSurfaceToken = surfaceToken,
                    device = device,
                    pipeline = pipelineFactory.create(appContext, diskSpaceProvider, mainExecutor),
                    state = if (config.active) CameraSessionState.Active else CameraSessionState.Ready,
                    initialZoom = CameraPolicySupport.clampZoom(config.zoom, device),
                    sharedScheduler = rampScheduler,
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
            val effFrameCb = BarcodeSessionScanner.composeFrameCallback(created, lock, events)
            created.pipeline.bind(created.sessionId, config, device, format, owner, created.surfaceProvider, effFrameCb) { status ->
                doneCalled.set(true)
                if (status < 0) {
                    discardFailedSession(created)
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
            if (doneCalled.compareAndSet(false, true)) runCatching { discardFailedSession(created) }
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
        } catch (e: DirectException) {
            return onDone(e.statusCode())
        }
        val (device, format, resolveErr) = resolveCameraTarget(discovery, config, discovery.listDevices())
        if (resolveErr != null || device == null) return onDone(resolveErr ?: WireCodec.ModStatus.NOT_FOUND.code)

        val nextZoom = CameraPolicySupport.clampZoom(config.zoom, device)
        var earlyErr: Int? = null
        var sess: ManagedCameraSession? = null
        var owner: androidx.lifecycle.LifecycleOwner? = null
        var surf: Preview.SurfaceProvider? = null
        var hasUserFrameCb = false
        synchronized(lock) {
            val s = sessions[sessionId]?.takeIf { it.ownerSurfaceToken == surfaceToken }
            when {
                s == null -> earlyErr = WireCodec.ModStatus.NOT_FOUND.code
                s.recordingActive -> earlyErr = WireCodec.ModStatus.INVALID_ARG.code
                else -> {
                    sess = s
                    owner = permissions.delegate?.lifecycleOwner
                    surf = s.surfaceProvider
                    hasUserFrameCb = s.frameCallback != null
                }
            }
        }
        if (earlyErr != null) return onDone(earlyErr!!)
        val target = sess!!
        val nextScanner = if (config.barcodeScan.enabled) BarcodeSessionScanner(config.barcodeScan, barcodeDecoder) else null
        val effFrameCb = BarcodeSessionScanner.composeFrameCallback(target, lock, events, forceAttach = nextScanner != null || hasUserFrameCb)
        val activation = target.prepareConfiguration(config.active)
        target.pipeline.bind(sessionId, config, device, format, owner, surf, effFrameCb) { status ->
            var emitState: CameraSessionState? = null
            var finalStatus = status
            target.zoom.lock.withLock {
                val ok = status == WireCodec.ModStatus.OK.code
                val active = !ok && target.pipeline.isActive
                synchronized(lock) {
                    if (sessions[sessionId] !== target) {
                        finalStatus = WireCodec.ModStatus.CANCELLED.code
                    } else if (ok) {
                        target.zoom.reset(nextZoom)
                        target.device = device
                        target.state = target.commitConfiguration(activation)
                        target.barcodeScanner = nextScanner
                        emitState = target.state
                    } else if (!active) {
                        target.zoom.cancel()
                        if (target.state != CameraSessionState.Ready) emitState = CameraSessionState.Ready
                        target.state = CameraSessionState.Ready
                    }
                }
                if (finalStatus != WireCodec.ModStatus.CANCELLED.code && (ok || active)) {
                    target.restoreControls(if (ok) activation else null)
                }
            }
            if (emitState != null) events.emitSessionStateChanged(target.ownerSurfaceToken, sessionId, emitState!!)
            onDone(finalStatus)
        }
    }

    override fun setActive(surfaceToken: Long, sessionId: Int, active: Boolean) {
        val nextState = if (active) CameraSessionState.Active else CameraSessionState.Ready
        withZoomSession(surfaceToken, sessionId) { session ->
            if (!active) session.zoom.cancel()
            synchronized(lock) { session.state = nextState }
            session.setActive(active)
            if (active) session.restoreControls()
        }
        events.emitSessionStateChanged(surfaceToken, sessionId, nextState)
    }

    private fun detachLocked(s: ManagedCameraSession) {
        sessions.remove(s.sessionId)
        pendingSurfaceProviders.remove(s.sessionId)
        pendingFrameCallbacks.remove(s.sessionId)
        s.zoom.retire()
        s.state = CameraSessionState.Closed
    }

    private fun discardFailedSession(s: ManagedCameraSession) {
        synchronized(lock) {
            if (sessions[s.sessionId] !== s) return
            detachLocked(s)
        }
        s.release()
    }

    override fun closeSession(surfaceToken: Long, sessionId: Int) {
        val removed = synchronized(lock) { requireSessionLocked(surfaceToken, sessionId).also(::detachLocked) }
        removed.release()
        events.emitSessionStateChanged(surfaceToken, sessionId, CameraSessionState.Closed)
    }

    // Drop the host lock before waiting for a delivery, then recheck membership after the wait.
    private inline fun withZoomSession(surface: Long, id: Int, action: (ManagedCameraSession) -> Unit) {
        val session = synchronized(lock) { requireSessionLocked(surface, id) }
        session.zoom.lock.withLock {
            if (synchronized(lock) { sessions[id] !== session }) {
                throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "session $id closed")
            }
            action(session)
        }
    }

    override fun setZoom(surfaceToken: Long, sessionId: Int, zoom: Float) {
        if (!zoom.isFinite() || zoom <= 0f) {
            throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "zoom must be finite and > 0")
        }
        withZoomSession(surfaceToken, sessionId) {
            it.zoom.cancel()
            it.zoom.deliver(CameraPolicySupport.clampZoom(zoom, it.device))
        }
    }

    override fun setTorch(surfaceToken: Long, sessionId: Int, mode: CameraTorchMode) {
        val sess = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            if (mode != CameraTorchMode.Off && !s.device.hasTorch) {
                throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "torch unsupported")
            }
            s
        }
        sess.pipeline.setTorch(mode)
    }

    override fun focusPoint(surfaceToken: Long, sessionId: Int, x: Float, y: Float) {
        if (!x.isFinite() || !y.isFinite() || x < 0f || x > 1f || y < 0f || y > 1f) {
            throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "focus point out of [0, 1]")
        }
        synchronized(lock) { requireSessionLocked(surfaceToken, sessionId) }.pipeline.focusPoint(x, y)
    }

    override fun setExposureBias(surfaceToken: Long, sessionId: Int, ev: Float) {
        if (!ev.isFinite()) {
            throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "exposure bias must be finite")
        }
        val (sess, clamped) = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            s to CameraPolicySupport.clampExposureBias(ev, s.device)
        }
        sess.pipeline.setExposureBias(clamped)
    }

    override fun rampZoom(surfaceToken: Long, sessionId: Int, zoom: Float, rate: Float) {
        withZoomSession(surfaceToken, sessionId) {
            val request = CameraPolicySupport.validateAndClampZoomRamp(zoom, rate, it.device)
            it.zoom.start(it.rampScheduler, rampTickMs, request) { failure ->
                events.emitError(
                    surfaceToken, sessionId, CameraErrorCode.ManualControlUnsupported.rawValue,
                    "Zoom ramp stopped after repeated camera control failures. ${failure.message.orEmpty()}",
                )
            }
        }
    }

    override fun cancelZoomRamp(surfaceToken: Long, sessionId: Int) {
        withZoomSession(surfaceToken, sessionId) { it.zoom.cancel() }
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
                synchronized(lock) { target.recordingActive = false }
                events.emitError(target.ownerSurfaceToken, sessionId, CameraErrorCode.DiskFull.rawValue, "disk full")
            },
            onRecordingFinalized = { synchronized(lock) { target.recordingActive = false } },
            onStarted = { status ->
                if (status < 0) synchronized(lock) { target.recordingActive = false }
                onDone(status)
            },
        )
    }

    override fun pauseRecording(surfaceToken: Long, sessionId: Int) = setRecordingPaused(surfaceToken, sessionId, true)
    override fun resumeRecording(surfaceToken: Long, sessionId: Int) = setRecordingPaused(surfaceToken, sessionId, false)

    private fun setRecordingPaused(surfaceToken: Long, sessionId: Int, paused: Boolean) {
        val sess = synchronized(lock) {
            val s = requireSessionLocked(surfaceToken, sessionId)
            if (!s.recordingActive) throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "no active recording")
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
            synchronized(lock) { target.recordingActive = false }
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
        if (!expectActive && s.state != CameraSessionState.Active) {
            return@synchronized null to WireCodec.ModStatus.UNSUPPORTED.code
        }
        if (markActive) s.recordingActive = true
        s to null
    }

    override fun onSurfaceTeardown(surfaceToken: Long) {
        if (surfaceToken == 0L) return
        val (toClose, toCancel) = synchronized(lock) {
            val owned = sessions.values.filter { it.ownerSurfaceToken == surfaceToken }.onEach(::detachLocked)
            owned to permissions.drainLocked(surfaceToken)
        }
        for (cb in toCancel) cb()
        toClose.releaseAll()
        for (s in toClose) {
            events.emitSessionStateChanged(surfaceToken, s.sessionId, CameraSessionState.Closed)
        }
    }

    private fun unsupportedVideoEffects(): Nothing =
        throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "video effects unsupported on Android")
    override fun getVideoEffects(surfaceToken: Long, sessionId: Int): CameraVideoEffectsState {
        if (sessionId != 0) synchronized(lock) { requireSessionLocked(surfaceToken, sessionId) }
        return CameraVideoEffectsState()
    }
    override fun setVideoEffectEnabled(surfaceToken: Long, sessionId: Int, effect: CameraVideoEffectKind, enabled: Boolean): Unit = unsupportedVideoEffects()
    override fun setVideoEffectIntensity(surfaceToken: Long, sessionId: Int, effect: CameraVideoEffectKind, value: Float): Unit = unsupportedVideoEffects()
    override fun setBackgroundReplacementUrl(surfaceToken: Long, sessionId: Int, url: String): Unit = unsupportedVideoEffects()
    override fun performReaction(surfaceToken: Long, sessionId: Int, reaction: CameraReactionKind): Unit = unsupportedVideoEffects()
    override fun showSystemVideoEffectsUi(surfaceToken: Long): Unit = unsupportedVideoEffects()

    override fun cancel(surfaceToken: Long, requestId: Long) = permissions.cancel(requestId)

    override fun close() {
        val (toRelease, toCancel, previous) = synchronized(lock) {
            if (closed) return
            closed = true
            val all = sessions.values.toList().onEach(::detachLocked)
            pendingSurfaceProviders.clear()
            pendingFrameCallbacks.clear()
            Triple(all, permissions.drainLocked(), permissions.detachLocked())
        }
        previous?.clearCallbacks()
        for (cb in toCancel) cb()
        toRelease.releaseAll()
        if (availabilityRegistered) {
            val manager = appContext.getSystemService(Context.CAMERA_SERVICE) as? CameraManager
            runCatching { manager?.unregisterAvailabilityCallback(availabilityCallback) }
            availabilityRegistered = false
        }
        events.detachSink()
    }

    private fun requireSessionLocked(surfaceToken: Long, sessionId: Int): ManagedCameraSession {
        val s = sessions[sessionId]
            ?: throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "session $sessionId not found")
        if (s.ownerSurfaceToken != surfaceToken) {
            throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "session $sessionId not owned by surface")
        }
        return s
    }

}
