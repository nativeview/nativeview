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
    fun `processImageProxy dispatches DirectByteBuffer with zero luma copy for pixelStride 1 and 2`() {
        var nowMs = 1000L
        var capturedOffset = -1
        var capturedLen = -1
        var capturedRowStride = -1
        var capturedPixelStride = -1
        var capturedBuffer: ByteBuffer? = null
        val directDecoder = object : CameraBarcodeDecoder {
            override val supportsDirectBuffer: Boolean = true
            override fun decodeQrLuma(
                sessionId: Int,
                luma: ByteArray,
                width: Int,
                height: Int,
                rowStride: Int,
            ): List<BarcodeDetected> {
                throw AssertionError("direct decoder must not fall back to ByteArray copy")
            }

            override fun decodeQrLumaDirect(
                sessionId: Int,
                luma: ByteBuffer,
                offset: Int,
                len: Int,
                width: Int,
                height: Int,
                rowStride: Int,
                pixelStride: Int,
            ): List<BarcodeDetected> {
                capturedBuffer = luma
                capturedOffset = offset
                capturedLen = len
                capturedRowStride = rowStride
                capturedPixelStride = pixelStride
                return listOf(BarcodeDetected(sessionId, BarcodeFormat.Qr, "nv://direct", 0.1f, 0.2f, 0.3f, 0.4f))
            }
        }

        val scanner = BarcodeSessionScanner(
            config = BarcodeScanConfig(enabled = true, formats = listOf(BarcodeFormat.Qr), throttleMs = 1),
            decoder = directDecoder,
            clockMs = { nowMs },
        )

        fun fakeProxy(buf: ByteBuffer, w: Int, h: Int, rowStride: Int, pixelStride: Int): androidx.camera.core.ImageProxy {
            val plane = object : androidx.camera.core.ImageProxy.PlaneProxy {
                override fun getRowStride(): Int = rowStride
                override fun getPixelStride(): Int = pixelStride
                override fun getBuffer(): ByteBuffer = buf
            }
            return object : androidx.camera.core.ImageProxy {
                override fun close() {}
                override fun getCropRect() = android.graphics.Rect(0, 0, w, h)
                override fun setCropRect(rect: android.graphics.Rect?) {}
                override fun getFormat(): Int = android.graphics.ImageFormat.YUV_420_888
                override fun getHeight(): Int = h
                override fun getWidth(): Int = w
                override fun getPlanes(): Array<androidx.camera.core.ImageProxy.PlaneProxy> = arrayOf(plane)
                override fun getImageInfo(): androidx.camera.core.ImageInfo =
                    throw UnsupportedOperationException()
                override fun getImage(): android.media.Image? = null
            }
        }

        val emitted = ArrayList<BarcodeDetected>()
        // 0. Undersized direct buffer is safely rejected without invoking decoder or allocating scratch.
        val tooSmall = ByteBuffer.allocateDirect(3 * 12)
        scanner.processImageProxy(7, fakeProxy(tooSmall, 8, 4, 12, 1)) { emitted.add(it) }
        assertEquals(0L, scanner.directDispatchCountForTest)
        assertEquals(0L, scanner.lumaCopyCountForTest)
        assertEquals(0, emitted.size)

        // 1. pixelStride == 1, padded rowStride == 12, non-zero buffer position == 5.
        val req1 = 3 * 12 + 8
        val direct1 = ByteBuffer.allocateDirect(5 + req1)
        direct1.position(5)
        scanner.processImageProxy(7, fakeProxy(direct1, 8, 4, 12, 1)) { emitted.add(it) }
        assertTrue(capturedBuffer === direct1)
        assertEquals(5, capturedOffset)
        assertEquals(req1, capturedLen)
        assertEquals(12, capturedRowStride)
        assertEquals(1, capturedPixelStride)
        assertEquals(5, direct1.position(), "processImageProxy must not mutate plane ByteBuffer position")
        assertEquals(0L, scanner.lumaCopyCountForTest)
        assertEquals(0, scanner.yScratchCapacityForTest)
        assertEquals(1L, scanner.directDispatchCountForTest)
        assertEquals(1, emitted.size)

        // 2. pixelStride == 2 (strided Y plane) still takes the zero-copy direct path.
        nowMs = 2000L
        val direct2 = ByteBuffer.allocateDirect(4 + 4 * 20)
        direct2.position(4)
        scanner.processImageProxy(7, fakeProxy(direct2, 8, 4, 20, 2)) { emitted.add(it) }
        assertTrue(capturedBuffer === direct2)
        assertEquals(4, capturedOffset)
        assertEquals(20, capturedRowStride)
        assertEquals(2, capturedPixelStride)
        assertEquals(4, direct2.position())
        assertEquals(0L, scanner.lumaCopyCountForTest)
        assertEquals(0, scanner.yScratchCapacityForTest)
        assertEquals(2L, scanner.directDispatchCountForTest)
        assertEquals(2, emitted.size)
    }

    @Test
    fun `direct wire buffer decoder matches WireCodec Writer byte-for-byte`() {
        val items = listOf(
            BarcodeDetected(7, BarcodeFormat.Qr, "nv://pair?host=10.0.0.1&token=xyz", 0.1f, 0.2f, 0.5f, 0.4f),
            BarcodeDetected(7, BarcodeFormat.Qr, "€-utf8-qr-payload", 0.3f, 0.4f, 0.2f, 0.2f),
        )
        val w = WireCodec.Writer()
        w.putU32(items.size)
        for (item in items) item.encodeWire(w)
        val wireBytes = w.toByteArray()
        val direct = ByteBuffer.allocateDirect(wireBytes.size)
        direct.put(wireBytes)
        val decoded = NativeBarcodeDecoder.decodeBarcodesFromDirectBufferForTest(direct, wireBytes.size)
        assertEquals(items, decoded)
    }

    @Test
    fun `native decoder gracefully returns empty when native library is absent without copying direct input`() {
        NativeBarcodeDecoder.resetCountersForTest()
        val direct = ByteBuffer.allocateDirect(16)
        val resDirect = NativeBarcodeDecoder.decodeQrLumaDirect(1, direct, 0, 16, 4, 4, 4, 1)
        assertTrue(resDirect.isEmpty())
        assertEquals(1L, NativeBarcodeDecoder.directDecodeCallsForTest)
        assertEquals(0L, NativeBarcodeDecoder.fallbackCopyCallsForTest)

        val res = NativeBarcodeDecoder.decodeQrLuma(1, ByteArray(16), 4, 4, 4)
        assertTrue(res.isEmpty())
        assertEquals(1L, NativeBarcodeDecoder.fallbackCopyCallsForTest)
    }
}
