package io.github.nativeview.camera

import android.content.Context
import androidx.annotation.OptIn
import androidx.camera.camera2.interop.ExperimentalCamera2Interop
import androidx.camera.core.Camera
import androidx.camera.core.FocusMeteringAction
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageCapture
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceOrientedMeteringPointFactory
import androidx.camera.core.UseCase
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.camera.video.Recorder
import androidx.camera.video.VideoCapture
import androidx.lifecycle.LifecycleOwner
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraFormatInfo
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.CapturedPhoto
import io.github.nativeview.hybrid.PhotoCaptureFormat
import io.github.nativeview.hybrid.PhotoCaptureOptions
import io.github.nativeview.hybrid.RecordedVideo
import io.github.nativeview.hybrid.RecordingOptions
import io.github.nativeview.hybrid.SnapshotOptions
import java.util.concurrent.Executor
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.roundToInt

/**
 * Production CameraX 1.5.3 + Camera2Interop capture pipeline.
 */
@OptIn(ExperimentalCamera2Interop::class)
class CameraXSessionPipeline internal constructor(
    context: Context,
    diskSpaceProvider: CameraDiskSpaceProvider,
    private val mainExecutor: Executor,
    private val bindBackend: CameraXBindBackend,
) : CameraSessionPipeline {

    constructor(
        context: Context,
        diskSpaceProvider: CameraDiskSpaceProvider,
        mainExecutor: Executor,
    ) : this(context, diskSpaceProvider, mainExecutor, DefaultCameraXBindBackend)

    private val appContext: Context = context.applicationContext ?: context
    private val ioExecutor: ExecutorService = Executors.newSingleThreadExecutor { r ->
        Thread(r, "nv-camera-pipeline-io").apply { isDaemon = true }
    }
    private val analysisExecutor: ExecutorService = Executors.newSingleThreadExecutor { r ->
        Thread(r, "nv-camera-pipeline-analysis").apply { isDaemon = true }
    }
    private val stateLock = Any()
    private val released = AtomicBoolean(false)
    internal val zoom = CameraZoomController { ratio -> camera?.cameraControl?.setZoomRatio(ratio) }
    private val controls3a = CameraX3aController()
    private val snapshotHelper = CameraXSnapshotHelper(appContext, mainExecutor, ioExecutor, released)

    @Volatile private var cameraProvider: ProcessCameraProvider? = null
    @Volatile private var camera: Camera? = null
    @Volatile private var preview: Preview? = null
    @Volatile private var imageCapture: ImageCapture? = null
    @Volatile private var videoCapture: VideoCapture<Recorder>? = null
    @Volatile private var imageAnalysis: ImageAnalysis? = null
    @Volatile private var sessionActive: Boolean = false

    private var boundUseCases: List<UseCase> = emptyList()
    private var lastBindSpec: CameraXBindSpec? = null
    private var lastSurfaceProvider: Preview.SurfaceProvider? = null
    private var lastFrameCallback: CameraFrameCallback? = null
    private var surfaceProviderVersion: Int = 0
    private var frameCallbackVersion: Int = 0
    private var photoJpegQuality: Int = CameraPolicySupport.DEFAULT_JPEG_QUALITY
    private var videoBitrateBps: Int = 0
    private val recording = CameraXRecording(appContext, diskSpaceProvider, ioExecutor, stateLock, released)

    override val isActive: Boolean get() = synchronized(stateLock) { sessionActive }

    internal val boundDeviceForTest: CameraDeviceInfo? get() = synchronized(stateLock) { lastBindSpec?.device }
    internal val isSessionActiveForTest: Boolean get() = isActive
    internal val recordingDimsForTest: Pair<Int, Int> get() = synchronized(stateLock) { recording.width to recording.height }
    internal val boundUseCaseCountForTest: Int get() = synchronized(stateLock) { boundUseCases.size }
    internal val lastBindSpecDeviceIdForTest: String? get() = synchronized(stateLock) { lastBindSpec?.device?.id }

    override fun bind(
        sessionId: Int,
        config: CameraSessionConfig,
        device: CameraDeviceInfo,
        format: CameraFormatInfo?,
        lifecycleOwner: LifecycleOwner?,
        surfaceProvider: Preview.SurfaceProvider?,
        frameCallback: CameraFrameCallback?,
        onDone: (Int) -> Unit,
    ) {
        if (released.get()) return onDone(WireCodec.ModStatus.CANCELLED.code)
        val owner = lifecycleOwner ?: return onDone(WireCodec.ModStatus.INVALID_ARG.code)
        val nextSpec = CameraXBindSpec(sessionId, config, device, format, owner)
        val (startSurfVer, startFrameVer) = synchronized(stateLock) {
            surfaceProviderVersion to frameCallbackVersion
        }
        bindBackend.requestProvider(
            appContext = appContext,
            executor = mainExecutor,
            onReady = { provider ->
                if (released.get()) {
                    onDone(WireCodec.ModStatus.CANCELLED.code)
                    return@requestProvider
                }
                val status = try {
                    cameraProvider = provider
                    val request = synchronized(stateLock) {
                        Binding(
                            nextSpec,
                            if (surfaceProviderVersion != startSurfVer) lastSurfaceProvider else surfaceProvider,
                            if (frameCallbackVersion != startFrameVer) lastFrameCallback else frameCallback,
                            photoJpegQuality, videoBitrateBps,
                        )
                    }
                    if (config.active) {
                        bindUseCasesOnMain(provider, request, startSurfVer, startFrameVer)
                    } else {
                        val prevUseCases = synchronized(stateLock) { boundUseCases }
                        if (prevUseCases.isNotEmpty()) bindBackend.unbindUseCases(provider, prevUseCases)
                        synchronized(zoom) {
                            synchronized(stateLock) {
                                clearBoundUseCasesLocked()
                                commitLocked(request, startSurfVer, startFrameVer, active = false)
                            }
                        }
                        snapshotHelper.clearCachedFrame()
                    }
                    if (released.get()) WireCodec.ModStatus.CANCELLED.code else WireCodec.ModStatus.OK.code
                } catch (_: Throwable) {
                    WireCodec.ModStatus.IO_ERROR.code
                }
                onDone(status)
            },
            onError = { _ ->
                onDone(if (released.get()) WireCodec.ModStatus.CANCELLED.code else WireCodec.ModStatus.IO_ERROR.code)
            },
        )
    }

    private fun applyBoundStateLocked(bound: CameraXBoundState) {
        camera = bound.camera
        preview = bound.preview
        imageCapture = bound.imageCapture
        videoCapture = bound.videoCapture
        imageAnalysis = bound.imageAnalysis
        boundUseCases = bound.boundUseCases
    }

    private fun clearBoundUseCasesLocked() {
        camera = null; preview = null; imageCapture = null; videoCapture = null; imageAnalysis = null
        boundUseCases = emptyList()
    }

    private class Binding(
        val spec: CameraXBindSpec,
        val surface: Preview.SurfaceProvider?,
        val frame: CameraFrameCallback?,
        val quality: Int,
        val bitrate: Int,
    )

    private fun currentBindingLocked(bitrate: Int = videoBitrateBps) = lastBindSpec?.let {
        Binding(it, lastSurfaceProvider, lastFrameCallback, photoJpegQuality, bitrate)
    }

    // Called with zoom then stateLock held. Only an explicit bind replaces the spec.
    // Invalidate queued ticks before exposing the new control, ahead of host completion.
    private fun commitLocked(request: Binding, surfVer: Int, frameVer: Int, active: Boolean) {
        val spec = request.spec
        if (spec !== lastBindSpec) zoom.reset(CameraPolicySupport.clampZoom(spec.config.zoom, spec.device))
        lastBindSpec = spec
        if (surfaceProviderVersion == surfVer) lastSurfaceProvider = request.surface
        if (frameCallbackVersion == frameVer) lastFrameCallback = request.frame
        sessionActive = active
        photoJpegQuality = request.quality
        videoBitrateBps = request.bitrate
        recording.width = spec.format?.videoWidth?.takeIf { it > 0 } ?: 1920
        recording.height = spec.format?.videoHeight?.takeIf { it > 0 } ?: 1080
    }

    private fun bindUseCasesOnMain(
        provider: ProcessCameraProvider?,
        request: Binding,
        surfVer: Int = -1,
        frameVer: Int = -1,
    ) {
        val previous: Binding?
        val wasActive: Boolean
        val oldCases: List<UseCase>
        synchronized(stateLock) {
            previous = currentBindingLocked()
            wasActive = sessionActive
            oldCases = boundUseCases
        }

        fun bind(binding: Binding, replacing: List<UseCase>, beforeUnbind: () -> Unit): CameraXBoundState {
            val spec = binding.spec
            // Snapshot only at a physical rebind. A concurrent zoom can still change
            // before publication, so the control receives the live ratio below.
            val ratio = if (spec === previous?.spec) zoom.current else CameraPolicySupport.clampZoom(spec.config.zoom, spec.device)
            val effective = if (ratio == spec.config.zoom) spec else spec.copy(config = spec.config.copy(zoom = ratio))
            return bindBackend.bindUseCases(
                provider, appContext, mainExecutor, effective, binding.surface, binding.frame,
                snapshotHelper.hasPreviewView(), binding.quality, binding.bitrate, replacing, ::attachAnalyzer, beforeUnbind,
            )
        }

        fun publish(binding: Binding, bound: CameraXBoundState): Unit = synchronized(zoom) {
            if (released.get()) {
                runCatching { bindBackend.unbindUseCases(provider, bound.boundUseCases) }
                return@synchronized
            }
            synchronized(stateLock) {
                if (binding === request) commitLocked(binding, surfVer, frameVer, active = true)
                else sessionActive = true
                applyBoundStateLocked(bound)
            }
            val cam = bound.camera ?: return@synchronized
            runCatching {
                zoom.rebind()
                if (binding.spec.device.hasTorch) cam.cameraControl.enableTorch(binding.spec.config.torch == CameraTorchMode.On)
                synchronized(stateLock) { controls3a.applyMergedLocked(cam) }
            }
        }

        var unbound = false
        val bound = try {
            bind(request, oldCases) { unbound = true }
        } catch (failure: Throwable) {
            if (unbound) {
                val restored = if (previous != null && wasActive && !released.get()) {
                    runCatching { bind(previous, emptyList()) {} }.getOrNull()
                } else null
                if (previous != null && restored != null) {
                    publish(previous, restored)
                } else {
                    synchronized(stateLock) {
                        clearBoundUseCasesLocked()
                        sessionActive = false
                    }
                    snapshotHelper.clearCachedFrame()
                }
            }
            throw failure
        }
        publish(request, bound)
    }

    private fun attachAnalyzer(analysis: ImageAnalysis, sessionId: Int, callback: CameraFrameCallback?) {
        analysis.setAnalyzer(analysisExecutor) { image ->
            try {
                if (sessionActive) {
                    snapshotHelper.updateFromImageProxy(image)
                    callback?.onFrame(sessionId, image)
                }
            } finally {
                image.close()
            }
        }
    }

    override fun setSurfaceProvider(provider: Preview.SurfaceProvider?) {
        synchronized(stateLock) {
            lastSurfaceProvider = provider
            surfaceProviderVersion++
        }
        mainExecutor.execute {
            if (!released.get()) preview?.setSurfaceProvider(mainExecutor, provider)
        }
    }

    override fun setPreviewView(view: PreviewView?) = snapshotHelper.setPreviewView(view)

    override fun setFrameCallback(callback: CameraFrameCallback?) {
        val (analysis, sid) = synchronized(stateLock) {
            lastFrameCallback = callback
            frameCallbackVersion++
            imageAnalysis to (lastBindSpec?.sessionId ?: 0)
        }
        if (analysis == null) return
        if (!released.get()) attachAnalyzer(analysis, sid, callback) else analysis.clearAnalyzer()
    }

    override fun setActive(active: Boolean) {
        synchronized(stateLock) { sessionActive = active }
        if (!active) snapshotHelper.clearCachedFrame()
        mainExecutor.execute {
            if (released.get()) return@execute
            if (!active) {
                snapshotHelper.clearCachedFrame()
                val toUnbind = synchronized(stateLock) {
                    boundUseCases.also { clearBoundUseCasesLocked() }
                }
                if (toUnbind.isNotEmpty()) bindBackend.unbindUseCases(cameraProvider, toUnbind)
            } else if (camera == null) {
                rebindOnMain()
            }
        }
    }

    private fun rebindOnMain(bitrate: Int? = null) {
        val request = synchronized(stateLock) { currentBindingLocked(bitrate ?: videoBitrateBps) } ?: return
        if (!released.get()) runCatching { bindUseCasesOnMain(cameraProvider, request) }
    }

    override fun setZoom(zoom: Float) {
        synchronized(this.zoom) { this.zoom.ensureApplied(zoom) }
    }

    override fun setTorch(mode: CameraTorchMode) {
        camera?.cameraControl?.enableTorch(mode == CameraTorchMode.On)
    }

    override fun focusPoint(x: Float, y: Float) {
        val cam = camera ?: return
        val point = SurfaceOrientedMeteringPointFactory(1f, 1f).createPoint(x, y)
        val action = FocusMeteringAction.Builder(point, FocusMeteringAction.FLAG_AF or FocusMeteringAction.FLAG_AE).build()
        cam.cameraControl.startFocusAndMetering(action)
    }

    override fun setExposureBias(ev: Float) {
        val cam = camera ?: return
        val state = cam.cameraInfo.exposureState
        if (!state.isExposureCompensationSupported) return
        val step = state.exposureCompensationStep.toFloat()
        if (!step.isFinite() || step <= 0f) return
        val idx = (ev / step).roundToInt()
            .coerceIn(state.exposureCompensationRange.lower, state.exposureCompensationRange.upper)
        cam.cameraControl.setExposureCompensationIndex(idx)
    }

    override fun setManualExposure(iso: Float, durationNs: Long) {
        synchronized(stateLock) { controls3a.setManualExposureLocked(camera, iso, durationNs) }
    }

    override fun setWhiteBalance(mode: CameraWhiteBalanceMode, temperatureK: Float, tint: Float) {
        synchronized(stateLock) { controls3a.setWhiteBalanceLocked(camera, mode, temperatureK, tint) }
    }

    override fun set3aLock(lockAf: Boolean, lockAe: Boolean, lockAwb: Boolean) {
        synchronized(stateLock) { controls3a.set3aLockLocked(camera, lockAf, lockAe, lockAwb) }
    }

    override fun takePhoto(opts: PhotoCaptureOptions, onDone: (Int, CapturedPhoto?) -> Unit) {
        if (opts.quality !in 0..100) return onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
        if (opts.format != PhotoCaptureFormat.Jpeg) return onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
        val capture = imageCapture
        if (capture == null || released.get()) return onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
        val curQuality = synchronized(stateLock) { photoJpegQuality }
        val reqQuality = if (opts.quality in 1..100) opts.quality else CameraPolicySupport.DEFAULT_JPEG_QUALITY
        val execCapture: (ImageCapture) -> Unit = { cap ->
            val isFront = synchronized(stateLock) { lastBindSpec?.device?.position == CameraPosition.Front }
            CameraXUseCaseHelpers.executeImageCapture(appContext, ioExecutor, cap, opts, isFront, onDone)
        }
        val isRecording = synchronized(stateLock) { recording.isRecording }
        if (reqQuality != curQuality && !isRecording) {
            mainExecutor.execute {
                val provider = cameraProvider
                val (spec, oldPhoto, recordingNow) = synchronized(stateLock) {
                    Triple(lastBindSpec, imageCapture, recording.isRecording)
                }
                if (provider != null && spec != null && !released.get() && !recordingNow &&
                    !spec.config.enableMultiCam && oldPhoto != null
                ) {
                    val selector = CameraXUseCaseHelpers.buildCameraSelector(spec.device)
                    val isSdr = !(spec.config.enableHdr && spec.format?.supportsVideoHdr == true)
                    val nextPhoto = runCatching {
                        CameraXUseCaseHelpers.buildImageCapture(
                            provider = provider,
                            selector = selector,
                            config = spec.config,
                            format = spec.format,
                            isSdr = isSdr,
                            jpegQuality = reqQuality,
                        )
                    }.getOrNull()
                    if (nextPhoto != null) {
                        var unbound = false
                        try {
                            provider.unbind(oldPhoto)
                            unbound = true
                            provider.bindToLifecycle(spec.owner, selector, nextPhoto)
                            synchronized(stateLock) {
                                imageCapture = nextPhoto
                                photoJpegQuality = reqQuality
                                boundUseCases = boundUseCases.filter { it !== oldPhoto } + nextPhoto
                            }
                        } catch (_: Throwable) {
                            if (unbound) {
                                runCatching { provider.bindToLifecycle(spec.owner, selector, oldPhoto) }
                            }
                        }
                    }
                }
                val updated = imageCapture
                if (updated == null) onDone(WireCodec.ModStatus.UNSUPPORTED.code, null) else execCapture(updated)
            }
        } else {
            execCapture(capture)
        }
    }

    override fun takeSnapshot(opts: SnapshotOptions, onDone: (Int, CapturedPhoto?) -> Unit) {
        if (!sessionActive) return onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
        val isFront = synchronized(stateLock) { lastBindSpec?.device?.position == CameraPosition.Front }
        snapshotHelper.takeSnapshot(opts, isFront, onDone)
    }

    override fun startRecording(
        opts: RecordingOptions,
        onProgress: (durationMs: Long, bytesWritten: Long) -> Unit,
        onAutoStoppedDiskFull: (RecordedVideo?) -> Unit,
        onRecordingFinalized: () -> Unit,
        onStarted: (Int) -> Unit,
    ) {
        val startedNotified = AtomicBoolean(false)
        val notifyStarted: (Int) -> Unit = { st -> if (startedNotified.compareAndSet(false, true)) onStarted(st) }
        val reqBitrate = opts.videoBitrateBps.takeIf { it > 0 } ?: 0
        fun start() {
            val vc = videoCapture
            if (vc == null || released.get()) {
                notifyStarted(WireCodec.ModStatus.UNSUPPORTED.code)
            } else {
                recording.start(vc, opts, onProgress, onAutoStoppedDiskFull, onRecordingFinalized, notifyStarted)
            }
        }
        if (reqBitrate > 0 && reqBitrate != synchronized(stateLock) { videoBitrateBps }) {
            mainExecutor.execute {
                rebindOnMain(reqBitrate)
                start()
            }
        } else {
            start()
        }
    }

    override fun pauseRecording() = recording.pause()
    override fun resumeRecording() = recording.resume()
    override fun stopRecording(onDone: (Int, RecordedVideo?) -> Unit) = recording.stop(onDone)

    override fun release() {
        if (!released.compareAndSet(false, true)) return
        snapshotHelper.release()
        recording.release()
        runCatching { imageAnalysis?.clearAnalyzer() }
        mainExecutor.execute {
            val toUnbind = synchronized(stateLock) {
                val prev = boundUseCases
                clearBoundUseCasesLocked()
                prev
            }
            if (toUnbind.isNotEmpty()) runCatching { bindBackend.unbindUseCases(cameraProvider, toUnbind) }
            ioExecutor.shutdown()
            analysisExecutor.shutdown()
        }
    }

    companion object {
        val DEFAULT_FACTORY: CameraSessionPipelineFactory =
            CameraSessionPipelineFactory { context, diskProvider, mainExec ->
                CameraXSessionPipeline(context, diskProvider, mainExec)
            }
    }
}
