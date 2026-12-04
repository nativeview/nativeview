package io.github.nativeview.camera

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.hardware.camera2.CaptureRequest
import androidx.annotation.OptIn
import androidx.camera.camera2.interop.Camera2CameraInfo
import androidx.camera.camera2.interop.Camera2Interop
import androidx.camera.camera2.interop.ExperimentalCamera2Interop
import androidx.camera.core.Camera
import androidx.camera.core.CameraInfo
import androidx.camera.core.CameraSelector
import androidx.camera.core.ConcurrentCamera
import androidx.camera.core.DynamicRange
import androidx.camera.core.FocusMeteringAction
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageCapture
import androidx.camera.core.ImageCaptureException
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceOrientedMeteringPointFactory
import androidx.camera.core.UseCase
import androidx.camera.core.UseCaseGroup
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
import io.github.nativeview.hybrid.CameraFlashMode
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
class CameraXSessionPipeline(
    context: Context,
    private val diskSpaceProvider: CameraDiskSpaceProvider,
    private val mainExecutor: Executor,
) : CameraSessionPipeline {

    private data class BindSpec(
        val sessionId: Int,
        val config: CameraSessionConfig,
        val device: CameraDeviceInfo,
        val format: CameraFormatInfo?,
        val owner: LifecycleOwner,
    )

    private val appContext: Context = context.applicationContext ?: context
    private val ioExecutor: ExecutorService = Executors.newSingleThreadExecutor { r ->
        Thread(r, "nv-camera-pipeline-io").apply { isDaemon = true }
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
    private var lastBindSpec: BindSpec? = null
    private var lastSurfaceProvider: Preview.SurfaceProvider? = null
    private var lastFrameCallback: CameraFrameCallback? = null
    private var boundDevice: CameraDeviceInfo? = null
    private var photoJpegQuality: Int = CameraPolicySupport.DEFAULT_JPEG_QUALITY
    private var videoBitrateBps: Int = 0
    private var recordingOutputPath: String = ""
    private var recordingHasAudio: Boolean = false
    private var recordingWidth: Int = 1920
    private var recordingHeight: Int = 1080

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
        synchronized(stateLock) {
            boundDevice = device
            lastSurfaceProvider = surfaceProvider
            lastFrameCallback = frameCallback
            lastBindSpec = BindSpec(sessionId, config, device, format, owner)
            sessionActive = config.active
            if (!config.active) snapshotHelper.clearCachedFrame()
            recordingWidth = format?.videoWidth?.takeIf { it > 0 } ?: 1920
            recordingHeight = format?.videoHeight?.takeIf { it > 0 } ?: 1080
        }
        val future = ProcessCameraProvider.getInstance(appContext)
        future.addListener({
            if (released.get()) {
                onDone(WireCodec.ModStatus.CANCELLED.code)
                return@addListener
            }
            try {
                val provider = future.get()
                if (released.get()) {
                    onDone(WireCodec.ModStatus.CANCELLED.code)
                    return@addListener
                }
                cameraProvider = provider
                val (spec, jpegQ, bitrate) = synchronized(stateLock) {
                    Triple(lastBindSpec, photoJpegQuality, videoBitrateBps)
                }
                if (spec == null || released.get()) {
                    onDone(WireCodec.ModStatus.CANCELLED.code)
                    return@addListener
                }
                if (spec.config.active) bindUseCasesOnMain(provider, spec, jpegQ, bitrate)
                onDone(WireCodec.ModStatus.OK.code)
            } catch (_: Throwable) {
                onDone(WireCodec.ModStatus.IO_ERROR.code)
            }
        }, mainExecutor)
    }

    private fun bindUseCasesOnMain(
        provider: ProcessCameraProvider,
        spec: BindSpec,
        jpegQuality: Int,
        bitrateBps: Int,
    ) {
        val (surfaceProv, frameCb, prevUseCases) = synchronized(stateLock) {
            Triple(lastSurfaceProvider, lastFrameCallback, boundUseCases)
        }
        if (prevUseCases.isNotEmpty()) {
            provider.unbind(*prevUseCases.toTypedArray())
        }
        val config = spec.config
        val device = spec.device
        val format = spec.format
        val dynamicRange = if (config.enableHdr && format?.supportsVideoHdr == true) {
            DynamicRange.HLG_10_BIT
        } else {
            DynamicRange.SDR
        }
        val selector = CameraXUseCaseHelpers.buildCameraSelector(device)
        val fpsRange = CameraXUseCaseHelpers.validatedFpsRange(appContext, device.id, config.targetFps)
        val previewSelector = CameraXUseCaseHelpers.buildResolutionSelector(format?.videoWidth, format?.videoHeight)

        val previewBuilder = Preview.Builder()
            .setDynamicRange(dynamicRange)
            .setResolutionSelector(previewSelector)
        if (fpsRange != null) {
            Camera2Interop.Extender(previewBuilder)
                .setCaptureRequestOption(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, fpsRange)
        }
        val newPreview = previewBuilder.build()
        if (surfaceProv != null) newPreview.setSurfaceProvider(mainExecutor, surfaceProv)

        val useCases = ArrayList<UseCase>(4)
        useCases.add(newPreview)

        val newPhoto = if (config.enablePhoto) {
            CameraXUseCaseHelpers.buildImageCapture(
                provider = provider,
                selector = selector,
                config = config,
                format = format,
                isSdr = dynamicRange == DynamicRange.SDR,
                jpegQuality = jpegQuality,
            ).also { useCases.add(it) }
        } else {
            null
        }

        val newVideo = if (config.enableVideo) {
            val recBuilder = Recorder.Builder().setQualitySelector(CameraXUseCaseHelpers.buildQualitySelector(format))
            if (bitrateBps > 0) recBuilder.setTargetVideoEncodingBitRate(bitrateBps)
            VideoCapture.Builder(recBuilder.build()).setDynamicRange(dynamicRange).build().also { useCases.add(it) }
        } else {
            null
        }

        val newAnalysis = if (config.enableFrameProcessor || frameCb != null || !snapshotHelper.hasPreviewView()) {
            ImageAnalysis.Builder()
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .setResolutionSelector(previewSelector)
                .build()
                .apply { attachAnalyzer(this, spec.sessionId, frameCb) }
                .also { useCases.add(it) }
        } else {
            null
        }

        val boundCam = bindSingleOrConcurrent(provider, spec.owner, selector, device.id, config.enableMultiCam, useCases)
        synchronized(stateLock) {
            camera = boundCam
            preview = newPreview
            imageCapture = newPhoto
            videoCapture = newVideo
            imageAnalysis = newAnalysis
            boundUseCases = useCases.toList()
            photoJpegQuality = jpegQuality
            videoBitrateBps = bitrateBps
        }

        boundCam?.cameraControl?.setZoomRatio(CameraPolicySupport.clampZoom(config.zoom, device))
        if (device.hasTorch) boundCam?.cameraControl?.enableTorch(config.torch == CameraTorchMode.On)
        if (boundCam != null) synchronized(stateLock) { controls3a.applyMergedLocked(boundCam) }
    }

    private fun cameraIdOf(info: CameraInfo): String? =
        runCatching { Camera2CameraInfo.from(info).cameraId }.getOrNull()

    private fun bindSingleOrConcurrent(
        provider: ProcessCameraProvider,
        owner: LifecycleOwner,
        primarySelector: CameraSelector,
        primaryDeviceId: String,
        enableMultiCam: Boolean,
        useCases: MutableList<UseCase>,
    ): Camera? {
        if (enableMultiCam) {
            val pair = provider.availableConcurrentCameraInfos.firstOrNull { infos ->
                infos.size >= 2 && infos.any { cameraIdOf(it) == primaryDeviceId }
            } ?: provider.availableConcurrentCameraInfos.firstOrNull { it.size >= 2 }
            val sibling = pair?.firstOrNull { cameraIdOf(it) != primaryDeviceId }
            if (sibling != null) {
                val secondaryPreview = Preview.Builder().build()
                val primaryGroup = UseCaseGroup.Builder().apply { useCases.forEach(::addUseCase) }.build()
                val secondaryGroup = UseCaseGroup.Builder().addUseCase(secondaryPreview).build()
                val configs = listOf(
                    ConcurrentCamera.SingleCameraConfig(primarySelector, primaryGroup, owner),
                    ConcurrentCamera.SingleCameraConfig(sibling.cameraSelector, secondaryGroup, owner),
                )
                val bound = provider.bindToLifecycle(configs)
                useCases.add(secondaryPreview)
                return bound.cameras.firstOrNull()
            }
        }
        return provider.bindToLifecycle(owner, primarySelector, *useCases.toTypedArray())
    }

    private fun attachAnalyzer(analysis: ImageAnalysis, sessionId: Int, callback: CameraFrameCallback?) {
        analysis.setAnalyzer(ioExecutor) { image ->
            try {
                if (sessionActive) snapshotHelper.updateFromImageProxy(image)
                callback?.onFrame(sessionId, image)
            } finally {
                image.close()
            }
        }
    }

    override fun setSurfaceProvider(provider: Preview.SurfaceProvider?) {
        synchronized(stateLock) { lastSurfaceProvider = provider }
        mainExecutor.execute {
            if (!released.get()) preview?.setSurfaceProvider(mainExecutor, provider)
        }
    }

    override fun setPreviewView(view: PreviewView?) = snapshotHelper.setPreviewView(view)

    override fun setFrameCallback(callback: CameraFrameCallback?) {
        val (analysis, sid) = synchronized(stateLock) {
            lastFrameCallback = callback
            imageAnalysis to (lastBindSpec?.sessionId ?: 0)
        }
        if (analysis == null) return
        if (!released.get()) attachAnalyzer(analysis, sid, callback) else analysis.clearAnalyzer()
    }

    override fun setActive(active: Boolean) {
        sessionActive = active
        if (!active) snapshotHelper.clearCachedFrame()
        mainExecutor.execute {
            if (released.get()) return@execute
            val provider = cameraProvider ?: return@execute
            if (!active) {
                snapshotHelper.clearCachedFrame()
                val toUnbind = synchronized(stateLock) {
                    val prev = boundUseCases
                    boundUseCases = emptyList()
                    camera = null
                    prev
                }
                if (toUnbind.isNotEmpty()) provider.unbind(*toUnbind.toTypedArray())
            } else {
                val (spec, jpegQ, bitrate) = synchronized(stateLock) {
                    if (camera != null) return@execute
                    Triple(lastBindSpec, photoJpegQuality, videoBitrateBps)
                }
                if (spec != null) runCatching { bindUseCasesOnMain(provider, spec, jpegQ, bitrate) }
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
            cap.flashMode = when (opts.flash) {
                CameraFlashMode.Off -> ImageCapture.FLASH_MODE_OFF
                CameraFlashMode.On -> ImageCapture.FLASH_MODE_ON
                CameraFlashMode.Auto -> ImageCapture.FLASH_MODE_AUTO
            }
            val outFile = opts.outputPath?.takeIf { it.isNotBlank() }?.let { File(it) }
                ?: File(appContext.cacheDir, "nv_camera_${System.nanoTime()}.jpg")
            outFile.parentFile?.mkdirs()
            val isFront = synchronized(stateLock) { boundDevice?.position == CameraPosition.Front }
            val meta = ImageCapture.Metadata().apply { isReversedHorizontal = isFront }
            val outputOptions = ImageCapture.OutputFileOptions.Builder(outFile).setMetadata(meta).build()
            cap.takePicture(
                outputOptions,
                ioExecutor,
                object : ImageCapture.OnImageSavedCallback {
                    override fun onImageSaved(outputFileResults: ImageCapture.OutputFileResults) {
                        val exif = CameraPolicySupport.extractPhotoExif(outFile)
                        if (!opts.preserveExif) CameraPolicySupport.stripExifPreservingOrientation(outFile)
                        onDone(
                            WireCodec.ModStatus.OK.code,
                            CapturedPhoto(
                                filePath = outFile.absolutePath,
                                width = exif.width,
                                height = exif.height,
                                orientationDeg = exif.orientationDeg,
                                isMirrored = exif.isMirrored || isFront,
                                timestampNs = System.nanoTime(),
                                rawFilePath = null,
                                iso = if (opts.preserveExif) exif.iso else 0f,
                                exposureDurationNs = if (opts.preserveExif) exif.exposureDurationNs else 0L,
                                apertureFNumber = if (opts.preserveExif) exif.apertureFNumber else 0f,
                                focalLengthMm = if (opts.preserveExif) exif.focalLengthMm else 0f,
                            ),
                        )
                    }

                    override fun onError(exception: ImageCaptureException) {
                        onDone(WireCodec.ModStatus.IO_ERROR.code, null)
                    }
                },
            )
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
                    val (spec, jpegQ) = synchronized(stateLock) { lastBindSpec to photoJpegQuality }
                    if (provider != null && spec != null && !released.get()) {
                        runCatching { bindUseCasesOnMain(provider, spec, jpegQ, reqBitrate) }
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
                boundUseCases = emptyList()
                camera = null
                preview = null
                imageCapture = null
                videoCapture = null
                imageAnalysis = null
                prev
            }
            if (toUnbind.isNotEmpty()) runCatching { cameraProvider?.unbind(*toUnbind.toTypedArray()) }
            ioExecutor.shutdown()
        }
    }

    companion object {
        val DEFAULT_FACTORY: CameraSessionPipelineFactory =
            CameraSessionPipelineFactory { context, diskProvider, mainExec ->
                CameraXSessionPipeline(context, diskProvider, mainExec)
            }
    }
}
