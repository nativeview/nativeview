package io.github.nativeview.camera

import android.os.SystemClock
import androidx.camera.core.ImageProxy
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.BarcodeDetected
import io.github.nativeview.hybrid.BarcodeFormat
import io.github.nativeview.hybrid.BarcodeScanConfig
import io.github.nativeview.hybrid.NvCameraPolicy
import java.nio.ByteBuffer

/**
 * Pure luma (`Y`-plane) QR / barcode decoder seam for [AndroidCameraHost].
 *
 * Production apps link the pure-Rust `rqrr` decoder (`nv_camera_decode_qr_luma_wire`) via
 * [NativeBarcodeDecoder] with zero Google Play Services dependency; JVM/Robolectric tests can
 * supply a deterministic decoder directly.
 */
fun interface CameraBarcodeDecoder {
    fun decodeQrLuma(
        sessionId: Int,
        luma: ByteArray,
        width: Int,
        height: Int,
        rowStride: Int,
    ): List<BarcodeDetected>
}

/**
 * Default JNI bridge to `nativeview-camera`'s pure-Rust `rqrr` QR decoder.
 *
 * Degrades cleanly to an empty list when the native library is not loaded (e.g., pure JVM tests).
 */
object NativeBarcodeDecoder : CameraBarcodeDecoder {
    @JvmStatic
    private external fun nativeDecodeQrLumaWire(
        sessionId: Int,
        luma: ByteArray,
        width: Int,
        height: Int,
        rowStride: Int,
    ): ByteArray?

    override fun decodeQrLuma(
        sessionId: Int,
        luma: ByteArray,
        width: Int,
        height: Int,
        rowStride: Int,
    ): List<BarcodeDetected> {
        val wire = try {
            nativeDecodeQrLumaWire(sessionId, luma, width, height, rowStride)
        } catch (_: UnsatisfiedLinkError) {
            return emptyList()
        } ?: return emptyList()
        if (wire.isEmpty()) return emptyList()
        return try {
            val r = WireCodec.Reader(wire)
            val count = r.readU32()
            val out = ArrayList<BarcodeDetected>(minOf(count, 64))
            repeat(count) { out.add(BarcodeDetected.decodeWire(r)) }
            out
        } catch (_: Throwable) {
            emptyList()
        }
    }
}

/**
 * Per-session Y-plane barcode scanner handling strided luma extraction, format filtering,
 * UTF-8 byte-length capping, coordinate clamping, and per-code throttling.
 */
internal class BarcodeSessionScanner(
    val config: BarcodeScanConfig,
    private val decoder: CameraBarcodeDecoder,
    private val clockMs: () -> Long = { SystemClock.elapsedRealtime() },
) {
    private val allowedFormats: Set<BarcodeFormat>? =
        config.formats.takeIf { it.isNotEmpty() }?.toSet()
    private val throttleMs: Long =
        (if (config.throttleMs > 0) config.throttleMs else NvCameraPolicy.CAMERA_DEFAULT_BARCODE_THROTTLE_MS).toLong()
    private val recentMs = LinkedHashMap<String, Long>(16, 0.75f, true)
    private var yScratch = ByteArray(0)

    fun processImageProxy(sessionId: Int, image: ImageProxy, emit: (BarcodeDetected) -> Unit) {
        if (!config.enabled) return
        val planes = image.planes
        if (planes.isEmpty()) return
        val w = image.width
        val h = image.height
        if (w <= 0 || h <= 0) return

        val yPlane = planes[0]
        val rowStride = yPlane.rowStride
        val pixelStride = yPlane.pixelStride
        val buf = yPlane.buffer.duplicate()
        buf.rewind()

        val (luma, effStride) = extractLuma(buf, w, h, rowStride, pixelStride) ?: return
        processLuma(sessionId, luma, w, h, effStride, emit)
    }

    internal fun processLuma(
        sessionId: Int,
        luma: ByteArray,
        width: Int,
        height: Int,
        rowStride: Int,
        emit: (BarcodeDetected) -> Unit,
    ) {
        if (!config.enabled || width <= 0 || height <= 0 || rowStride < width) return
        val decoded = decoder.decodeQrLuma(sessionId, luma, width, height, rowStride)
        if (decoded.isEmpty()) return
        val now = clockMs()
        for (item in decoded) {
            if (allowedFormats != null && item.format !in allowedFormats) continue
            val value = truncateUtf8(item.value, NvCameraPolicy.CAMERA_MAX_BARCODE_VALUE_BYTES)
            if (value.isEmpty()) continue
            val key = "${item.format.rawValue}:$value"
            val allowedByThrottle = synchronized(recentMs) {
                val prev = recentMs[key]
                if (prev != null && now >= prev && (now - prev) < throttleMs) {
                    false
                } else {
                    if (recentMs.size >= MAX_THROTTLE_ENTRIES && prev == null) {
                        val oldest = recentMs.entries.firstOrNull()?.key
                        if (oldest != null) recentMs.remove(oldest)
                    }
                    recentMs[key] = now
                    true
                }
            }
            if (!allowedByThrottle) continue
            val x = clampUnit(item.x, 0f, 1f)
            val y = clampUnit(item.y, 0f, 1f)
            val bw = clampUnit(item.width, 0f, 1f - x)
            val bh = clampUnit(item.height, 0f, 1f - y)
            emit(
                BarcodeDetected(
                    sessionId = sessionId,
                    format = item.format,
                    value = value,
                    x = x,
                    y = y,
                    width = bw,
                    height = bh,
                ),
            )
        }
    }

    private fun extractLuma(
        buf: ByteBuffer,
        width: Int,
        height: Int,
        rowStride: Int,
        pixelStride: Int,
    ): Pair<ByteArray, Int>? {
        val remaining = buf.remaining()
        if (pixelStride <= 1) {
            val required = (height - 1) * rowStride + width
            if (rowStride < width || remaining < required) return null
            if (yScratch.size < required) yScratch = ByteArray(required)
            buf.get(yScratch, 0, required)
            return yScratch to rowStride
        }
        val tight = width * height
        if (yScratch.size < tight) yScratch = ByteArray(tight)
        for (row in 0 until height) {
            val rowOff = row * rowStride
            val dstRow = row * width
            for (col in 0 until width) {
                val idx = rowOff + col * pixelStride
                if (idx >= remaining) return null
                yScratch[dstRow + col] = buf.get(idx)
            }
        }
        return yScratch to width
    }

    companion object {
        private const val MAX_THROTTLE_ENTRIES = 64

        internal fun clampUnit(v: Float, lo: Float, hi: Float): Float =
            if (!v.isFinite()) lo else v.coerceIn(lo, hi)

        internal fun truncateUtf8(s: String, maxBytes: Int): String {
            val bytes = s.toByteArray(Charsets.UTF_8)
            if (bytes.size <= maxBytes) return s
            var end = maxBytes
            while (end > 0 && (bytes[end].toInt() and 0xC0) == 0x80) {
                end--
            }
            return String(bytes, 0, end, Charsets.UTF_8)
        }

        internal fun composeFrameCallback(
            session: ManagedCameraSession,
            events: CameraEventDispatcher,
        ): CameraFrameCallback? {
            val scanner = session.barcodeScanner
            val userCb = session.frameCallback
            if (scanner == null) return userCb
            val owner = session.ownerSurfaceToken
            return CameraFrameCallback { sid, image ->
                scanner.processImageProxy(sid, image) { barcode ->
                    events.emitBarcodeDetected(owner, barcode)
                }
                userCb?.onFrame(sid, image)
            }
        }
    }
}
