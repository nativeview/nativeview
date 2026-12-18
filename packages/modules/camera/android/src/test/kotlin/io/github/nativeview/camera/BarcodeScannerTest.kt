package io.github.nativeview.camera

import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.BarcodeDetected
import io.github.nativeview.hybrid.BarcodeFormat
import io.github.nativeview.hybrid.BarcodeScanConfig
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.NvCameraBarcodePolicy
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.nio.ByteBuffer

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
        var decodeCalls = 0
        val emitted = ArrayList<BarcodeDetected>()
        val decoder = CameraBarcodeDecoder { sid, _, _, _, _ ->
            decodeCalls += 1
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
        assertEquals(1, decodeCalls)
        assertEquals(1, emitted.size)
        assertEquals(BarcodeFormat.Qr, emitted[0].format)
        assertEquals("https://nativeview.org/docs/modules/camera", emitted[0].value)
        assertEquals(0.0f, emitted[0].x, 1e-5f)
        assertEquals(0.3f, emitted[0].y, 1e-5f)
        assertEquals(1.0f, emitted[0].width, 1e-5f)
        assertEquals(0.7f, emitted[0].height, 1e-5f)

        // Pre-decode throttle (250ms) skips calling decoder entirely within window.
        nowMs = 1200L
        scanner.processLuma(3, luma, 16, 16, 16) { emitted.add(it) }
        assertEquals(1, decodeCalls)
        assertEquals(1, emitted.size)

        // After 250ms window, decoder runs and QR emits again.
        nowMs = 1000L + NvCameraBarcodePolicy.CAMERA_DEFAULT_BARCODE_THROTTLE_MS.toLong()
        scanner.processLuma(3, luma, 16, 16, 16) { emitted.add(it) }
        assertEquals(2, decodeCalls)
        assertEquals(2, emitted.size)

        // Non-QR format config skips decoder completely before decoding.
        var nonQrDecodeCalls = 0
        val nonQrScanner = BarcodeSessionScanner(
            config = BarcodeScanConfig(enabled = true, formats = listOf(BarcodeFormat.Ean13), throttleMs = 1),
            decoder = CameraBarcodeDecoder { _, _, _, _, _ -> nonQrDecodeCalls += 1; emptyList() },
            clockMs = { nowMs },
        )
        nonQrScanner.processLuma(3, luma, 16, 16, 16) { emitted.add(it) }
        assertEquals(0, nonQrDecodeCalls)

        // UTF-8 truncation respects CAMERA_MAX_BARCODE_VALUE_BYTES without corrupting chars.
        val oversized = "€".repeat(NvCameraBarcodePolicy.CAMERA_MAX_BARCODE_VALUE_BYTES)
        val truncated = BarcodeSessionScanner.truncateUtf8(oversized, NvCameraBarcodePolicy.CAMERA_MAX_BARCODE_VALUE_BYTES)
        assertTrue(truncated.toByteArray(Charsets.UTF_8).size <= NvCameraBarcodePolicy.CAMERA_MAX_BARCODE_VALUE_BYTES)
    }

    @Test
    fun `extractLuma handles strided pixelStride, padded rowStride, and rejects invalid inputs`() {
        val scanner = BarcodeSessionScanner(
            config = BarcodeScanConfig(enabled = true, formats = listOf(BarcodeFormat.Qr), throttleMs = 1),
            decoder = CameraBarcodeDecoder { _, _, _, _, _ -> emptyList() },
        )

        // 1. pixelStride == 1 with padded rowStride == 6 for 4x3 image.
        val padded = ByteArray(2 * 6 + 4) { it.toByte() }
        val r1 = scanner.extractLuma(ByteBuffer.wrap(padded), width = 4, height = 3, rowStride = 6, pixelStride = 1)
        assertNotNull(r1)
        assertEquals(6, r1!!.second)
        assertArrayEquals(padded, r1.first)

        // 2. pixelStride == 2 with padded rowStride == 10 and non-zero ByteBuffer position (prefix = 3).
        val w = 4
        val h = 3
        val rowStride = 10
        val prefix = 3
        val raw = ByteArray(prefix + (h - 1) * rowStride + (w - 1) * 2 + 1) { 0x7F }
        val expected = ByteArray(w * h)
        for (row in 0 until h) {
            for (col in 0 until w) {
                val v = (row * 10 + col + 1).toByte()
                raw[prefix + row * rowStride + col * 2] = v
                expected[row * w + col] = v
            }
        }
        val buf = ByteBuffer.wrap(raw)
        buf.position(prefix)
        val r2 = scanner.extractLuma(buf, width = w, height = h, rowStride = rowStride, pixelStride = 2)
        assertNotNull(r2)
        assertEquals(w, r2!!.second)
        assertArrayEquals(expected, r2.first)

        // 3. Invalid pixelStride <= 0, short buffer, and overflow dimensions are rejected cleanly.
        assertNull(scanner.extractLuma(ByteBuffer.wrap(padded), 4, 3, 6, 0))
        assertNull(scanner.extractLuma(ByteBuffer.wrap(padded), 4, 3, 6, -1))
        assertNull(scanner.extractLuma(ByteBuffer.wrap(ByteArray(4)), 4, 3, 6, 1))
        assertNull(scanner.extractLuma(ByteBuffer.wrap(ByteArray(8)), 4, 3, 10, 2))
        assertNull(scanner.extractLuma(ByteBuffer.wrap(padded), 100_000, 100_000, 100_000, 1))
    }

    @Test
    fun `native decoder gracefully returns empty when native library is absent`() {
        val res = NativeBarcodeDecoder.decodeQrLuma(1, ByteArray(16), 4, 4, 4)
        assertTrue(res.isEmpty())
    }
}
