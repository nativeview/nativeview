package io.github.nativeview.camera

import android.os.SystemClock
import androidx.camera.core.ImageProxy
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.BarcodeDetected
import io.github.nativeview.hybrid.BarcodeFormat
import io.github.nativeview.hybrid.BarcodeScanConfig
import io.github.nativeview.hybrid.CameraSessionState
import io.github.nativeview.hybrid.NvCameraBarcodePolicy
import java.nio.ByteBuffer

/**
 * Pure luma (`Y`-plane) QR / barcode decoder seam for [AndroidCameraHost].
 *
 * Production apps link the pure-Rust `rqrr` decoder (`nv_camera_decode_qr_luma_wire`) via
 * [NativeBarcodeDecoder] (`libnv_camera_barcode_jni.so`) with zero Google Play Services
 * dependency; JVM/Robolectric tests can supply a deterministic decoder directly.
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
 * Default JNI bridge to `nativeview-camera`'s pure-Rust `rqrr` QR decoder
 * (`Java_io_github_nativeview_camera_NativeBarcodeDecoder_nativeDecodeQrLumaWire`).
 *
 * Degrades cleanly to an empty list when the native library is not loaded (e.g., pure JVM tests).
 */
object NativeBarcodeDecoder : CameraBarcodeDecoder {
    @Volatile
    private var libraryLoadAttempted = false

    @JvmStatic
    private external fun nativeDecodeQrLumaWire(
        sessionId: Int,
        luma: ByteArray,
        width: Int,
        height: Int,
        rowStride: Int,
    ): ByteArray?

    private fun ensureLibraryLoaded() {
        if (libraryLoadAttempted) return
        libraryLoadAttempted = true
        runCatching { System.loadLibrary("nv_camera_barcode_jni") }
    }

    override fun decodeQrLuma(
        sessionId: Int,
        luma: ByteArray,
        width: Int,
        height: Int,
        rowStride: Int,
    ): List<BarcodeDetected> {
        ensureLibraryLoaded()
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
 * Per-session Y-plane barcode scanner handling pre-decode QR/throttle gating, strided luma
 * extraction, format filtering, UTF-8 byte-length capping, coordinate clamping, and per-code
 * throttling.
 */
internal class BarcodeSessionScanner(
    val config: BarcodeScanConfig,
    private val decoder: CameraBarcodeDecoder,
    private val clockMs: () -> Long = { SystemClock.elapsedRealtime() },
) {
    private val allowedFormats: Set<BarcodeFormat>? =
        config.formats.takeIf { it.isNotEmpty() }?.toSet()
    private val qrAllowed: Boolean = allowedFormats == null || BarcodeFormat.Qr in allowedFormats
    private val throttleMs: Long =
        (if (config.throttleMs > 0) config.throttleMs else NvCameraBarcodePolicy.CAMERA_DEFAULT_BARCODE_THROTTLE_MS).toLong()
    private val scanIntervalMs: Long =
        minOf(throttleMs, NvCameraBarcodePolicy.CAMERA_DEFAULT_BARCODE_THROTTLE_MS.toLong())
    private val recentMs = LinkedHashMap<String, Long>(16, 0.75f, true)
    private val scratchLock = Any()
    private var yScratch = ByteArray(0)
    private var lastScanMs: Long = Long.MIN_VALUE

    private fun isScanWindowReadyLocked(now: Long): Boolean =
        lastScanMs == Long.MIN_VALUE || now < lastScanMs || (now - lastScanMs) >= scanIntervalMs

    fun processImageProxy(sessionId: Int, image: ImageProxy, emit: (BarcodeDetected) -> Unit) {
        if (!config.enabled || !qrAllowed) return
        val now = clockMs()
        if (!synchronized(scratchLock) { isScanWindowReadyLocked(now) }) return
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

        val decoded = synchronized(scratchLock) {
            if (!isScanWindowReadyLocked(now)) return
            val extracted = extractLumaLocked(buf, w, h, rowStride, pixelStride) ?: return
            lastScanMs = now
            decoder.decodeQrLuma(sessionId, extracted.first, w, h, extracted.second)
        }
        emitDecoded(sessionId, decoded, now, emit)
    }

    internal fun processLuma(
        sessionId: Int,
        luma: ByteArray,
        width: Int,
        height: Int,
        rowStride: Int,
        emit: (BarcodeDetected) -> Unit,
    ) {
        if (!config.enabled || !qrAllowed || width <= 0 || height <= 0 || rowStride < width) return
        val now = clockMs()
        val decoded = synchronized(scratchLock) {
            if (!isScanWindowReadyLocked(now)) return
            lastScanMs = now
            decoder.decodeQrLuma(sessionId, luma, width, height, rowStride)
        }
        emitDecoded(sessionId, decoded, now, emit)
    }

    private fun emitDecoded(
        sessionId: Int,
        decoded: List<BarcodeDetected>,
        now: Long,
        emit: (BarcodeDetected) -> Unit,
    ) {
        if (decoded.isEmpty()) return
        for (item in decoded) {
            if (allowedFormats != null && item.format !in allowedFormats) continue
            val value = truncateUtf8(item.value, NvCameraBarcodePolicy.CAMERA_MAX_BARCODE_VALUE_BYTES)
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

    internal fun extractLuma(
        buf: ByteBuffer,
        width: Int,
        height: Int,
        rowStride: Int,
        pixelStride: Int,
    ): Pair<ByteArray, Int>? = synchronized(scratchLock) {
        val (arr, stride) = extractLumaLocked(buf, width, height, rowStride, pixelStride) ?: return null
        val used = if (pixelStride == 1) (height - 1) * stride + width else width * height
        arr.copyOf(used) to stride
    }

    private fun extractLumaLocked(
        buf: ByteBuffer,
        width: Int,
        height: Int,
        rowStride: Int,
        pixelStride: Int,
    ): Pair<ByteArray, Int>? {
        if (width <= 0 || height <= 0 || rowStride <= 0 || pixelStride <= 0) return null
        val remaining = buf.remaining().toLong()
        if (remaining <= 0L) return null
        if (pixelStride == 1) {
            if (rowStride < width) return null
            val required = (height.toLong() - 1L) * rowStride.toLong() + width.toLong()
            if (required <= 0L || required > Int.MAX_VALUE.toLong() || remaining < required) return null
            val reqInt = required.toInt()
            if (yScratch.size < reqInt) yScratch = ByteArray(reqInt)
            buf.get(yScratch, 0, reqInt)
            return yScratch to rowStride
        }
        val minRowBytes = (width.toLong() - 1L) * pixelStride.toLong() + 1L
        if (minRowBytes <= 0L || rowStride.toLong() < minRowBytes) return null
        val required = (height.toLong() - 1L) * rowStride.toLong() + minRowBytes
        if (required <= 0L || remaining < required) return null
        val tight = width.toLong() * height.toLong()
        if (tight <= 0L || tight > Int.MAX_VALUE.toLong()) return null
        val tightInt = tight.toInt()
        if (yScratch.size < tightInt) yScratch = ByteArray(tightInt)
        val basePos = buf.position().toLong()
        for (row in 0 until height) {
            val rowOff = row.toLong() * rowStride.toLong()
            val dstRow = row * width
            for (col in 0 until width) {
                val rel = rowOff + col.toLong() * pixelStride.toLong()
                if (rel < 0L || rel >= remaining) return null
                val absIdx = basePos + rel
                if (absIdx < 0L || absIdx > Int.MAX_VALUE.toLong()) return null
                yScratch[dstRow + col] = buf.get(absIdx.toInt())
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
            lock: Any,
            events: CameraEventDispatcher,
            forceAttach: Boolean = false,
        ): CameraFrameCallback? {
            if (!forceAttach && session.barcodeScanner == null && session.frameCallback == null) {
                return null
            }
            val owner = session.ownerSurfaceToken
            return CameraFrameCallback { sid, image ->
                val (scanner, userCb) = synchronized(lock) {
                    if (session.state == CameraSessionState.Closed) {
                        null to null
                    } else {
                        session.barcodeScanner to session.frameCallback
                    }
                }
                scanner?.processImageProxy(sid, image) { barcode ->
                    events.emitBarcodeDetected(owner, barcode)
                }
                userCb?.onFrame(sid, image)
            }
        }
    }
}
