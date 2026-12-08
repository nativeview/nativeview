package io.github.nativeview.camera.showcase

import io.github.nativeview.camera.AndroidCameraHost
import io.github.nativeview.camera.CameraPolicySupport
import io.github.nativeview.camera.generated.NvCameraTables
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraDimensions
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.PhotoCaptureOptions
import io.github.nativeview.hybrid.RecordingOptions
import io.github.nativeview.mediafit.generated.NvMediaFitValues

data class LogEntry(
    val sequence: Int,
    val action: String,
    val detail: String,
    val status: String,
)

enum class ValidationProbe(val label: String, val expectedStatus: Int) {
    NegativeZoom("Zoom -1x", WireCodec.ModStatus.INVALID_ARG.code),
    NanZoom("Zoom NaN", WireCodec.ModStatus.INVALID_ARG.code),
    FocusOutOfRange("Focus 1.5", WireCodec.ModStatus.INVALID_ARG.code),
    NanExposureBias("EV NaN", WireCodec.ModStatus.INVALID_ARG.code),
    InvalidPhotoQuality("Quality 101", WireCodec.ModStatus.INVALID_ARG.code),
    BlankRecordingPath("Blank Rec Path", WireCodec.ModStatus.INVALID_ARG.code),
    ZeroMaxPhotoDims("0x1080 Photo", WireCodec.ModStatus.INVALID_ARG.code),
    ZeroManualIso("ISO 0", WireCodec.ModStatus.INVALID_ARG.code),
    NonPositiveManualWb("WB 0K", WireCodec.ModStatus.INVALID_ARG.code),
    ZeroZoomRampRate("Ramp Rate 0", WireCodec.ModStatus.INVALID_ARG.code),
    UnknownSessionClose("Session #9999", WireCodec.ModStatus.NOT_FOUND.code),
}

internal object ShowcaseProbes {
    private val policyProbeDevice = CameraDeviceInfo(
        id = "policy-probe",
        minZoom = 1f,
        maxZoom = 4f,
        neutralZoom = 1f,
        minIso = 50f,
        maxIso = 3200f,
        minExposureDurationNs = 100_000L,
        maxExposureDurationNs = 1_000_000_000L,
        supportsManual3a = true,
        supportsWbGains = true,
    )

    fun invoke(
        probe: ValidationProbe,
        host: AndroidCameraHost,
        surfaceToken: Long,
        nextRequestId: () -> Long,
    ): Int = try {
        when (probe) {
            ValidationProbe.NegativeZoom -> {
                host.setZoom(surfaceToken, 0, -1.0f)
                WireCodec.ModStatus.OK.code
            }
            ValidationProbe.NanZoom -> {
                host.setZoom(surfaceToken, 0, Float.NaN)
                WireCodec.ModStatus.OK.code
            }
            ValidationProbe.FocusOutOfRange -> {
                host.focusPoint(surfaceToken, 0, 1.5f, 0.5f)
                WireCodec.ModStatus.OK.code
            }
            ValidationProbe.NanExposureBias -> {
                host.setExposureBias(surfaceToken, 0, Float.NaN)
                WireCodec.ModStatus.OK.code
            }
            ValidationProbe.InvalidPhotoQuality -> {
                var status = WireCodec.ModStatus.OK.code
                host.takePhoto(surfaceToken, nextRequestId(), 0, PhotoCaptureOptions(quality = 101)) { st, _ ->
                    status = st
                }
                status
            }
            ValidationProbe.BlankRecordingPath -> {
                var status = WireCodec.ModStatus.OK.code
                host.startRecording(surfaceToken, nextRequestId(), 0, RecordingOptions(outputPath = "  ")) { st ->
                    status = st
                }
                status
            }
            ValidationProbe.ZeroMaxPhotoDims -> {
                var status = WireCodec.ModStatus.OK.code
                host.openSession(
                    surfaceToken,
                    nextRequestId(),
                    CameraSessionConfig(maxPhotoDimensions = CameraDimensions(0, 1080)),
                ) { st, _ ->
                    status = st
                }
                status
            }
            ValidationProbe.ZeroManualIso -> {
                CameraPolicySupport.validateAndClampManualExposure(0f, 10_000_000L, policyProbeDevice)
                WireCodec.ModStatus.OK.code
            }
            ValidationProbe.NonPositiveManualWb -> {
                CameraPolicySupport.validateAndClampWhiteBalance(CameraWhiteBalanceMode.Manual, 0f, 0f, policyProbeDevice)
                WireCodec.ModStatus.OK.code
            }
            ValidationProbe.ZeroZoomRampRate -> {
                CameraPolicySupport.validateAndClampZoomRamp(2.0f, 0f, policyProbeDevice)
                WireCodec.ModStatus.OK.code
            }
            ValidationProbe.UnknownSessionClose -> {
                host.closeSession(surfaceToken, 9999)
                WireCodec.ModStatus.OK.code
            }
        }
    } catch (e: WireCodec.DirectException) {
        e.statusCode()
    }

    fun statusName(code: Int): String = when (code) {
        WireCodec.ModStatus.OK.code -> "OK"
        WireCodec.ModStatus.INVALID_ARG.code -> "INVALID_ARG"
        WireCodec.ModStatus.NOT_FOUND.code -> "NOT_FOUND"
        WireCodec.ModStatus.UNSUPPORTED.code -> "UNSUPPORTED"
        WireCodec.ModStatus.PERMISSION_DENIED.code -> "PERMISSION_DENIED"
        WireCodec.ModStatus.IO_ERROR.code -> "IO_ERROR"
        WireCodec.ModStatus.CANCELLED.code -> "CANCELLED"
        else -> "STATUS($code)"
    }

    fun fitLabel(fit: Int): String = when (fit) {
        NvCameraTables.Values.CameraResizeMode.COVER -> "Cover"
        NvCameraTables.Values.CameraResizeMode.CONTAIN -> "Contain"
        NvCameraTables.Values.CameraResizeMode.FILL -> "Fill"
        else -> "Cover"
    }

    fun mirrorLabel(mirror: Int): String = when (mirror) {
        NvCameraTables.Values.CameraMirrorMode.AUTO -> "Auto"
        NvCameraTables.Values.CameraMirrorMode.NEVER -> "Never"
        NvCameraTables.Values.CameraMirrorMode.ALWAYS -> "Always"
        else -> "Auto"
    }

    fun orientationLabel(lock: Int): String = when (lock) {
        NvCameraTables.Values.CameraOrientationLock.AUTO -> "Auto"
        NvCameraTables.Values.CameraOrientationLock.PORTRAIT -> "Portrait"
        NvCameraTables.Values.CameraOrientationLock.LANDSCAPE_LEFT -> "Landscape Left"
        NvCameraTables.Values.CameraOrientationLock.LANDSCAPE_RIGHT -> "Landscape Right"
        NvCameraTables.Values.CameraOrientationLock.PORTRAIT_UPSIDE_DOWN -> "Upside Down"
        else -> "Auto"
    }

    fun samplingLabel(sampling: Int): String = when (sampling) {
        NvMediaFitValues.ImageSampling.AUTO -> "Auto"
        NvMediaFitValues.ImageSampling.NEAREST -> "Nearest"
        NvMediaFitValues.ImageSampling.LINEAR -> "Linear"
        NvMediaFitValues.ImageSampling.HIGH -> "High"
        else -> "Auto"
    }
}
