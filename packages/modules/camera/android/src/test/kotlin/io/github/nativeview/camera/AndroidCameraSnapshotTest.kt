package io.github.nativeview.camera

import android.graphics.Bitmap
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.Rect
import android.media.Image
import android.os.Build
import androidx.camera.core.ImageInfo
import androidx.camera.core.ImageProxy
import androidx.camera.core.impl.TagBundle
import androidx.camera.core.impl.utils.ExifData
import androidx.camera.view.PreviewView
import androidx.exifinterface.media.ExifInterface
import io.github.nativeview.camera.CameraFixtures.FakePipeline
import io.github.nativeview.camera.CameraFixtures.createHost
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CapturedPhoto
import io.github.nativeview.hybrid.PhotoCaptureFormat
import io.github.nativeview.hybrid.SnapshotOptions
import java.io.File
import java.nio.ByteBuffer
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class AndroidCameraSnapshotTest {

    private fun makeFakeYuvProxy(
        w: Int,
        h: Int,
        yRowStride: Int,
        uvRowStride: Int,
        uvPixelStride: Int,
        rotationDeg: Int,
        tsNs: Long,
    ): Pair<ImageProxy, Array<ByteBuffer>> {
        val yBuf = ByteBuffer.allocate(yRowStride * h)
        for (r in 0 until h) {
            for (c in 0 until w) {
                yBuf.put(r * yRowStride + c, ((r * 17 + c * 7) and 0xFF).toByte())
            }
        }
        val ch = h / 2
        val cw = w / 2
        val uBuf = ByteBuffer.allocate(uvRowStride * ch + uvPixelStride)
        val vBuf = ByteBuffer.allocate(uvRowStride * ch + uvPixelStride)
        for (r in 0 until ch) {
            for (c in 0 until cw) {
                uBuf.put(r * uvRowStride + c * uvPixelStride, 110.toByte())
                vBuf.put(r * uvRowStride + c * uvPixelStride, 145.toByte())
            }
        }
        yBuf.position(0)
        uBuf.position(0)
        vBuf.position(0)

        fun plane(buf: ByteBuffer, row: Int, pix: Int): ImageProxy.PlaneProxy = object : ImageProxy.PlaneProxy {
            override fun getRowStride(): Int = row
            override fun getPixelStride(): Int = pix
            override fun getBuffer(): ByteBuffer = buf
        }

        val planes = arrayOf(
            plane(yBuf, yRowStride, 1),
            plane(uBuf, uvRowStride, uvPixelStride),
            plane(vBuf, uvRowStride, uvPixelStride),
        )
        val info = object : ImageInfo {
            override fun getTagBundle(): TagBundle = TagBundle.emptyBundle()
            override fun getTimestamp(): Long = tsNs
            override fun getRotationDegrees(): Int = rotationDeg
            override fun getSensorToBufferTransformMatrix(): Matrix = Matrix()
            override fun populateExifData(exifBuilder: ExifData.Builder) {}
        }
        val proxy = object : ImageProxy {
            override fun close() {}
            override fun getCropRect(): Rect = Rect(0, 0, w, h)
            override fun setCropRect(rect: Rect?) {}
            override fun getFormat(): Int = ImageFormat.YUV_420_888
            override fun getHeight(): Int = h
            override fun getWidth(): Int = w
            override fun getPlanes(): Array<ImageProxy.PlaneProxy> = planes
            override fun getImageInfo(): ImageInfo = info
            @androidx.camera.core.ExperimentalGetImage override fun getImage(): Image? = null
        }
        return proxy to arrayOf(yBuf, uBuf, vBuf)
    }

    @Test
    fun hostTakeSnapshotAndCameraXSnapshotHelperPathsExifStrideAndReleaseRace() {
        val ctx = RuntimeEnvironment.getApplication()
        val pipes = ArrayList<FakePipeline>()

        // 1. Host takeSnapshot: early-bound PreviewView forwarding, active OK, RAW UNSUPPORTED,
        //    foreign surface NOT_FOUND, paused session NOT_FOUND.
        createHost(granted = true, pipelinesOut = pipes).use { host ->
            val earlyView = PreviewView(ctx)
            host.setPreviewSurfaceProvider(1, earlyView.surfaceProvider, earlyView)
            var sid = -1
            host.openSession(42L, 1L, CameraSessionConfig(deviceId = "0", active = true)) { _, id -> sid = id!! }
            assertEquals(1, sid)
            assertTrue(pipes.single().lastPreviewView === earlyView)

            var snapSt = -1
            var snapPhoto: CapturedPhoto? = null
            host.takeSnapshot(42L, 10L, sid, SnapshotOptions(quality = 0, outputPath = "/tmp/a.jpg", format = PhotoCaptureFormat.Jpeg)) { st, p ->
                snapSt = st
                snapPhoto = p
            }
            assertEquals(WireCodec.ModStatus.OK.code, snapSt)
            assertNotNull(snapPhoto)
            assertEquals("/tmp/a.jpg", snapPhoto!!.filePath)
            assertEquals(0f, snapPhoto!!.iso, 0f)

            var rawSt = -1
            host.takeSnapshot(42L, 11L, sid, SnapshotOptions(quality = 85, outputPath = null, format = PhotoCaptureFormat.RawDng)) { st, _ ->
                rawSt = st
            }
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, rawSt)

            var foreignSt = -1
            host.takeSnapshot(99L, 12L, sid, SnapshotOptions(quality = 85, outputPath = null, format = PhotoCaptureFormat.Jpeg)) { st, _ ->
                foreignSt = st
            }
            assertEquals(WireCodec.ModStatus.NOT_FOUND.code, foreignSt)

            host.setActive(42L, sid, false)
            var pausedSt = -1
            host.takeSnapshot(42L, 13L, sid, SnapshotOptions(quality = 85, outputPath = null, format = PhotoCaptureFormat.Jpeg)) { st, _ ->
                pausedSt = st
            }
            assertEquals(WireCodec.ModStatus.NOT_FOUND.code, pausedSt)
        }

        // 2. CameraXSnapshotHelper: copyYuv420ToNv21 preserves plane buffer position(), writes valid
        //    JPEG with EXIF orientation, skips YUV copy when PreviewView bound, recycles bitmap,
        //    and handles shutdown ioExecutor release race cleanly with CANCELLED.
        val ioExec = Executors.newSingleThreadExecutor()
        val released = AtomicBoolean(false)
        val helper = CameraXSnapshotHelper(ctx, Executor { it.run() }, ioExec, released) { _, w, h, q, file ->
            val b = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
            try {
                file.outputStream().use { fos -> b.compress(Bitmap.CompressFormat.JPEG, q, fos) }
            } finally {
                b.recycle()
            }
        }
        val tmpDir = File(ctx.cacheDir, "snap-helper-test-${System.nanoTime()}").apply { mkdirs() }
        try {
            // Empty cache -> NOT_FOUND.
            val emptyLatch = CountDownLatch(1)
            var emptySt = -99
            helper.takeSnapshot(SnapshotOptions(quality = 85, outputPath = null, format = PhotoCaptureFormat.Jpeg), isFront = false) { st, _ ->
                emptySt = st
                emptyLatch.countDown()
            }
            assertTrue(emptyLatch.await(3, TimeUnit.SECONDS))
            assertEquals(WireCodec.ModStatus.NOT_FOUND.code, emptySt)

            // Padded YUV_420_888 stride (yRowStride = 12 for w = 8, uvPixelStride = 2) MUST NOT mutate position().
            val (proxy, bufs) = makeFakeYuvProxy(w = 8, h = 8, yRowStride = 12, uvRowStride = 10, uvPixelStride = 2, rotationDeg = 90, tsNs = 777L)
            val nv21 = ByteArray(8 * 8 + (8 * 8) / 2)
            CameraXSnapshotHelper.copyYuv420ToNv21(proxy, 8, 8, nv21)
            assertEquals(0, bufs[0].position())
            assertEquals(0, bufs[1].position())
            assertEquals(0, bufs[2].position())
            assertEquals(((1 * 17 + 2 * 7) and 0xFF).toByte(), nv21[1 * 8 + 2])
            assertEquals(145.toByte(), nv21[64])
            assertEquals(110.toByte(), nv21[65])

            // updateFromImageProxy + writeCachedYuvSnapshot writes EXIF orientation tag (rot=90, front=true -> TRANSPOSE=5).
            helper.updateFromImageProxy(proxy)
            val yuvOut = File(tmpDir, "nested/yuv_snap.jpg")
            val yuvLatch = CountDownLatch(1)
            var yuvSt = -99
            var yuvPhoto: CapturedPhoto? = null
            helper.takeSnapshot(SnapshotOptions(quality = 0, outputPath = yuvOut.absolutePath, format = PhotoCaptureFormat.Jpeg), isFront = true) { st, p ->
                yuvSt = st
                yuvPhoto = p
                yuvLatch.countDown()
            }
            assertTrue(yuvLatch.await(3, TimeUnit.SECONDS))
            assertEquals(WireCodec.ModStatus.OK.code, yuvSt)
            assertNotNull(yuvPhoto)
            assertEquals(90, yuvPhoto!!.orientationDeg)
            assertTrue(yuvPhoto!!.isMirrored)
            assertTrue(yuvOut.exists() && yuvOut.length() > 16L)
            val exif = ExifInterface(yuvOut.absolutePath)
            assertEquals(ExifInterface.ORIENTATION_TRANSPOSE, exif.getAttributeInt(ExifInterface.TAG_ORIENTATION, -1))

            // When PreviewView is bound, updateFromImageProxy skips per-frame NV21 copy.
            helper.clearCachedFrame()
            val pv = PreviewView(ctx)
            helper.setPreviewView(pv)
            helper.updateFromImageProxy(proxy)
            var skippedSt = -99
            val skipLatch = CountDownLatch(1)
            helper.writeCachedYuvSnapshot(File(tmpDir, "skip.jpg"), 85, false) { st, _ ->
                skippedSt = st
                skipLatch.countDown()
            }
            assertTrue(skipLatch.await(3, TimeUnit.SECONDS))
            assertEquals(WireCodec.ModStatus.NOT_FOUND.code, skippedSt)

            // writeBitmapSnapshot compresses JPEG and recycles bitmap.
            val bmp = Bitmap.createBitmap(16, 12, Bitmap.Config.ARGB_8888)
            val bmpOut = File(tmpDir, "bmp_snap.jpg")
            var bmpSt = -99
            var bmpPhoto: CapturedPhoto? = null
            helper.writeBitmapSnapshot(bmp, bmpOut, 85, false) { st, p ->
                bmpSt = st
                bmpPhoto = p
            }
            assertEquals(WireCodec.ModStatus.OK.code, bmpSt)
            assertTrue(bmp.isRecycled)
            assertTrue(bmpOut.exists() && bmpOut.length() > 16L)
            assertEquals(16, bmpPhoto!!.width)
            assertEquals(12, bmpPhoto!!.height)

            // Release race: shut down ioExecutor without setting released=true -> must invoke onDone(CANCELLED) without throwing.
            helper.setPreviewView(null)
            ioExec.shutdownNow()
            var raceSt = -99
            helper.takeSnapshot(SnapshotOptions(quality = 85, outputPath = null, format = PhotoCaptureFormat.Jpeg), isFront = false) { st, _ ->
                raceSt = st
            }
            assertEquals(WireCodec.ModStatus.CANCELLED.code, raceSt)
        } finally {
            ioExec.shutdownNow()
            tmpDir.deleteRecursively()
        }
    }
}
