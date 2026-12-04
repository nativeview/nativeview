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
import androidx.camera.camera2.interop.CaptureRequestOptions
import androidx.camera.camera2.interop.ExperimentalCamera2Interop
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.FocusMeteringAction
import androidx.camera.core.ImageCapture
import androidx.camera.core.SurfaceOrientedMeteringPointFactory
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.video.FallbackStrategy
import androidx.camera.video.Quality
import androidx.camera.video.QualitySelector
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraFormatInfo
import io.github.nativeview.hybrid.CameraPhotoQualityPrioritization
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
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
}
