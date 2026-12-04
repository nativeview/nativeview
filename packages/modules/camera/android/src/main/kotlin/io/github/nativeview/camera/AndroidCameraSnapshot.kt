package io.github.nativeview.camera

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageFormat
import android.graphics.Rect
import android.graphics.YuvImage
import androidx.camera.core.ImageProxy
import androidx.camera.view.PreviewView
import androidx.exifinterface.media.ExifInterface
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CapturedPhoto
import io.github.nativeview.hybrid.PhotoCaptureFormat
import io.github.nativeview.hybrid.SnapshotOptions
import java.io.File
import java.io.FileOutputStream
import java.lang.ref.WeakReference
import java.util.concurrent.Executor
import java.util.concurrent.ExecutorService
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Instant preview-frame snapshot helper for [CameraXSessionPipeline] (`takeSnapshot`).
 *
 * Prefers [PreviewView.getBitmap] on `mainExecutor` when a [PreviewView] is bound, falling back to
 * a single reusable NV21 buffer populated from [androidx.camera.core.ImageAnalysis] (zero per-frame
 * heap allocations after warm-up). Never invokes `ImageCapture.takePicture()`.
 */
internal class CameraXSnapshotHelper(
    private val appContext: Context,
    private val mainExecutor: Executor,
    private val ioExecutor: ExecutorService,
    private val released: AtomicBoolean,
    private val nv21JpegEncoder: (ByteArray, Int, Int, Int, File) -> Boolean = ::encodeNv21ToJpegFile,
) {
    private val lock = Any()
    private var previewViewRef: WeakReference<PreviewView>? = null
    private var latestNv21: ByteArray? = null
    private var latestWidth: Int = 0
    private var latestHeight: Int = 0
    private var latestRotationDeg: Int = 0
    private var latestTimestampNs: Long = 0L

    fun setPreviewView(view: PreviewView?) {
        synchronized(lock) {
            previewViewRef = view?.let(::WeakReference)
        }
    }

    fun hasPreviewView(): Boolean = synchronized(lock) { previewViewRef?.get() != null }

    fun clearCachedFrame() {
        synchronized(lock) {
            latestWidth = 0
            latestHeight = 0
            latestRotationDeg = 0
            latestTimestampNs = 0L
        }
    }

    fun release() {
        synchronized(lock) {
            previewViewRef = null
            latestNv21 = null
            latestWidth = 0
            latestHeight = 0
            latestRotationDeg = 0
            latestTimestampNs = 0L
        }
    }

    fun updateFromImageProxy(image: ImageProxy) {
        if (released.get() || image.format != ImageFormat.YUV_420_888 || image.planes.size < 3) return
        val w = image.width
        val h = image.height
        if (w <= 0 || h <= 0) return
        val needed = w * h + (w * h) / 2
        synchronized(lock) {
            // Skip per-frame Kotlin YUV->NV21 copy when a PreviewView is bound (uses PreviewView.bitmap).
            if (previewViewRef?.get() != null) return
            var buf = latestNv21
            if (buf == null || buf.size < needed) {
                buf = ByteArray(needed)
                latestNv21 = buf
            }
            copyYuv420ToNv21(image, w, h, buf)
            latestWidth = w
            latestHeight = h
            latestRotationDeg = normalizeRightAngle(image.imageInfo.rotationDegrees)
            latestTimestampNs = image.imageInfo.timestamp.takeIf { it > 0L } ?: System.nanoTime()
        }
    }

    private fun executeOnIoOrCancel(
        bmp: Bitmap?,
        onDone: (Int, CapturedPhoto?) -> Unit,
        task: () -> Unit,
    ) {
        if (released.get()) {
            bmp?.recycle()
            onDone(WireCodec.ModStatus.CANCELLED.code, null)
            return
        }
        try {
            ioExecutor.execute(task)
        } catch (_: RejectedExecutionException) {
            bmp?.recycle()
            onDone(WireCodec.ModStatus.CANCELLED.code, null)
        }
    }

    fun takeSnapshot(
        opts: SnapshotOptions,
        isFront: Boolean,
        onDone: (Int, CapturedPhoto?) -> Unit,
    ) {
        if (opts.format != PhotoCaptureFormat.Jpeg) {
            return onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
        }
        if (released.get()) {
            return onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
        }
        val quality = CameraPolicySupport.normalizeSnapshotQuality(opts.quality)
        val outFile = opts.outputPath?.takeIf { it.isNotBlank() }?.let(::File)
            ?: File(appContext.cacheDir, "nv_camera_snapshot_${System.nanoTime()}.jpg")
        val view = synchronized(lock) { previewViewRef?.get() }
        if (view != null) {
            try {
                mainExecutor.execute {
                    if (released.get()) {
                        onDone(WireCodec.ModStatus.CANCELLED.code, null)
                        return@execute
                    }
                    val bmp = runCatching { view.bitmap }.getOrNull()
                    if (bmp != null) {
                        executeOnIoOrCancel(bmp, onDone) {
                            writeBitmapSnapshot(bmp, outFile, quality, isFront, onDone)
                        }
                    } else {
                        executeOnIoOrCancel(null, onDone) {
                            writeCachedYuvSnapshot(outFile, quality, isFront, onDone)
                        }
                    }
                }
            } catch (_: RejectedExecutionException) {
                onDone(WireCodec.ModStatus.CANCELLED.code, null)
            }
        } else {
            executeOnIoOrCancel(null, onDone) {
                writeCachedYuvSnapshot(outFile, quality, isFront, onDone)
            }
        }
    }

    internal fun writeBitmapSnapshot(
        bmp: Bitmap,
        outFile: File,
        quality: Int,
        isFront: Boolean,
        onDone: (Int, CapturedPhoto?) -> Unit,
    ) {
        try {
            if (released.get()) return onDone(WireCodec.ModStatus.CANCELLED.code, null)
            outFile.parentFile?.mkdirs()
            val ok = FileOutputStream(outFile).use { fos ->
                bmp.compress(Bitmap.CompressFormat.JPEG, quality, fos)
            }
            if (!ok) {
                outFile.delete()
                return onDone(WireCodec.ModStatus.IO_ERROR.code, null)
            }
            onDone(
                WireCodec.ModStatus.OK.code,
                CapturedPhoto(
                    filePath = outFile.absolutePath,
                    width = bmp.width,
                    height = bmp.height,
                    orientationDeg = 0,
                    isMirrored = isFront,
                    timestampNs = System.nanoTime(),
                    rawFilePath = null,
                    iso = 0f,
                    exposureDurationNs = 0L,
                    apertureFNumber = 0f,
                    focalLengthMm = 0f,
                ),
            )
        } catch (_: Throwable) {
            outFile.delete()
            onDone(WireCodec.ModStatus.IO_ERROR.code, null)
        } finally {
            bmp.recycle()
        }
    }

    internal fun writeCachedYuvSnapshot(
        outFile: File,
        quality: Int,
        isFront: Boolean,
        onDone: (Int, CapturedPhoto?) -> Unit,
    ) {
        if (released.get()) return onDone(WireCodec.ModStatus.CANCELLED.code, null)
        val nv21Copy: ByteArray
        val w: Int
        val h: Int
        val rot: Int
        val tsNs: Long
        synchronized(lock) {
            val src = latestNv21
            w = latestWidth
            h = latestHeight
            rot = latestRotationDeg
            tsNs = latestTimestampNs
            val needed = w * h + (w * h) / 2
            if (src == null || w <= 0 || h <= 0 || src.size < needed) {
                return onDone(WireCodec.ModStatus.NOT_FOUND.code, null)
            }
            nv21Copy = src.copyOf(needed)
        }
        try {
            outFile.parentFile?.mkdirs()
            val ok = nv21JpegEncoder(nv21Copy, w, h, quality, outFile)
            if (!ok) {
                outFile.delete()
                return onDone(WireCodec.ModStatus.IO_ERROR.code, null)
            }
            val exifOrient = toExifOrientation(rot, isFront)
            if (exifOrient != ExifInterface.ORIENTATION_NORMAL) {
                runCatching {
                    ExifInterface(outFile.absolutePath).apply {
                        setAttribute(ExifInterface.TAG_ORIENTATION, exifOrient.toString())
                        saveAttributes()
                    }
                }
            }
            onDone(
                WireCodec.ModStatus.OK.code,
                CapturedPhoto(
                    filePath = outFile.absolutePath,
                    width = w,
                    height = h,
                    orientationDeg = rot,
                    isMirrored = isFront,
                    timestampNs = tsNs,
                    rawFilePath = null,
                    iso = 0f,
                    exposureDurationNs = 0L,
                    apertureFNumber = 0f,
                    focalLengthMm = 0f,
                ),
            )
        } catch (_: Throwable) {
            outFile.delete()
            onDone(WireCodec.ModStatus.IO_ERROR.code, null)
        }
    }

    internal companion object {
        fun encodeNv21ToJpegFile(nv21: ByteArray, w: Int, h: Int, quality: Int, outFile: File): Boolean {
            val yuv = YuvImage(nv21, ImageFormat.NV21, w, h, null)
            return FileOutputStream(outFile).use { fos ->
                yuv.compressToJpeg(Rect(0, 0, w, h), quality, fos)
            }
        }

        fun normalizeRightAngle(deg: Int): Int = (((deg / 90) % 4 + 4) % 4) * 90

        fun toExifOrientation(deg: Int, mirrored: Boolean): Int = when (normalizeRightAngle(deg)) {
            90 -> if (mirrored) ExifInterface.ORIENTATION_TRANSPOSE else ExifInterface.ORIENTATION_ROTATE_90
            180 -> if (mirrored) ExifInterface.ORIENTATION_FLIP_VERTICAL else ExifInterface.ORIENTATION_ROTATE_180
            270 -> if (mirrored) ExifInterface.ORIENTATION_TRANSVERSE else ExifInterface.ORIENTATION_ROTATE_270
            else -> if (mirrored) ExifInterface.ORIENTATION_FLIP_HORIZONTAL else ExifInterface.ORIENTATION_NORMAL
        }

        fun copyYuv420ToNv21(image: ImageProxy, w: Int, h: Int, out: ByteArray) {
            val yPlane = image.planes[0]
            val uPlane = image.planes[1]
            val vPlane = image.planes[2]
            val yBuf = yPlane.buffer.duplicate()
            val uBuf = uPlane.buffer.duplicate()
            val vBuf = vPlane.buffer.duplicate()
            val yRow = yPlane.rowStride
            val yPix = yPlane.pixelStride
            var pos = 0
            for (r in 0 until h) {
                val base = r * yRow
                if (yPix == 1) {
                    yBuf.position(base)
                    yBuf.get(out, pos, w)
                    pos += w
                } else {
                    for (c in 0 until w) {
                        out[pos++] = yBuf.get(base + c * yPix)
                    }
                }
            }
            val cw = w / 2
            val ch = h / 2
            val uRow = uPlane.rowStride
            val vRow = vPlane.rowStride
            val uPix = uPlane.pixelStride
            val vPix = vPlane.pixelStride
            for (r in 0 until ch) {
                val uBase = r * uRow
                val vBase = r * vRow
                for (c in 0 until cw) {
                    out[pos++] = vBuf.get(vBase + c * vPix)
                    out[pos++] = uBuf.get(uBase + c * uPix)
                }
            }
        }
    }
}
