package io.github.nativeview.modules.image

import android.graphics.Bitmap
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.ByteArrayOutputStream

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvHardwareBitmapTest {
    private fun samplePngBytes(): ByteArray {
        val bmp = Bitmap.createBitmap(16, 16, Bitmap.Config.ARGB_8888)
        bmp.eraseColor(0xFF336699.toInt())
        val out = ByteArrayOutputStream()
        bmp.compress(Bitmap.CompressFormat.PNG, 100, out)
        bmp.recycle()
        return out.toByteArray()
    }

    @Test
    fun decodesPngCleanlyWithHardwarePreferenceAndSoftwareFallback() {
        val prev = NvBitmapDecoder.preferHardwareBitmaps
        try {
            NvBitmapDecoder.preferHardwareBitmaps = true
            val png = samplePngBytes()
            val decoded = NvBitmapDecoder.decodeScaledSync(null, png, null, 16, 16, 0)
            assertNotNull(decoded)
            assertEquals(16, decoded!!.bitmap.width)
            assertEquals(16, decoded.bitmap.height)

            // Software readback helper is a no-op for non-hardware bitmaps and never returns null.
            val sw = NvBitmapDecoder.ensureSoftwareBitmap(decoded.bitmap)
            assertNotNull(sw)
            assertFalse(NvBitmapDecoder.isHardwareBitmap(sw))
            if (!NvBitmapDecoder.isHardwareBitmap(decoded.bitmap)) {
                assertSame(decoded.bitmap, sw)
            }
        } finally {
            NvBitmapDecoder.preferHardwareBitmaps = prev
        }
    }

    @Test
    @Config(sdk = [27])
    fun api26And27OptionsPreferHardwareConfigWhenEnabled() {
        val prev = NvBitmapDecoder.preferHardwareBitmaps
        try {
            NvBitmapDecoder.preferHardwareBitmaps = true
            val opts = NvBitmapDecoder.buildSampleOptions(512, 512, 256, 256, 0)
            assertEquals(Bitmap.Config.HARDWARE, opts.inPreferredConfig)

            NvBitmapDecoder.preferHardwareBitmaps = false
            val swOpts = NvBitmapDecoder.buildSampleOptions(512, 512, 256, 256, 0)
            assertTrue(swOpts.inPreferredConfig != Bitmap.Config.HARDWARE)
        } finally {
            NvBitmapDecoder.preferHardwareBitmaps = prev
        }
    }

    @Test
    fun ensureSoftwareBitmapHandlesNullRecycledAndCanvasResolutionSafely() {
        org.junit.Assert.assertNull(NvBitmapDecoder.ensureSoftwareBitmap(null))
        org.junit.Assert.assertNull(NvBitmapDecoder.resolveForCanvas(null, false))
        val bmp = Bitmap.createBitmap(8, 8, Bitmap.Config.ARGB_8888)
        assertSame(bmp, NvBitmapDecoder.resolveForCanvas(bmp, true))
        assertSame(bmp, NvBitmapDecoder.resolveForCanvas(bmp, false))
        bmp.recycle()
        org.junit.Assert.assertNull(NvBitmapDecoder.ensureSoftwareBitmap(bmp))
        org.junit.Assert.assertNull(NvBitmapDecoder.resolveForCanvas(bmp, false))
    }
}
