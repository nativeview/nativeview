package dev.nve.camera

import dev.nve.host.WireCodec
import dev.nve.host.generated.NveAbi
import dev.nve.hybrid.CameraCapabilities
import dev.nve.hybrid.CameraDirectConstants
import dev.nve.hybrid.CameraHybridSchema
import dev.nve.hybrid.CameraPermissionState
import dev.nve.hybrid.CameraPixelFormatKind
import dev.nve.hybrid.CameraSessionStateChangedEvent
import dev.nve.hybrid.CameraSessionState
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/**
 * JUnit 5 verification of generated `CameraHybridSpec.generated.kt` constants, enums, and wire
 * codecs for `packages/modules/camera/android`.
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
}
