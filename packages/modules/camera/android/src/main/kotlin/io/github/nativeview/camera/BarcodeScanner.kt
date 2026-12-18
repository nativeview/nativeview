package io.github.nativeview.camera

import android.os.SystemClock
import androidx.camera.core.ImageProxy
import io.github.nativeview.hybrid.BarcodeDetected
import io.github.nativeview.hybrid.BarcodeFormat
import io.github.nativeview.hybrid.BarcodeScanConfig
import io.github.nativeview.hybrid.CameraSessionState
import io.github.nativeview.hybrid.NvCameraBarcodePolicy
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Pure luma (`Y`-plane) QR / barcode decoder seam for [AndroidCameraHost].
 *
 * Production apps link the pure-Rust `rqrr` decoder (`nv_camera_decode_qr_luma_strided_into`) via
 * [NativeBarcodeDecoder] (`libnv_camera_barcode_jni.so` or `libnv_android_shell.so`) with zero
 * Google Play Services dependency and zero luma copies; JVM/Robolectric tests can supply a
 * deterministic decoder directly.
 */
fun interface CameraBarcodeDecoder {
    fun decodeQrLuma(
        sessionId: Int,
        luma: ByteArray,
        width: Int,
        height: Int,
        rowStride: Int,
    ): List<BarcodeDetected>

    /**
     * `true` when [decodeQrLumaDirect] reads straight from a direct [ByteBuffer] without copying
     * the luma plane into a Kotlin [ByteArray].
     */
    val supportsDirectBuffer: Boolean
        get() = false

    /**
     * Zero-copy direct-buffer decode path used by [BarcodeSessionScanner.processImageProxy] when
     * `ImageProxy.planes[0].buffer` is a direct [ByteBuffer].
     */
    fun decodeQrLumaDirect(
        sessionId: Int,
        luma: ByteBuffer,
        offset: Int,
        len: Int,
        width: Int,
        height: Int,
        rowStride: Int,
        pixelStride: Int,
    ): List<BarcodeDetected> {
        throw UnsupportedOperationException("direct buffer decoding is not implemented")
    }
}

/**
 * Default zero-copy JNI bridge to `nativeview-camera`'s pure-Rust `rqrr` QR decoder
 * (`Java_io_github_nativeview_camera_NativeBarcodeDecoder_nativeDecodeQrLumaDirect`).
 *
 * Passes `ImageProxy.planes[0].buffer` (`DirectByteBuffer`) directly to JNI via
 * `GetDirectBufferAddress` (supporting both `pixelStride == 1` and strided `pixelStride > 1`
 * without copying in Kotlin or JNI) and writes decoded wire bytes into a reusable
 * `DirectByteBuffer` (zero per-frame `NewByteArray` allocations).
 *
 * Degrades cleanly to an empty list when the native library is not loaded (e.g., pure JVM tests).
 */
object NativeBarcodeDecoder : CameraBarcodeDecoder {
    private const val INITIAL_OUT_WIRE_CAPACITY = 4096
    private const val MAX_OUT_WIRE_CAPACITY = 16 * 1024 * 1024

    @Volatile
    private var libraryLoadAttempted = false

    @Volatile
    private var nativeAvailable = false

    val isNativeAvailable: Boolean
        get() = nativeAvailable

    val directDecodeCount: Long
        get() = directDecodeCallsForTest

    val fallbackCopyCount: Long
        get() = fallbackCopyCallsForTest

    private val wireLock = Any()
    private var outWireBuf: ByteBuffer =
        ByteBuffer.allocateDirect(INITIAL_OUT_WIRE_CAPACITY).order(ByteOrder.LITTLE_ENDIAN)
    private var strScratch = ByteArray(256)
    private var fallbackDirectInput: ByteBuffer? = null

    @Volatile
    internal var directDecodeCallsForTest: Long = 0L

    @Volatile
    internal var fallbackCopyCallsForTest: Long = 0L

    @Volatile
    internal var outBufReallocsForTest: Long = 0L

    internal fun resetCountersForTest() {
        directDecodeCallsForTest = 0L
        fallbackCopyCallsForTest = 0L
        outBufReallocsForTest = 0L
    }

    override val supportsDirectBuffer: Boolean = true

    /**
     * Decodes QR codes directly from `luma[lumaOffset ..< lumaOffset + lumaLen]` into `outWire`.
     *
     * Return value:
     * - `0`: no QR codes found
     * - `> 0`: number of wire bytes written to `outWire[0 ..< rc)`
     * - `< 0` (`!= Int.MIN_VALUE`): `outWire` capacity is insufficient; `-rc` is the required size
     * - `Int.MIN_VALUE`: invalid arguments or non-direct buffer
     */
    @JvmStatic
    private external fun nativeDecodeQrLumaDirect(
        sessionId: Int,
        luma: ByteBuffer,
        lumaOffset: Int,
        lumaLen: Int,
        width: Int,
        height: Int,
        rowStride: Int,
        pixelStride: Int,
        outWire: ByteBuffer,
    ): Int

    private fun ensureLibraryLoaded() {
        if (libraryLoadAttempted) return
        libraryLoadAttempted = true
        runCatching { System.loadLibrary("nv_camera_barcode_jni") }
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
        if (!luma.isDirect || offset < 0 || len <= 0 || width <= 0 || height <= 0 ||
            rowStride <= 0 || pixelStride <= 0 || offset.toLong() + len.toLong() > luma.capacity().toLong()
        ) {
            return emptyList()
        }
        ensureLibraryLoaded()
        return synchronized(wireLock) {
            directDecodeCallsForTest += 1L
            var rc = try {
                val res = nativeDecodeQrLumaDirect(
                    sessionId, luma, offset, len, width, height, rowStride, pixelStride, outWireBuf,
                )
                nativeAvailable = true
                res
            } catch (_: UnsatisfiedLinkError) {
                nativeAvailable = false
                return@synchronized emptyList()
            }
            if (rc == 0 || rc == Int.MIN_VALUE) {
                return@synchronized emptyList()
            }
            if (rc < 0) {
                val needed = -rc
                if (needed <= 0 || needed > MAX_OUT_WIRE_CAPACITY) {
                    return@synchronized emptyList()
                }
                var nextCap = maxOf(INITIAL_OUT_WIRE_CAPACITY, outWireBuf.capacity())
                while (nextCap < needed && nextCap < MAX_OUT_WIRE_CAPACITY) {
                    nextCap = minOf(nextCap * 2, MAX_OUT_WIRE_CAPACITY)
                }
                if (nextCap < needed) nextCap = needed
                outWireBuf = ByteBuffer.allocateDirect(nextCap).order(ByteOrder.LITTLE_ENDIAN)
                outBufReallocsForTest += 1L
                rc = try {
                    nativeDecodeQrLumaDirect(
                        sessionId, luma, offset, len, width, height, rowStride, pixelStride, outWireBuf,
                    )
                } catch (_: UnsatisfiedLinkError) {
                    return@synchronized emptyList()
                }
                if (rc <= 0) return@synchronized emptyList()
            }
            decodeBarcodesFromDirectBufferLocked(outWireBuf, rc)
        }
    }

    override fun decodeQrLuma(
        sessionId: Int,
        luma: ByteArray,
        width: Int,
        height: Int,
        rowStride: Int,
    ): List<BarcodeDetected> {
        if (luma.isEmpty() || width <= 0 || height <= 0 || rowStride < width) {
            return emptyList()
        }
        ensureLibraryLoaded()
        return synchronized(wireLock) {
            fallbackCopyCallsForTest += 1L
            var direct = fallbackDirectInput
            if (direct == null || direct.capacity() < luma.size) {
                direct = ByteBuffer.allocateDirect(luma.size)
                fallbackDirectInput = direct
            }
            direct.clear()
            direct.put(luma, 0, luma.size)
            decodeQrLumaDirect(sessionId, direct, 0, luma.size, width, height, rowStride, 1)
        }
    }

    internal fun decodeBarcodesFromDirectBufferForTest(buf: ByteBuffer, len: Int): List<BarcodeDetected> =
        synchronized(wireLock) { decodeBarcodesFromDirectBufferLocked(buf, len) }

    private fun decodeBarcodesFromDirectBufferLocked(buf: ByteBuffer, len: Int): List<BarcodeDetected> {
        if (len < 4 || len > buf.capacity()) return emptyList()
        buf.order(ByteOrder.LITTLE_ENDIAN)
        var pos = 0
        val count = buf.getInt(pos)
        pos += 4
        if (count <= 0) return emptyList()
        val out = ArrayList<BarcodeDetected>(minOf(count, 64))
        for (i in 0 until count) {
            // Fixed fields per BarcodeDetected: sessionId(4) + format(1) + valueLen(4) + 4*f32(16) = 25 bytes
            if (pos + 9 > len) return emptyList()
            val sid = buf.getInt(pos)
            pos += 4
            val fmtRaw = buf.get(pos).toInt() and 0xFF
            pos += 1
            val valLen = buf.getInt(pos)
            pos += 4
            if (valLen < 0 || valLen > MAX_OUT_WIRE_CAPACITY || pos + valLen + 16 > len) {
                return emptyList()
            }
            val value = if (valLen == 0) {
                ""
            } else {
                if (strScratch.size < valLen) {
                    strScratch = ByteArray(valLen)
                }
                for (b in 0 until valLen) {
                    strScratch[b] = buf.get(pos + b)
                }
                String(strScratch, 0, valLen, Charsets.UTF_8)
            }
            pos += valLen
            val x = buf.getFloat(pos)
            val y = buf.getFloat(pos + 4)
            val w = buf.getFloat(pos + 8)
            val h = buf.getFloat(pos + 12)
            pos += 16
            out.add(
                BarcodeDetected(
                    sessionId = sid,
                    format = BarcodeFormat.fromRaw(fmtRaw),
                    value = value,
                    x = x,
                    y = y,
                    width = w,
                    height = h,
                ),
            )
        }
        return out
    }
}

/**
 * Per-session Y-plane barcode scanner handling pre-decode QR/throttle gating, zero-copy
 * `DirectByteBuffer` dispatch (including strided `pixelStride >= 1`), format filtering, UTF-8
 * byte-length capping, coordinate clamping, and per-code throttling.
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

    @Volatile
    internal var lumaCopyCountForTest: Long = 0L

    @Volatile
    internal var directDispatchCountForTest: Long = 0L

    internal val yScratchCapacityForTest: Int
        get() = synchronized(scratchLock) { yScratch.size }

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
        val buf = yPlane.buffer
        val pos = buf.position()
        val rem = buf.remaining()
        if (!hasSufficientLuma(rem.toLong(), w, h, rowStride, pixelStride)) return

        val decoded = if (buf.isDirect && decoder.supportsDirectBuffer) {
            val proceed = synchronized(scratchLock) {
                if (!isScanWindowReadyLocked(now)) {
                    false
                } else {
                    lastScanMs = now
                    true
                }
            }
            if (!proceed) return
            directDispatchCountForTest += 1L
            decoder.decodeQrLumaDirect(sessionId, buf, pos, rem, w, h, rowStride, pixelStride)
        } else {
            val dup = buf.duplicate()
            synchronized(scratchLock) {
                if (!isScanWindowReadyLocked(now)) return
                val extracted = extractLumaLocked(dup, w, h, rowStride, pixelStride) ?: return
                lastScanMs = now
                lumaCopyCountForTest += 1L
                decoder.decodeQrLuma(sessionId, extracted.first, w, h, extracted.second)
            }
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
        val remaining = buf.remaining().toLong()
        if (!hasSufficientLuma(remaining, width, height, rowStride, pixelStride)) return null
        if (pixelStride == 1) {
            val required = (height.toLong() - 1L) * rowStride.toLong() + width.toLong()
            if (required <= 0L || required > Int.MAX_VALUE.toLong()) return null
            val reqInt = required.toInt()
            if (yScratch.size < reqInt) yScratch = ByteArray(reqInt)
            buf.get(yScratch, 0, reqInt)
            return yScratch to rowStride
        }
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

        internal fun hasSufficientLuma(
            remaining: Long,
            width: Int,
            height: Int,
            rowStride: Int,
            pixelStride: Int,
        ): Boolean {
            if (width <= 0 || height <= 0 || rowStride <= 0 || pixelStride <= 0 || remaining <= 0L) {
                return false
            }
            val minRowBytes = (width.toLong() - 1L) * pixelStride.toLong() + 1L
            if (minRowBytes <= 0L || rowStride.toLong() < minRowBytes) return false
            val required = (height.toLong() - 1L) * rowStride.toLong() + minRowBytes
            return required > 0L && required <= remaining
        }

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
