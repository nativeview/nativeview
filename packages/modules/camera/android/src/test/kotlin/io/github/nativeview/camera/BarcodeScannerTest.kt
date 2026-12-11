package io.github.nativeview.camera

import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.BarcodeDetected
import io.github.nativeview.hybrid.BarcodeFormat
import io.github.nativeview.hybrid.BarcodeScanConfig
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.NvCameraPolicy
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class BarcodeScannerTest {
    @Test
    fun `barcode scan config and detected wire round-trip`() {
        val cfg = CameraSessionConfig(
            deviceId = "0",
            active = true,
            barcodeScan = BarcodeScanConfig(
                enabled = true,
                formats = listOf(BarcodeFormat.Qr, BarcodeFormat.Code128),
                throttleMs = 300,
            ),
        )
        val w = WireCodec.Writer()
        cfg.encodeWire(w)
        val decoded = CameraSessionConfig.decodeWire(WireCodec.Reader(w.toByteArray()))
        assertEquals(cfg, decoded)

        val det = BarcodeDetected(
            sessionId = 7,
            format = BarcodeFormat.Qr,
            value = "nv://pair?host=192.168.1.5&quic=8091&wss=8092&token=abc",
            x = 0.1f,
            y = 0.2f,
            width = 0.5f,
            height = 0.4f,
        )
        val dw = WireCodec.Writer()
        det.encodeWire(dw)
        val decDet = BarcodeDetected.decodeWire(WireCodec.Reader(dw.toByteArray()))
        assertEquals(det, decDet)
    }

    @Test
    fun `scanner filters formats, throttles duplicates, clamps bounds, and caps payload`() {
        var nowMs = 1000L
        val emitted = ArrayList<BarcodeDetected>()
        val decoder = CameraBarcodeDecoder { sid, _, _, _, _ ->
            listOf(
                BarcodeDetected(sid, BarcodeFormat.Qr, "https://nativeview.org/docs/modules/camera", -0.2f, 0.3f, 1.5f, 0.9f),
                BarcodeDetected(sid, BarcodeFormat.Ean13, "1234567890128", 0.1f, 0.1f, 0.2f, 0.2f),
            )
        }
        val scanner = BarcodeSessionScanner(
            config = BarcodeScanConfig(enabled = true, formats = listOf(BarcodeFormat.Qr), throttleMs = 0),
            decoder = decoder,
            clockMs = { nowMs },
        )
        val luma = ByteArray(16 * 16)
        // First scan emits QR (clamped) and filters EAN-13.
        scanner.processLuma(3, luma, 16, 16, 16) { emitted.add(it) }
        assertEquals(1, emitted.size)
        assertEquals(BarcodeFormat.Qr, emitted[0].format)
        assertEquals("https://nativeview.org/docs/modules/camera", emitted[0].value)
        assertEquals(0.0f, emitted[0].x, 1e-5f)
        assertEquals(0.3f, emitted[0].y, 1e-5f)
        assertEquals(1.0f, emitted[0].width, 1e-5f)
        assertEquals(0.7f, emitted[0].height, 1e-5f)

        // Default throttle (CAMERA_DEFAULT_BARCODE_THROTTLE_MS = 250ms) suppresses repeats.
        nowMs = 1200L
        scanner.processLuma(3, luma, 16, 16, 16) { emitted.add(it) }
        assertEquals(1, emitted.size)

        // After 250ms window, QR emits again.
        nowMs = 1000L + NvCameraPolicy.CAMERA_DEFAULT_BARCODE_THROTTLE_MS.toLong()
        scanner.processLuma(3, luma, 16, 16, 16) { emitted.add(it) }
        assertEquals(2, emitted.size)

        // UTF-8 truncation respects CAMERA_MAX_BARCODE_VALUE_BYTES without corrupting chars.
        val oversized = "€".repeat(NvCameraPolicy.CAMERA_MAX_BARCODE_VALUE_BYTES)
        val truncated = BarcodeSessionScanner.truncateUtf8(oversized, NvCameraPolicy.CAMERA_MAX_BARCODE_VALUE_BYTES)
        assertTrue(truncated.toByteArray(Charsets.UTF_8).size <= NvCameraPolicy.CAMERA_MAX_BARCODE_VALUE_BYTES)
    }

    @Test
    fun `native decoder gracefully returns empty when native library is absent`() {
        val res = NativeBarcodeDecoder.decodeQrLuma(1, ByteArray(16), 4, 4, 4)
        assertTrue(res.isEmpty())
    }
}
