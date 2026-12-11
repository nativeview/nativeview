package io.github.nativeview.camera

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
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
import androidx.camera.video.FileOutputOptions
import androidx.camera.video.Recorder
import androidx.camera.video.Recording
import androidx.camera.video.VideoCapture
import androidx.camera.video.VideoRecordEvent
import androidx.core.content.ContextCompat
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
import java.io.File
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
    private val diskSpaceProvider: CameraDiskSpaceProvider,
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
    private val controls3a = CameraX3aController()
    private val snapshotHelper = CameraXSnapshotHelper(appContext, mainExecutor, ioExecutor, released)

    @Volatile private var cameraProvider: ProcessCameraProvider? = null
    @Volatile private var camera: Camera? = null
    @Volatile private var preview: Preview? = null
    @Volatile private var imageCapture: ImageCapture? = null
    @Volatile private var videoCapture: VideoCapture<Recorder>? = null
    @Volatile private var imageAnalysis: ImageAnalysis? = null
    @Volatile private var activeRecording: Recording? = null
    @Volatile private var pendingStopCallback: ((Int, RecordedVideo?) -> Unit)? = null
    @Volatile private var sessionActive: Boolean = false

    private var boundUseCases: List<UseCase> = emptyList()
    private var lastBindSpec: CameraXBindSpec? = null
    private var lastSurfaceProvider: Preview.SurfaceProvider? = null
    private var lastFrameCallback: CameraFrameCallback? = null
    private var surfaceProviderVersion: Int = 0
    private var frameCallbackVersion: Int = 0
    private var boundDevice: CameraDeviceInfo? = null
    private var photoJpegQuality: Int = CameraPolicySupport.DEFAULT_JPEG_QUALITY
    private var videoBitrateBps: Int = 0
    private var recordingOutputPath: String = ""
    private var recordingHasAudio: Boolean = false
    private var recordingWidth: Int = 1920
    private var recordingHeight: Int = 1080

    override val isActive: Boolean get() = synchronized(stateLock) { sessionActive }

    internal val boundDeviceForTest: CameraDeviceInfo? get() = synchronized(stateLock) { boundDevice }
    internal val isSessionActiveForTest: Boolean get() = isActive
    internal val recordingDimsForTest: Pair<Int, Int> get() = synchronized(stateLock) { recordingWidth to recordingHeight }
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
        if (released.get()) {
            onDone(WireCodec.ModStatus.CANCELLED.code)
            return
        }
        val owner = lifecycleOwner
        if (owner == null) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code)
            return
        }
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
                    val effectiveSurface = synchronized(stateLock) {
                        if (surfaceProviderVersion != startSurfVer) lastSurfaceProvider else surfaceProvider
                    }
                    val effectiveFrameCb = synchronized(stateLock) {
                        if (frameCallbackVersion != startFrameVer) lastFrameCallback else frameCallback
                    }
                    val (jpegQ, bitrate) = synchronized(stateLock) { photoJpegQuality to videoBitrateBps }
                    if (nextSpec.config.active) {
                        bindUseCasesOnMain(provider, nextSpec, effectiveSurface, effectiveFrameCb, jpegQ, bitrate, startSurfVer, startFrameVer)
                    } else {
                        val prevUseCases = synchronized(stateLock) { boundUseCases }
                        if (prevUseCases.isNotEmpty()) bindBackend.unbindUseCases(provider, prevUseCases)
                        synchronized(stateLock) {
                            clearBoundUseCasesLocked()
                            commitSpecLocked(nextSpec, effectiveSurface, effectiveFrameCb, startSurfVer, startFrameVer, active = false)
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

    private fun commitSpecLocked(
        spec: CameraXBindSpec,
        surfaceProv: Preview.SurfaceProvider?,
        frameCb: CameraFrameCallback?,
        expectedSurfVer: Int,
        expectedFrameVer: Int,
        active: Boolean,
    ) {
        boundDevice = spec.device
        lastBindSpec = spec
        if (expectedSurfVer < 0 || surfaceProviderVersion == expectedSurfVer) lastSurfaceProvider = surfaceProv
        if (expectedFrameVer < 0 || frameCallbackVersion == expectedFrameVer) lastFrameCallback = frameCb
        sessionActive = active
        recordingWidth = spec.format?.videoWidth?.takeIf { it > 0 } ?: 1920
        recordingHeight = spec.format?.videoHeight?.takeIf { it > 0 } ?: 1080
    }

    private fun applyBoundControls(boundCam: Camera?, spec: CameraXBindSpec) {
        boundCam?.cameraControl?.setZoomRatio(CameraPolicySupport.clampZoom(spec.config.zoom, spec.device))
        if (spec.device.hasTorch) boundCam?.cameraControl?.enableTorch(spec.config.torch == CameraTorchMode.On)
        if (boundCam != null) synchronized(stateLock) { controls3a.applyMergedLocked(boundCam) }
    }

    private fun bindUseCasesOnMain(
        provider: ProcessCameraProvider?,
        spec: CameraXBindSpec,
        surfaceProv: Preview.SurfaceProvider?,
        frameCb: CameraFrameCallback?,
        jpegQuality: Int,
        bitrateBps: Int,
        expectedSurfVer: Int = -1,
        expectedFrameVer: Int = -1,
    ) {
        var prevSpec: CameraXBindSpec? = null
        var prevActive = false
        var prevSurface: Preview.SurfaceProvider? = null
        var prevFrameCb: CameraFrameCallback? = null
        var prevUseCases: List<UseCase> = emptyList()
        var prevJpegQ = CameraPolicySupport.DEFAULT_JPEG_QUALITY
        var prevBitrate = 0
        synchronized(stateLock) {
            prevSpec = lastBindSpec
            prevActive = sessionActive
            prevSurface = lastSurfaceProvider
            prevFrameCb = lastFrameCallback
            prevUseCases = boundUseCases
            prevJpegQ = photoJpegQuality
            prevBitrate = videoBitrateBps
        }
        var unboundPrev = false
        val bound = try {
            bindBackend.bindUseCases(
                provider = provider,
                appContext = appContext,
                mainExecutor = mainExecutor,
                spec = spec,
                surfaceProvider = surfaceProv,
                frameCallback = frameCb,
                hasPreviewView = snapshotHelper.hasPreviewView(),
                jpegQuality = jpegQuality,
                bitrateBps = bitrateBps,
                prevUseCases = prevUseCases,
                attachAnalyzer = ::attachAnalyzer,
                onBeforeUnbind = { unboundPrev = true },
            )
        } catch (t: Throwable) {
            if (unboundPrev) {
                val restoreSpec = prevSpec
                val restored = if (restoreSpec != null && prevActive && !released.get()) {
                    runCatching {
                        bindBackend.bindUseCases(
                            provider, appContext, mainExecutor, restoreSpec, prevSurface, prevFrameCb,
                            snapshotHelper.hasPreviewView(), prevJpegQ, prevBitrate, emptyList(), ::attachAnalyzer, {},
                        )
                    }.getOrNull()
                } else {
                    null
                }
                if (restored != null) {
                    synchronized(stateLock) {
                        applyBoundStateLocked(restored)
                        sessionActive = true
                    }
                    runCatching { applyBoundControls(restored.camera, restoreSpec!!) }
                } else {
                    synchronized(stateLock) {
                        clearBoundUseCasesLocked()
                        sessionActive = false
                    }
                    snapshotHelper.clearCachedFrame()
                }
            }
            throw t
        }
        if (released.get()) {
            runCatching { bindBackend.unbindUseCases(provider, bound.boundUseCases) }
            return
        }
        synchronized(stateLock) {
            applyBoundStateLocked(bound)
            photoJpegQuality = jpegQuality
            videoBitrateBps = bitrateBps
            commitSpecLocked(spec, surfaceProv, frameCb, expectedSurfVer, expectedFrameVer, active = true)
        }
        runCatching { applyBoundControls(bound.camera, spec) }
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
            val provider = cameraProvider ?: return@execute
            if (!active) {
                snapshotHelper.clearCachedFrame()
                val toUnbind = synchronized(stateLock) {
                    val prev = boundUseCases
                    clearBoundUseCasesLocked()
                    prev
                }
                if (toUnbind.isNotEmpty()) bindBackend.unbindUseCases(provider, toUnbind)
            } else {
                var spec: CameraXBindSpec? = null
                var surf: Preview.SurfaceProvider? = null
                var frameCb: CameraFrameCallback? = null
                var jpegQ = CameraPolicySupport.DEFAULT_JPEG_QUALITY
                var bitrate = 0
                synchronized(stateLock) {
                    if (camera != null) return@execute
                    spec = lastBindSpec
                    surf = lastSurfaceProvider
                    frameCb = lastFrameCallback
                    jpegQ = photoJpegQuality
                    bitrate = videoBitrateBps
                }
                if (spec != null) {
                    runCatching { bindUseCasesOnMain(provider, spec!!, surf, frameCb, jpegQ, bitrate) }
                }
            }
        }
    }

    override fun setZoom(zoom: Float) {
        camera?.cameraControl?.setZoomRatio(zoom)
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
            val isFront = synchronized(stateLock) { boundDevice?.position == CameraPosition.Front }
            CameraXUseCaseHelpers.executeImageCapture(appContext, ioExecutor, cap, opts, isFront, onDone)
        }
        val isRecording = synchronized(stateLock) { activeRecording != null }
        if (reqQuality != curQuality && !isRecording) {
            mainExecutor.execute {
                val provider = cameraProvider
                val (spec, oldPhoto, recordingNow) = synchronized(stateLock) {
                    Triple(lastBindSpec, imageCapture, activeRecording != null)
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
        val isFront = synchronized(stateLock) { boundDevice?.position == CameraPosition.Front }
        snapshotHelper.takeSnapshot(opts, isFront, onDone)
    }

    @SuppressLint("MissingPermission")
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
        val startWithVc: (VideoCapture<Recorder>) -> Unit = { vc ->
            try {
                val outFile = File(opts.outputPath)
                outFile.parentFile?.mkdirs()
                val fileOptionsBuilder = FileOutputOptions.Builder(outFile)
                if (opts.maxFileSizeBytes > 0L) fileOptionsBuilder.setFileSizeLimit(opts.maxFileSizeBytes)
                if (opts.maxDurationMs > 0L) fileOptionsBuilder.setDurationLimitMillis(opts.maxDurationMs)
                var pending = vc.output.prepareRecording(appContext, fileOptionsBuilder.build())
                val hasAudioPerm = ContextCompat.checkSelfPermission(appContext, Manifest.permission.RECORD_AUDIO) ==
                    PackageManager.PERMISSION_GRANTED
                if (opts.enableAudio && hasAudioPerm) pending = pending.withAudioEnabled()
                synchronized(stateLock) {
                    recordingOutputPath = outFile.absolutePath
                    recordingHasAudio = opts.enableAudio && hasAudioPerm
                }
                val diskFullTriggered = AtomicBoolean(false)
                val finalized = AtomicBoolean(false)
                val rec = pending.start(ioExecutor) { event ->
                    when (event) {
                        is VideoRecordEvent.Start -> notifyStarted(WireCodec.ModStatus.OK.code)
                        is VideoRecordEvent.Status -> {
                            onProgress(
                                event.recordingStats.recordedDurationNanos / 1_000_000L,
                                event.recordingStats.numBytesRecorded,
                            )
                            val free = diskSpaceProvider.availableBytes(outFile.parentFile ?: File("."))
                            if (free != null && free < CameraPolicySupport.minStopDiskBytes &&
                                diskFullTriggered.compareAndSet(false, true)
                            ) {
                                activeRecording?.stop()
                            }
                        }
                        is VideoRecordEvent.Finalize -> {
                            val stopCb: ((Int, RecordedVideo?) -> Unit)?
                            val video: RecordedVideo
                            synchronized(stateLock) {
                                finalized.set(true)
                                activeRecording = null
                                stopCb = pendingStopCallback
                                pendingStopCallback = null
                                val stats = event.recordingStats
                                video = RecordedVideo(
                                    filePath = recordingOutputPath,
                                    durationMs = stats.recordedDurationNanos / 1_000_000L,
                                    bytesWritten = stats.numBytesRecorded,
                                    width = recordingWidth,
                                    height = recordingHeight,
                                    hasAudio = recordingHasAudio,
                                )
                            }
                            val fatal = event.hasError() &&
                                event.error != VideoRecordEvent.Finalize.ERROR_FILE_SIZE_LIMIT_REACHED &&
                                event.error != VideoRecordEvent.Finalize.ERROR_DURATION_LIMIT_REACHED
                            notifyStarted(if (fatal) WireCodec.ModStatus.IO_ERROR.code else WireCodec.ModStatus.OK.code)
                            when {
                                diskFullTriggered.get() -> {
                                    onAutoStoppedDiskFull(video)
                                    stopCb?.invoke(WireCodec.ModStatus.OK.code, video)
                                }
                                stopCb != null -> stopCb.invoke(
                                    if (fatal) WireCodec.ModStatus.IO_ERROR.code else WireCodec.ModStatus.OK.code,
                                    if (fatal) null else video,
                                )
                                else -> onRecordingFinalized()
                            }
                        }
                    }
                }
                synchronized(stateLock) {
                    if (!finalized.get() && !released.get()) activeRecording = rec else runCatching { rec.stop() }
                }
            } catch (_: Throwable) {
                notifyStarted(WireCodec.ModStatus.IO_ERROR.code)
            }
        }
        val curBitrate = synchronized(stateLock) { videoBitrateBps }
        if (reqBitrate > 0 && reqBitrate != curBitrate) {
            mainExecutor.execute {
                try {
                    val provider = cameraProvider
                    var spec: CameraXBindSpec? = null
                    var surf: Preview.SurfaceProvider? = null
                    var frameCb: CameraFrameCallback? = null
                    var jpegQ = CameraPolicySupport.DEFAULT_JPEG_QUALITY
                    synchronized(stateLock) {
                        spec = lastBindSpec
                        surf = lastSurfaceProvider
                        frameCb = lastFrameCallback
                        jpegQ = photoJpegQuality
                    }
                    if (provider != null && spec != null && !released.get()) {
                        runCatching { bindUseCasesOnMain(provider, spec!!, surf, frameCb, jpegQ, reqBitrate) }
                    }
                    val vc = videoCapture
                    if (vc == null || released.get()) notifyStarted(WireCodec.ModStatus.UNSUPPORTED.code) else startWithVc(vc)
                } catch (_: Throwable) {
                    notifyStarted(WireCodec.ModStatus.IO_ERROR.code)
                }
            }
        } else {
            val vc = videoCapture
            if (vc == null || released.get()) notifyStarted(WireCodec.ModStatus.UNSUPPORTED.code) else startWithVc(vc)
        }
    }

    override fun pauseRecording() { activeRecording?.pause() }
    override fun resumeRecording() { activeRecording?.resume() }

    override fun stopRecording(onDone: (Int, RecordedVideo?) -> Unit) {
        val rec = synchronized(stateLock) {
            val cur = activeRecording ?: return onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
            pendingStopCallback = onDone
            cur
        }
        rec.stop()
    }

    override fun release() {
        if (!released.compareAndSet(false, true)) return
        snapshotHelper.release()
        val rec: Recording?
        val analysis: ImageAnalysis?
        val stopCb: ((Int, RecordedVideo?) -> Unit)?
        synchronized(stateLock) {
            rec = activeRecording
            activeRecording = null
            analysis = imageAnalysis
            stopCb = pendingStopCallback
            pendingStopCallback = null
        }
        runCatching { rec?.stop() }
        runCatching { analysis?.clearAnalyzer() }
        stopCb?.invoke(WireCodec.ModStatus.IO_ERROR.code, null)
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
