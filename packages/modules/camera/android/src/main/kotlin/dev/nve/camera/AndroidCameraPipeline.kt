package dev.nve.camera

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.hardware.camera2.CaptureRequest
import android.util.Range
import androidx.annotation.OptIn
import androidx.camera.camera2.interop.Camera2CameraControl
import androidx.camera.camera2.interop.Camera2CameraInfo
import androidx.camera.camera2.interop.Camera2Interop
import androidx.camera.camera2.interop.CaptureRequestOptions
import androidx.camera.camera2.interop.ExperimentalCamera2Interop
import androidx.camera.core.Camera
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
import androidx.camera.video.FileOutputOptions
import androidx.camera.video.Quality
import androidx.camera.video.QualitySelector
import androidx.camera.video.Recorder
import androidx.camera.video.Recording
import androidx.camera.video.VideoCapture
import androidx.camera.video.VideoRecordEvent
import androidx.core.content.ContextCompat
import androidx.lifecycle.LifecycleOwner
import dev.nve.host.WireCodec
import dev.nve.hybrid.CameraDeviceInfo
import dev.nve.hybrid.CameraErrorCode
import dev.nve.hybrid.CameraFlashMode
import dev.nve.hybrid.CameraFormatInfo
import dev.nve.hybrid.CameraPosition
import dev.nve.hybrid.CameraSessionConfig
import dev.nve.hybrid.CameraTorchMode
import dev.nve.hybrid.CameraWhiteBalanceMode
import dev.nve.hybrid.CapturedPhoto
import dev.nve.hybrid.PhotoCaptureFormat
import dev.nve.hybrid.PhotoCaptureOptions
import dev.nve.hybrid.RecordedVideo
import dev.nve.hybrid.RecordingOptions
import java.io.File
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import kotlin.math.roundToInt

/**
 * Hardware capture pipeline abstraction owned by one active camera session.
 *
 * Production uses [CameraXSessionPipeline] (CameraX 1.5.3 + Camera2Interop). Unit tests can inject
 * a lightweight fake factory to test every L4 control, ramp, disk-full guard, and lifecycle path.
 */
interface CameraSessionPipeline {
    fun bind(
        sessionId: Int,
        config: CameraSessionConfig,
        device: CameraDeviceInfo,
        format: CameraFormatInfo?,
        lifecycleOwner: LifecycleOwner?,
        surfaceProvider: Preview.SurfaceProvider?,
        frameCallback: CameraFrameCallback?,
        onDone: (Int) -> Unit,
    )

    fun setSurfaceProvider(provider: Preview.SurfaceProvider?)
    fun setActive(active: Boolean)
    fun setZoom(zoom: Float)
    fun setTorch(mode: CameraTorchMode)
    fun focusPoint(x: Float, y: Float)
    fun setExposureBias(ev: Float)
    fun setManualExposure(iso: Float, durationNs: Long)
    fun setWhiteBalance(mode: CameraWhiteBalanceMode, temperatureK: Float, tint: Float)
    fun set3aLock(lockAf: Boolean, lockAe: Boolean, lockAwb: Boolean)
    fun takePhoto(opts: PhotoCaptureOptions, onDone: (Int, CapturedPhoto?) -> Unit)
    fun startRecording(
        opts: RecordingOptions,
        onProgress: (durationMs: Long, bytesWritten: Long) -> Unit,
        onAutoStoppedDiskFull: (RecordedVideo?) -> Unit,
        onStarted: (Int) -> Unit,
    )

    fun pauseRecording()
    fun resumeRecording()
    fun stopRecording(onDone: (Int, RecordedVideo?) -> Unit)
    fun release()
}

fun interface CameraSessionPipelineFactory {
    fun create(
        context: Context,
        diskSpaceProvider: CameraDiskSpaceProvider,
        mainExecutor: Executor,
    ): CameraSessionPipeline
}

/**
 * Production CameraX 1.5.3 + Camera2Interop capture pipeline.
 *
 * Supports 10-bit HLG (`DynamicRange.HLG_10_BIT`), high-speed FPS targeting via `Camera2Interop`,
 * manual 3A/WB/lock via `Camera2CameraControl`, `ImageCapture` + `ExifInterface`,
 * `VideoCapture<Recorder>` with `StatFs` disk-full auto-stop, and `ImageAnalysis`
 * (`STRATEGY_KEEP_ONLY_LATEST`) backpressure-bounded frame callbacks.
 */
@OptIn(ExperimentalCamera2Interop::class)
class CameraXSessionPipeline(
    context: Context,
    private val diskSpaceProvider: CameraDiskSpaceProvider,
    private val mainExecutor: Executor,
) : CameraSessionPipeline {
    private val appContext: Context = context.applicationContext ?: context
    private val ioExecutor: Executor = Executors.newSingleThreadExecutor()

    private var cameraProvider: ProcessCameraProvider? = null
    private var camera: Camera? = null
    private var preview: Preview? = null
    private var imageCapture: ImageCapture? = null
    private var videoCapture: VideoCapture<Recorder>? = null
    private var imageAnalysis: ImageAnalysis? = null
    private var activeRecording: Recording? = null
    private var pendingStopCallback: ((Int, RecordedVideo?) -> Unit)? = null
    private var recordingOutputPath: String = ""
    private var recordingHasAudio: Boolean = false
    private var recordingWidth: Int = 1920
    private var recordingHeight: Int = 1080
    private var lastSurfaceProvider: Preview.SurfaceProvider? = null
    private var boundDevice: CameraDeviceInfo? = null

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
        boundDevice = device
        lastSurfaceProvider = surfaceProvider
        recordingWidth = format?.videoWidth?.takeIf { it > 0 } ?: 1920
        recordingHeight = format?.videoHeight?.takeIf { it > 0 } ?: 1080

        val owner = lifecycleOwner
        if (owner == null) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code)
            return
        }
        val future = ProcessCameraProvider.getInstance(appContext)
        future.addListener({
            try {
                val provider = future.get()
                cameraProvider = provider
                bindUseCases(provider, owner, sessionId, config, device, format, surfaceProvider, frameCallback)
                onDone(WireCodec.ModStatus.OK.code)
            } catch (_: Throwable) {
                onDone(WireCodec.ModStatus.IO_ERROR.code)
            }
        }, mainExecutor)
    }

    private fun bindUseCases(
        provider: ProcessCameraProvider,
        owner: LifecycleOwner,
        sessionId: Int,
        config: CameraSessionConfig,
        device: CameraDeviceInfo,
        format: CameraFormatInfo?,
        surfaceProvider: Preview.SurfaceProvider?,
        frameCallback: CameraFrameCallback?,
    ) {
        val dynamicRange = if (config.enableHdr && format?.supportsVideoHdr == true) {
            DynamicRange.HLG_10_BIT
        } else {
            DynamicRange.SDR
        }
        val fpsRange = if (config.targetFps.isFinite() && config.targetFps > 0f) {
            val fps = config.targetFps.roundToInt().coerceIn(1, 240)
            Range(fps, fps)
        } else {
            null
        }

        val previewBuilder = Preview.Builder().setDynamicRange(dynamicRange)
        if (fpsRange != null) {
            Camera2Interop.Extender(previewBuilder)
                .setCaptureRequestOption(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, fpsRange)
        }
        val newPreview = previewBuilder.build()
        if (surfaceProvider != null) {
            newPreview.setSurfaceProvider(mainExecutor, surfaceProvider)
        }

        val useCases = ArrayList<UseCase>(4)
        useCases.add(newPreview)

        val newPhoto = if (config.enablePhoto) {
            ImageCapture.Builder()
                .setCaptureMode(ImageCapture.CAPTURE_MODE_MINIMIZE_LATENCY)
                .build()
                .also { useCases.add(it) }
        } else {
            null
        }

        val newVideo = if (config.enableVideo) {
            val recorder = Recorder.Builder()
                .setQualitySelector(QualitySelector.from(Quality.HIGHEST))
                .build()
            VideoCapture.Builder(recorder)
                .setDynamicRange(dynamicRange)
                .build()
                .also { useCases.add(it) }
        } else {
            null
        }

        val newAnalysis = if (config.enableFrameProcessor || frameCallback != null) {
            ImageAnalysis.Builder()
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .build()
                .apply {
                    if (frameCallback != null) {
                        setAnalyzer(ioExecutor) { image ->
                            try {
                                frameCallback.onFrame(sessionId, image)
                            } finally {
                                image.close()
                            }
                        }
                    }
                }
                .also { useCases.add(it) }
        } else {
            null
        }

        val selector = buildCameraSelector(device)
        provider.unbindAll()
        camera = if (config.enableMultiCam && provider.availableConcurrentCameraInfos.isNotEmpty()) {
            val groupBuilder = UseCaseGroup.Builder()
            for (uc in useCases) groupBuilder.addUseCase(uc)
            val primaryCfg = ConcurrentCamera.SingleCameraConfig(selector, groupBuilder.build(), owner)
            val concurrent = provider.bindToLifecycle(listOf(primaryCfg))
            concurrent.cameras.firstOrNull()
        } else {
            provider.bindToLifecycle(owner, selector, *useCases.toTypedArray())
        }
        preview = newPreview
        imageCapture = newPhoto
        videoCapture = newVideo
        imageAnalysis = newAnalysis

        val initialZoom = CameraPolicySupport.clampZoom(config.zoom, device)
        camera?.cameraControl?.setZoomRatio(initialZoom)
        if (device.hasTorch) {
            camera?.cameraControl?.enableTorch(config.torch == CameraTorchMode.On)
        }
    }

    private fun buildCameraSelector(device: CameraDeviceInfo): CameraSelector {
        val builder = CameraSelector.Builder()
        builder.addCameraFilter { infos ->
            val exact = infos.filter { info ->
                runCatching { Camera2CameraInfo.from(info).cameraId == device.id }.getOrDefault(false)
            }
            if (exact.isNotEmpty()) exact else infos
        }
        when (device.position) {
            CameraPosition.Back -> builder.requireLensFacing(CameraSelector.LENS_FACING_BACK)
            CameraPosition.Front -> builder.requireLensFacing(CameraSelector.LENS_FACING_FRONT)
            else -> {}
        }
        return builder.build()
    }

    override fun setSurfaceProvider(provider: Preview.SurfaceProvider?) {
        lastSurfaceProvider = provider
        mainExecutor.execute {
            preview?.setSurfaceProvider(mainExecutor, provider)
        }
    }

    override fun setActive(active: Boolean) {
        if (!active) {
            mainExecutor.execute {
                cameraProvider?.unbindAll()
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
        val action = FocusMeteringAction.Builder(point, FocusMeteringAction.FLAG_AF or FocusMeteringAction.FLAG_AE)
            .build()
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
        val cam = camera ?: return
        val c2 = Camera2CameraControl.from(cam.cameraControl)
        val opts = CaptureRequestOptions.Builder()
            .setCaptureRequestOption(CaptureRequest.CONTROL_AE_MODE, CaptureRequest.CONTROL_AE_MODE_OFF)
            .setCaptureRequestOption(CaptureRequest.SENSOR_SENSITIVITY, iso.roundToInt())
            .setCaptureRequestOption(CaptureRequest.SENSOR_EXPOSURE_TIME, durationNs)
            .build()
        c2.setCaptureRequestOptions(opts)
    }

    override fun setWhiteBalance(mode: CameraWhiteBalanceMode, temperatureK: Float, tint: Float) {
        val cam = camera ?: return
        val c2 = Camera2CameraControl.from(cam.cameraControl)
        val builder = CaptureRequestOptions.Builder()
        when (mode) {
            CameraWhiteBalanceMode.Auto -> {
                builder.setCaptureRequestOption(CaptureRequest.CONTROL_AWB_MODE, CaptureRequest.CONTROL_AWB_MODE_AUTO)
                builder.setCaptureRequestOption(CaptureRequest.CONTROL_AWB_LOCK, false)
                builder.setCaptureRequestOption(
                    CaptureRequest.COLOR_CORRECTION_MODE,
                    CaptureRequest.COLOR_CORRECTION_MODE_FAST,
                )
            }
            CameraWhiteBalanceMode.Locked -> {
                builder.setCaptureRequestOption(CaptureRequest.CONTROL_AWB_LOCK, true)
            }
            CameraWhiteBalanceMode.Manual -> {
                val gains = CameraPolicySupport.kelvinTintToRggbGains(temperatureK, tint)
                builder.setCaptureRequestOption(CaptureRequest.CONTROL_AWB_MODE, CaptureRequest.CONTROL_AWB_MODE_OFF)
                builder.setCaptureRequestOption(
                    CaptureRequest.COLOR_CORRECTION_MODE,
                    CaptureRequest.COLOR_CORRECTION_MODE_TRANSFORM_MATRIX,
                )
                builder.setCaptureRequestOption(CaptureRequest.COLOR_CORRECTION_GAINS, gains)
            }
        }
        c2.setCaptureRequestOptions(builder.build())
    }

    override fun set3aLock(lockAf: Boolean, lockAe: Boolean, lockAwb: Boolean) {
        val cam = camera ?: return
        val c2 = Camera2CameraControl.from(cam.cameraControl)
        val builder = CaptureRequestOptions.Builder()
            .setCaptureRequestOption(CaptureRequest.CONTROL_AE_LOCK, lockAe)
            .setCaptureRequestOption(CaptureRequest.CONTROL_AWB_LOCK, lockAwb)
            .setCaptureRequestOption(
                CaptureRequest.CONTROL_AF_TRIGGER,
                if (lockAf) CaptureRequest.CONTROL_AF_TRIGGER_START else CaptureRequest.CONTROL_AF_TRIGGER_CANCEL,
            )
        if (!lockAe) {
            builder.setCaptureRequestOption(CaptureRequest.CONTROL_AE_MODE, CaptureRequest.CONTROL_AE_MODE_ON)
        }
        if (!lockAwb) {
            builder.setCaptureRequestOption(CaptureRequest.CONTROL_AWB_MODE, CaptureRequest.CONTROL_AWB_MODE_AUTO)
        }
        c2.setCaptureRequestOptions(builder.build())
    }

    override fun takePhoto(opts: PhotoCaptureOptions, onDone: (Int, CapturedPhoto?) -> Unit) {
        if (opts.format != PhotoCaptureFormat.Jpeg) {
            // CameraX ImageCapture produces JPEG; report RAW/ProRAW/HEIF honestly as unsupported.
            onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
            return
        }
        val capture = imageCapture
        if (capture == null) {
            onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
            return
        }
        capture.flashMode = when (opts.flash) {
            CameraFlashMode.Off -> ImageCapture.FLASH_MODE_OFF
            CameraFlashMode.On -> ImageCapture.FLASH_MODE_ON
            CameraFlashMode.Auto -> ImageCapture.FLASH_MODE_AUTO
        }
        val outFile = opts.outputPath?.takeIf { it.isNotBlank() }?.let { File(it) }
            ?: File(appContext.cacheDir, "nve_camera_${System.nanoTime()}.jpg")
        outFile.parentFile?.mkdirs()
        val outputOptions = ImageCapture.OutputFileOptions.Builder(outFile).build()
        capture.takePicture(
            outputOptions,
            ioExecutor,
            object : ImageCapture.OnImageSavedCallback {
                override fun onImageSaved(outputFileResults: ImageCapture.OutputFileResults) {
                    val exif = CameraPolicySupport.extractPhotoExif(outFile)
                    if (!opts.preserveExif) {
                        CameraPolicySupport.stripExifPreservingOrientation(outFile)
                    }
                    onDone(
                        WireCodec.ModStatus.OK.code,
                        CapturedPhoto(
                            filePath = outFile.absolutePath,
                            width = exif.width,
                            height = exif.height,
                            orientationDeg = exif.orientationDeg,
                            isMirrored = exif.isMirrored || boundDevice?.position == CameraPosition.Front,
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

    @SuppressLint("MissingPermission")
    override fun startRecording(
        opts: RecordingOptions,
        onProgress: (durationMs: Long, bytesWritten: Long) -> Unit,
        onAutoStoppedDiskFull: (RecordedVideo?) -> Unit,
        onStarted: (Int) -> Unit,
    ) {
        val vc = videoCapture
        if (vc == null) {
            onStarted(WireCodec.ModStatus.UNSUPPORTED.code)
            return
        }
        val outFile = File(opts.outputPath)
        outFile.parentFile?.mkdirs()
        val fileOptionsBuilder = FileOutputOptions.Builder(outFile)
        if (opts.maxFileSizeBytes > 0L) {
            fileOptionsBuilder.setFileSizeLimit(opts.maxFileSizeBytes)
        }
        if (opts.maxDurationMs > 0L) {
            fileOptionsBuilder.setDurationLimitMillis(opts.maxDurationMs)
        }
        var pending = vc.output.prepareRecording(appContext, fileOptionsBuilder.build())
        val hasAudioPerm = ContextCompat.checkSelfPermission(appContext, Manifest.permission.RECORD_AUDIO) ==
            PackageManager.PERMISSION_GRANTED
        if (opts.enableAudio && hasAudioPerm) {
            pending = pending.withAudioEnabled()
        }
        recordingOutputPath = outFile.absolutePath
        recordingHasAudio = opts.enableAudio && hasAudioPerm
        var startedNotified = false
        var diskFullTriggered = false

        activeRecording = pending.start(ioExecutor) { event ->
            when (event) {
                is VideoRecordEvent.Start -> {
                    if (!startedNotified) {
                        startedNotified = true
                        onStarted(WireCodec.ModStatus.OK.code)
                    }
                }
                is VideoRecordEvent.Status -> {
                    val durationMs = event.recordingStats.recordedDurationNanos / 1_000_000L
                    val bytesWritten = event.recordingStats.numBytesRecorded
                    onProgress(durationMs, bytesWritten)
                    val free = diskSpaceProvider.availableBytes(outFile.parentFile ?: outFile)
                    if (!diskFullTriggered && free < CameraPolicySupport.minStopDiskBytes) {
                        diskFullTriggered = true
                        activeRecording?.stop()
                    }
                }
                is VideoRecordEvent.Finalize -> {
                    activeRecording = null
                    val stats = event.recordingStats
                    val video = RecordedVideo(
                        filePath = recordingOutputPath,
                        durationMs = stats.recordedDurationNanos / 1_000_000L,
                        bytesWritten = stats.numBytesRecorded,
                        width = recordingWidth,
                        height = recordingHeight,
                        hasAudio = recordingHasAudio,
                    )
                    val stopCb = pendingStopCallback
                    pendingStopCallback = null
                    if (diskFullTriggered) {
                        onAutoStoppedDiskFull(video)
                        stopCb?.invoke(WireCodec.ModStatus.OK.code, video)
                    } else if (event.hasError() && event.error != VideoRecordEvent.Finalize.ERROR_FILE_SIZE_LIMIT_REACHED &&
                        event.error != VideoRecordEvent.Finalize.ERROR_DURATION_LIMIT_REACHED
                    ) {
                        if (!startedNotified) {
                            startedNotified = true
                            onStarted(WireCodec.ModStatus.IO_ERROR.code)
                        }
                        stopCb?.invoke(WireCodec.ModStatus.IO_ERROR.code, null)
                    } else {
                        stopCb?.invoke(WireCodec.ModStatus.OK.code, video)
                    }
                }
            }
        }
        if (!startedNotified) {
            startedNotified = true
            onStarted(WireCodec.ModStatus.OK.code)
        }
    }

    override fun pauseRecording() {
        activeRecording?.pause()
    }

    override fun resumeRecording() {
        activeRecording?.resume()
    }

    override fun stopRecording(onDone: (Int, RecordedVideo?) -> Unit) {
        val rec = activeRecording
        if (rec == null) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
            return
        }
        pendingStopCallback = onDone
        rec.stop()
    }

    override fun release() {
        activeRecording?.stop()
        activeRecording = null
        imageAnalysis?.clearAnalyzer()
        mainExecutor.execute {
            cameraProvider?.unbindAll()
            camera = null
            preview = null
            imageCapture = null
            videoCapture = null
            imageAnalysis = null
        }
    }

    companion object {
        val DEFAULT_FACTORY: CameraSessionPipelineFactory =
            CameraSessionPipelineFactory { context, diskProvider, mainExec ->
                CameraXSessionPipeline(context, diskProvider, mainExec)
            }
    }
}
