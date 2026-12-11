package io.github.nativeview.camera

import android.content.Context
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.params.RggbChannelVector
import android.util.Range
import android.util.Size
import androidx.annotation.OptIn
import androidx.camera.camera2.interop.Camera2CameraControl
import androidx.camera.camera2.interop.Camera2CameraInfo
import androidx.camera.camera2.interop.Camera2Interop
import androidx.camera.camera2.interop.CaptureRequestOptions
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
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.video.FallbackStrategy
import androidx.camera.video.Quality
import androidx.camera.video.QualitySelector
import androidx.camera.video.Recorder
import androidx.camera.video.VideoCapture
import androidx.lifecycle.LifecycleOwner
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraFlashMode
import io.github.nativeview.hybrid.CameraFormatInfo
import io.github.nativeview.hybrid.CameraPhotoQualityPrioritization
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.CapturedPhoto
import io.github.nativeview.hybrid.PhotoCaptureOptions
import java.io.File
import java.util.concurrent.Executor
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * Persistent merged Camera2 3A / White-Balance / Manual-Exposure controller.
 *
 * Keeps manual ISO/shutter, WB gains, and AE/AWB locks in one combined `CaptureRequestOptions`
 * snapshot so setting white balance never clobbers manual exposure and `set3aLock` never wipes
 * manual controls. AF lock uses one-shot `FocusMeteringAction` (never repeating `CONTROL_AF_TRIGGER`).
 */
@OptIn(ExperimentalCamera2Interop::class)
internal class CameraX3aController {
    private var manualExposureIso: Int? = null
    private var manualExposureDurationNs: Long? = null
    private var wbMode: CameraWhiteBalanceMode = CameraWhiteBalanceMode.Auto
    private var wbGains: RggbChannelVector? = null
    private var aeLocked: Boolean = false
    private var awbLocked: Boolean = false

    fun setManualExposureLocked(cam: Camera?, iso: Float, durationNs: Long) {
        manualExposureIso = iso.roundToInt()
        manualExposureDurationNs = durationNs
        aeLocked = false
        if (cam != null) applyMergedLocked(cam)
    }

    fun setWhiteBalanceLocked(cam: Camera?, mode: CameraWhiteBalanceMode, temperatureK: Float, tint: Float) {
        wbMode = mode
        wbGains = if (mode == CameraWhiteBalanceMode.Manual) {
            CameraPolicySupport.kelvinTintToRggbGains(temperatureK, tint)
        } else {
            null
        }
        if (mode == CameraWhiteBalanceMode.Auto) awbLocked = false
        if (cam != null) applyMergedLocked(cam)
    }

    fun set3aLockLocked(cam: Camera?, lockAf: Boolean, lockAe: Boolean, lockAwb: Boolean) {
        aeLocked = lockAe
        awbLocked = lockAwb
        if (!lockAe) {
            manualExposureIso = null
            manualExposureDurationNs = null
        }
        if (!lockAwb && wbMode == CameraWhiteBalanceMode.Locked) {
            wbMode = CameraWhiteBalanceMode.Auto
        }
        if (cam == null) return
        applyMergedLocked(cam)
        if (lockAf) {
            val center = SurfaceOrientedMeteringPointFactory(1f, 1f).createPoint(0.5f, 0.5f)
            val action = FocusMeteringAction.Builder(center, FocusMeteringAction.FLAG_AF)
                .disableAutoCancel()
                .build()
            cam.cameraControl.startFocusAndMetering(action)
        } else {
            cam.cameraControl.cancelFocusAndMetering()
        }
    }

    fun applyMergedLocked(cam: Camera) {
        val builder = CaptureRequestOptions.Builder()
        val mIso = manualExposureIso
        val mDur = manualExposureDurationNs
        if (mIso != null && mDur != null) {
            builder.setCaptureRequestOption(CaptureRequest.CONTROL_AE_MODE, CaptureRequest.CONTROL_AE_MODE_OFF)
            builder.setCaptureRequestOption(CaptureRequest.SENSOR_SENSITIVITY, mIso)
            builder.setCaptureRequestOption(CaptureRequest.SENSOR_EXPOSURE_TIME, mDur)
        } else {
            builder.setCaptureRequestOption(CaptureRequest.CONTROL_AE_MODE, CaptureRequest.CONTROL_AE_MODE_ON)
            builder.setCaptureRequestOption(CaptureRequest.CONTROL_AE_LOCK, aeLocked)
        }
        when (wbMode) {
            CameraWhiteBalanceMode.Manual -> {
                val gains = wbGains
                if (gains != null) {
                    builder.setCaptureRequestOption(CaptureRequest.CONTROL_AWB_MODE, CaptureRequest.CONTROL_AWB_MODE_OFF)
                    builder.setCaptureRequestOption(
                        CaptureRequest.COLOR_CORRECTION_MODE,
                        CaptureRequest.COLOR_CORRECTION_MODE_TRANSFORM_MATRIX,
                    )
                    builder.setCaptureRequestOption(CaptureRequest.COLOR_CORRECTION_GAINS, gains)
                }
            }
            CameraWhiteBalanceMode.Locked -> {
                builder.setCaptureRequestOption(CaptureRequest.CONTROL_AWB_LOCK, true)
            }
            CameraWhiteBalanceMode.Auto -> {
                builder.setCaptureRequestOption(CaptureRequest.CONTROL_AWB_MODE, CaptureRequest.CONTROL_AWB_MODE_AUTO)
                builder.setCaptureRequestOption(CaptureRequest.CONTROL_AWB_LOCK, awbLocked)
                builder.setCaptureRequestOption(
                    CaptureRequest.COLOR_CORRECTION_MODE,
                    CaptureRequest.COLOR_CORRECTION_MODE_FAST,
                )
            }
        }
        Camera2CameraControl.from(cam.cameraControl).setCaptureRequestOptions(builder.build())
    }
}

@OptIn(ExperimentalCamera2Interop::class)
internal object CameraXUseCaseHelpers {
    fun validatedFpsRange(appContext: Context, deviceId: String, targetFps: Float): Range<Int>? {
        if (!targetFps.isFinite() || targetFps <= 0f) return null
        val fps = targetFps.roundToInt().coerceIn(1, 240)
        val mgr = appContext.getSystemService(Context.CAMERA_SERVICE) as? CameraManager ?: return null
        val ranges = runCatching {
            mgr.getCameraCharacteristics(deviceId).get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)
        }.getOrNull() ?: return null
        ranges.firstOrNull { it.lower == fps && it.upper == fps }?.let { return it }
        return ranges.filter { fps in it.lower..it.upper }.minByOrNull { it.upper - it.lower }
    }

    fun buildResolutionSelector(targetW: Int?, targetH: Int?): ResolutionSelector {
        val w = targetW?.takeIf { it > 0 } ?: 1920
        val h = targetH?.takeIf { it > 0 } ?: 1080
        val ratio = w.toDouble() / h.toDouble()
        val aspect = if (abs(ratio - (4.0 / 3.0)) < abs(ratio - (16.0 / 9.0))) {
            AspectRatioStrategy.RATIO_4_3_FALLBACK_AUTO_STRATEGY
        } else {
            AspectRatioStrategy.RATIO_16_9_FALLBACK_AUTO_STRATEGY
        }
        val strategy = ResolutionStrategy(Size(w, h), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER)
        return ResolutionSelector.Builder()
            .setAspectRatioStrategy(aspect)
            .setResolutionStrategy(strategy)
            .build()
    }

    fun buildQualitySelector(format: CameraFormatInfo?): QualitySelector {
        val h = format?.videoHeight ?: 0
        val preferred = when {
            h >= 2160 -> Quality.UHD
            h >= 1080 -> Quality.FHD
            h >= 720 -> Quality.HD
            h > 0 -> Quality.SD
            else -> Quality.HIGHEST
        }
        return QualitySelector.from(preferred, FallbackStrategy.higherQualityOrLowerThan(preferred))
    }

    fun resolveCaptureMode(
        prioritization: CameraPhotoQualityPrioritization,
        isZslSupported: Boolean,
        isSdr: Boolean,
        enableMultiCam: Boolean,
    ): Int = when (prioritization) {
        CameraPhotoQualityPrioritization.Speed -> ImageCapture.CAPTURE_MODE_MINIMIZE_LATENCY
        CameraPhotoQualityPrioritization.Quality -> ImageCapture.CAPTURE_MODE_MAXIMIZE_QUALITY
        CameraPhotoQualityPrioritization.Balanced -> {
            if (isZslSupported && isSdr && !enableMultiCam) {
                ImageCapture.CAPTURE_MODE_ZERO_SHUTTER_LAG
            } else {
                ImageCapture.CAPTURE_MODE_MINIMIZE_LATENCY
            }
        }
    }

    fun buildImageCapture(
        provider: androidx.camera.lifecycle.ProcessCameraProvider,
        selector: CameraSelector,
        config: io.github.nativeview.hybrid.CameraSessionConfig,
        format: CameraFormatInfo?,
        isSdr: Boolean,
        jpegQuality: Int,
    ): ImageCapture {
        val zslSupported = runCatching { provider.getCameraInfo(selector).isZslSupported }.getOrDefault(false)
        val captureMode = resolveCaptureMode(
            prioritization = config.photoQualityPrioritization,
            isZslSupported = zslSupported,
            isSdr = isSdr,
            enableMultiCam = config.enableMultiCam,
        )
        val resolvedPhoto = CameraPolicySupport.resolveMaxPhotoDimensions(
            format,
            config.maxPhotoDimensions,
            config.constraints,
        )
        val photoSelector = buildResolutionSelector(
            resolvedPhoto?.first ?: format?.photoWidth ?: format?.videoWidth,
            resolvedPhoto?.second ?: format?.photoHeight ?: format?.videoHeight,
        )
        return ImageCapture.Builder()
            .setCaptureMode(captureMode)
            .setJpegQuality(jpegQuality.coerceIn(1, 100))
            .setResolutionSelector(photoSelector)
            .build()
    }

    fun buildCameraSelector(device: CameraDeviceInfo): CameraSelector {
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

    fun executeImageCapture(
        appContext: Context,
        ioExecutor: Executor,
        cap: ImageCapture,
        opts: PhotoCaptureOptions,
        isFront: Boolean,
        onDone: (Int, CapturedPhoto?) -> Unit,
    ) {
        cap.flashMode = when (opts.flash) {
            CameraFlashMode.Off -> ImageCapture.FLASH_MODE_OFF
            CameraFlashMode.On -> ImageCapture.FLASH_MODE_ON
            CameraFlashMode.Auto -> ImageCapture.FLASH_MODE_AUTO
        }
        val outFile = opts.outputPath?.takeIf { it.isNotBlank() }?.let { File(it) }
            ?: File(appContext.cacheDir, "nv_camera_${System.nanoTime()}.jpg")
        outFile.parentFile?.mkdirs()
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
}

internal data class CameraXBindSpec(
    val sessionId: Int,
    val config: CameraSessionConfig,
    val device: CameraDeviceInfo,
    val format: CameraFormatInfo?,
    val owner: LifecycleOwner,
)

internal data class CameraXBoundState(
    val camera: Camera?,
    val preview: Preview?,
    val imageCapture: ImageCapture?,
    val videoCapture: VideoCapture<Recorder>?,
    val imageAnalysis: ImageAnalysis?,
    val boundUseCases: List<UseCase>,
)

internal interface CameraXBindBackend {
    fun requestProvider(
        appContext: Context,
        executor: Executor,
        onReady: (ProcessCameraProvider?) -> Unit,
        onError: (Throwable) -> Unit,
    )

    fun bindUseCases(
        provider: ProcessCameraProvider?,
        appContext: Context,
        mainExecutor: Executor,
        spec: CameraXBindSpec,
        surfaceProvider: Preview.SurfaceProvider?,
        frameCallback: CameraFrameCallback?,
        hasPreviewView: Boolean,
        jpegQuality: Int,
        bitrateBps: Int,
        prevUseCases: List<UseCase>,
        attachAnalyzer: (ImageAnalysis, Int, CameraFrameCallback?) -> Unit,
        onBeforeUnbind: () -> Unit,
    ): CameraXBoundState

    fun unbindUseCases(provider: ProcessCameraProvider?, useCases: List<UseCase>)
}

@OptIn(ExperimentalCamera2Interop::class)
internal object DefaultCameraXBindBackend : CameraXBindBackend {
    override fun requestProvider(
        appContext: Context,
        executor: Executor,
        onReady: (ProcessCameraProvider?) -> Unit,
        onError: (Throwable) -> Unit,
    ) {
        val future = ProcessCameraProvider.getInstance(appContext)
        future.addListener({
            val provider = try {
                future.get()
            } catch (t: Throwable) {
                onError(t)
                return@addListener
            }
            onReady(provider)
        }, executor)
    }

    override fun bindUseCases(
        provider: ProcessCameraProvider?,
        appContext: Context,
        mainExecutor: Executor,
        spec: CameraXBindSpec,
        surfaceProvider: Preview.SurfaceProvider?,
        frameCallback: CameraFrameCallback?,
        hasPreviewView: Boolean,
        jpegQuality: Int,
        bitrateBps: Int,
        prevUseCases: List<UseCase>,
        attachAnalyzer: (ImageAnalysis, Int, CameraFrameCallback?) -> Unit,
        onBeforeUnbind: () -> Unit,
    ): CameraXBoundState {
        val camProvider = requireNotNull(provider) { "ProcessCameraProvider is null" }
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

        // Build all replacement use cases BEFORE unbinding prior use cases so construction failures
        // leave the previously bound session completely undisturbed.
        val previewBuilder = Preview.Builder()
            .setDynamicRange(dynamicRange)
            .setResolutionSelector(previewSelector)
        if (fpsRange != null) {
            Camera2Interop.Extender(previewBuilder)
                .setCaptureRequestOption(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, fpsRange)
        }
        val newPreview = previewBuilder.build()
        if (surfaceProvider != null) newPreview.setSurfaceProvider(mainExecutor, surfaceProvider)

        val useCases = ArrayList<UseCase>(4)
        useCases.add(newPreview)

        val newPhoto = if (config.enablePhoto) {
            CameraXUseCaseHelpers.buildImageCapture(
                provider = camProvider,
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

        val newAnalysis = if (config.enableFrameProcessor || config.barcodeScan.enabled || frameCallback != null || !hasPreviewView) {
            ImageAnalysis.Builder()
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .setResolutionSelector(previewSelector)
                .build()
                .apply { attachAnalyzer(this, spec.sessionId, frameCallback) }
                .also { useCases.add(it) }
        } else {
            null
        }

        if (prevUseCases.isNotEmpty()) {
            onBeforeUnbind()
            camProvider.unbind(*prevUseCases.toTypedArray())
        }
        val boundCam = bindSingleOrConcurrent(camProvider, spec.owner, selector, device.id, config.enableMultiCam, useCases)
        return CameraXBoundState(
            camera = boundCam,
            preview = newPreview,
            imageCapture = newPhoto,
            videoCapture = newVideo,
            imageAnalysis = newAnalysis,
            boundUseCases = useCases.toList(),
        )
    }

    override fun unbindUseCases(provider: ProcessCameraProvider?, useCases: List<UseCase>) {
        if (provider != null && useCases.isNotEmpty()) {
            provider.unbind(*useCases.toTypedArray())
        }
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
}
