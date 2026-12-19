package io.github.nativeview.camera

import androidx.camera.core.ImageCapture
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.hybrid.CameraCapabilities
import io.github.nativeview.hybrid.CameraConstraint
import io.github.nativeview.hybrid.CameraConstraintKind
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraDimensions
import io.github.nativeview.hybrid.CameraDirectConstants
import io.github.nativeview.hybrid.CameraErrorCode
import io.github.nativeview.hybrid.CameraFormatInfo
import io.github.nativeview.hybrid.CameraHybridSchema
import io.github.nativeview.hybrid.CameraLensKind
import io.github.nativeview.hybrid.CameraPermissionState
import io.github.nativeview.hybrid.CameraPhotoQualityPrioritization
import io.github.nativeview.hybrid.CameraPixelFormatKind
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraSessionState
import io.github.nativeview.hybrid.CameraSessionStateChangedEvent
import io.github.nativeview.hybrid.CameraStabilizationMode
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.NvCameraPolicy
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/**
 * JUnit 5 verification of generated `CameraHybridSpec.generated.kt`, single-source
 * `NvCameraPolicy.generated.kt`, exponential zoom ramp math, and format negotiation.
 */
class NvCameraBackendTest {
    @Test
    fun generatedDirectConstantsAndEnumsMatchSpec() {
        assertEquals(NvAbi.DIRECT_ABI_VERSION, CameraDirectConstants.ABI_VERSION)
        assertTrue(CameraDirectConstants.SERVICE_ID >= 0x10000000)
        assertEquals(1, CameraHybridSchema.ABI_VERSION)
        assertEquals(CameraPermissionState.Granted, CameraPermissionState.fromRaw(1))
        assertEquals(CameraPixelFormatKind.Bgra8, CameraPixelFormatKind.fromRaw(0))
        assertEquals(CameraPixelFormatKind.Rgba8, CameraPixelFormatKind.fromRaw(1))
        assertEquals(CameraPixelFormatKind.Nv12, CameraPixelFormatKind.fromRaw(2))
        assertEquals(CameraPixelFormatKind.P010, CameraPixelFormatKind.fromRaw(3))
        assertEquals(CameraPixelFormatKind.Yuv420_888, CameraPixelFormatKind.fromRaw(4))
        assertEquals(1001, CameraErrorCode.DiskFull.rawValue)
        assertEquals(104_857_600L, NvCameraPolicy.CAMERA_MIN_START_DISK_BYTES)
        assertEquals(52_428_800L, NvCameraPolicy.CAMERA_MIN_STOP_DISK_BYTES)
        assertEquals(85, NvCameraPolicy.CAMERA_DEFAULT_SNAPSHOT_QUALITY)
        assertEquals(85, CameraPolicySupport.normalizeSnapshotQuality(0))
        assertEquals(100, CameraPolicySupport.normalizeSnapshotQuality(200))
        assertEquals(70, CameraPolicySupport.normalizeSnapshotQuality(70))
    }

    @Test
    fun generatedWireCodecRoundTrips() {
        val caps = CameraCapabilities(
            hasCamera = true,
            supportsPhoto = true,
            supportsVideoRecording = true,
            supportsTorch = true,
            supportsMultiCam = false,
            supportsHdr = true,
            supportsRaw = false,
            maxConcurrentSessions = 2,
        )
        val writer = WireCodec.Writer()
        caps.encodeWire(writer)
        val decoded = CameraCapabilities.decodeWire(WireCodec.Reader(writer.toByteArray()))
        assertTrue(decoded.hasCamera && decoded.supportsPhoto && decoded.supportsVideoRecording)
        assertEquals(2, decoded.maxConcurrentSessions)

        val evWriter = WireCodec.Writer()
        CameraSessionStateChangedEvent(sessionId = 7, state = CameraSessionState.Active).encodeWire(evWriter)
        val evDecoded = CameraSessionStateChangedEvent.decodeWire(WireCodec.Reader(evWriter.toByteArray()))
        assertEquals(7, evDecoded.sessionId)
        assertEquals(CameraSessionState.Active, evDecoded.state)
    }

    @Test
    fun exponentialZoomStepAndPolicyValidation() {
        // 1.0x -> 4.0x at 2.0 powers-of-two/sec takes 0.5s to reach 2.0x and 1.0s to reach 4.0x.
        val half = CameraPolicySupport.computeExponentialZoomStep(1.0f, 4.0f, 2.0f, 0.5)
        assertEquals(2.0f, half, 1e-4f)
        val done = CameraPolicySupport.computeExponentialZoomStep(half, 4.0f, 2.0f, 0.5)
        assertEquals(4.0f, done, 1e-4f)
        // Zooming out halves over 0.5s at rate 2.0.
        val down = CameraPolicySupport.computeExponentialZoomStep(4.0f, 1.0f, 2.0f, 0.5)
        assertEquals(2.0f, down, 1e-4f)

        val dev = CameraDeviceInfo(
            id = "0",
            name = "Test",
            position = CameraPosition.Back,
            lensKind = CameraLensKind.Wide,
            minZoom = 0.5f,
            maxZoom = 8.0f,
            neutralZoom = 1.0f,
            minIso = 50f,
            maxIso = 1600f,
            minExposureDurationNs = 100_000L,
            maxExposureDurationNs = 500_000_000L,
            supportsManual3a = true,
            supportsWbGains = true,
        )
        val ramp = CameraPolicySupport.validateAndClampZoomRamp(20.0f, 500.0f, dev)
        assertEquals(8.0f, ramp.zoom, 1e-4f)
        assertEquals(100.0f, ramp.rate, 1e-4f)
        val wb = CameraPolicySupport.validateAndClampWhiteBalance(CameraWhiteBalanceMode.Manual, 1200f, -999f, dev)
        assertEquals(2000f, wb.temperatureK, 1e-4f)
        assertEquals(-150f, wb.tint, 1e-4f)

        assertThrows(DirectException::class.java) {
            CameraPolicySupport.validateAndClampManualExposure(Float.NaN, 1000L, dev)
        }
    }

    @Test
    fun formatNegotiationPrefersHdrAndTargetResolution() {
        val f1080 = CameraFormatInfo(
            formatId = 1,
            photoWidth = 4032,
            photoHeight = 3024,
            videoWidth = 1920,
            videoHeight = 1080,
            minFps = 15f,
            maxFps = 60f,
            supportsVideoHdr = false,
            supportedStabilization = listOf(CameraStabilizationMode.Off),
        )
        val f4kHdr = CameraFormatInfo(
            formatId = 2,
            photoWidth = 4032,
            photoHeight = 3024,
            videoWidth = 3840,
            videoHeight = 2160,
            minFps = 24f,
            maxFps = 60f,
            supportsVideoHdr = true,
            supportedStabilization = listOf(CameraStabilizationMode.Off, CameraStabilizationMode.Standard),
        )
        val chosen = CameraPolicySupport.negotiateFormat(
            listOf(f1080, f4kHdr),
            null,
            listOf(CameraConstraint(kind = CameraConstraintKind.VideoHdr, targetBool = true)),
        )
        assertEquals(2, chosen?.formatId)

        // PhotoResolution matches discrete supportedPhotoDimensions and resolves max photo dims cleanly.
        val fWithTiers = f1080.copy(
            supportedPhotoDimensions = listOf(
                CameraDimensions(1920, 1080),
                CameraDimensions(3024, 2268),
                CameraDimensions(4032, 3024),
            ),
        )
        val photoMatch = CameraPolicySupport.negotiateFormat(
            listOf(f4kHdr, fWithTiers),
            null,
            listOf(CameraConstraint(kind = CameraConstraintKind.PhotoResolution, targetWidth = 3024, targetHeight = 2268)),
        )
        assertEquals(1, photoMatch?.formatId)
        assertEquals(
            3024 to 2268,
            CameraPolicySupport.resolveMaxPhotoDimensions(fWithTiers, CameraDimensions(3500, 2500), emptyList()),
        )

        // Empty supportedPhotoDimensions falls back to format photoWidth x photoHeight (matching Rust & Dart).
        assertEquals(
            4032 to 3024,
            CameraPolicySupport.resolveMaxPhotoDimensions(f1080, CameraDimensions(2000, 1500), emptyList()),
        )

        // CameraX capture mode resolution: ZSL only for Balanced + ZSL + SDR + !multiCam.
        assertEquals(
            ImageCapture.CAPTURE_MODE_MINIMIZE_LATENCY,
            CameraXUseCaseHelpers.resolveCaptureMode(CameraPhotoQualityPrioritization.Speed, true, true, false),
        )
        assertEquals(
            ImageCapture.CAPTURE_MODE_MAXIMIZE_QUALITY,
            CameraXUseCaseHelpers.resolveCaptureMode(CameraPhotoQualityPrioritization.Quality, true, true, false),
        )
        assertEquals(
            ImageCapture.CAPTURE_MODE_ZERO_SHUTTER_LAG,
            CameraXUseCaseHelpers.resolveCaptureMode(CameraPhotoQualityPrioritization.Balanced, true, true, false),
        )
        assertEquals(
            ImageCapture.CAPTURE_MODE_MINIMIZE_LATENCY,
            CameraXUseCaseHelpers.resolveCaptureMode(CameraPhotoQualityPrioritization.Balanced, true, false, false),
        )
        assertEquals(
            ImageCapture.CAPTURE_MODE_MINIMIZE_LATENCY,
            CameraXUseCaseHelpers.resolveCaptureMode(CameraPhotoQualityPrioritization.Balanced, true, true, true),
        )
        assertEquals(
            ImageCapture.CAPTURE_MODE_MINIMIZE_LATENCY,
            CameraXUseCaseHelpers.resolveCaptureMode(CameraPhotoQualityPrioritization.Balanced, false, true, false),
        )

        // Zero maxPhotoDimensions rejected with INVALID_ARG.
        val ex = assertThrows(DirectException::class.java) {
            CameraPolicySupport.validateSessionConfig(
                CameraSessionConfig(
                    photoQualityPrioritization = CameraPhotoQualityPrioritization.Quality,
                    maxPhotoDimensions = CameraDimensions(0, 1080),
                ),
            )
        }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, ex.statusCode())
    }
}
