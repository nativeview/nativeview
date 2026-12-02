package dev.nve.camera

import dev.nve.host.WireCodec
import dev.nve.host.generated.NveAbi
import dev.nve.hybrid.CameraCapabilities
import dev.nve.hybrid.CameraConstraint
import dev.nve.hybrid.CameraConstraintKind
import dev.nve.hybrid.CameraDeviceInfo
import dev.nve.hybrid.CameraDirectConstants
import dev.nve.hybrid.CameraErrorCode
import dev.nve.hybrid.CameraFormatInfo
import dev.nve.hybrid.CameraHybridSchema
import dev.nve.hybrid.CameraLensKind
import dev.nve.hybrid.CameraPermissionState
import dev.nve.hybrid.CameraPixelFormatKind
import dev.nve.hybrid.CameraPosition
import dev.nve.hybrid.CameraSessionState
import dev.nve.hybrid.CameraSessionStateChangedEvent
import dev.nve.hybrid.CameraStabilizationMode
import dev.nve.hybrid.CameraWhiteBalanceMode
import dev.nve.hybrid.NveCameraPolicy
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/**
 * JUnit 5 verification of generated `CameraHybridSpec.generated.kt`, single-source
 * `NveCameraPolicy.generated.kt`, exponential zoom ramp math, and format negotiation.
 */
class NveCameraBackendTest {
    @Test
    fun generatedDirectConstantsAndEnumsMatchSpec() {
        assertEquals(NveAbi.DIRECT_ABI_VERSION, CameraDirectConstants.ABI_VERSION)
        assertEquals(0x0019, CameraDirectConstants.SERVICE_ID)
        assertEquals(1, CameraHybridSchema.ABI_VERSION)
        assertEquals(CameraPermissionState.Granted, CameraPermissionState.fromRaw(1))
        assertEquals(CameraPixelFormatKind.Bgra8, CameraPixelFormatKind.fromRaw(0))
        assertEquals(CameraPixelFormatKind.Rgba8, CameraPixelFormatKind.fromRaw(1))
        assertEquals(CameraPixelFormatKind.Nv12, CameraPixelFormatKind.fromRaw(2))
        assertEquals(CameraPixelFormatKind.P010, CameraPixelFormatKind.fromRaw(3))
        assertEquals(CameraPixelFormatKind.Yuv420_888, CameraPixelFormatKind.fromRaw(4))
        assertEquals(1001, CameraErrorCode.DiskFull.rawValue)
        assertEquals(104_857_600L, NveCameraPolicy.CAMERA_MIN_START_DISK_BYTES)
        assertEquals(52_428_800L, NveCameraPolicy.CAMERA_MIN_STOP_DISK_BYTES)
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

        assertThrows(WireCodec.DirectException::class.java) {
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
    }
}
