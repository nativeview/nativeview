package io.github.nativeview.android.internal

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import io.github.nativeview.host.BoxBorders
import io.github.nativeview.host.BoxShapeNative
import io.github.nativeview.host.generated.NvBoxShadowsView
import io.github.nativeview.host.generated.NvTables
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** [NvShapeShadowPainter]: the API < 28 software-blur path matches the direct BlurMaskFilter path. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvShapeShadowPainterTest {
    /** Rectangle shape `(x, y, w, h)` inset by `insetPx`. */
    private val rectBackend = object : BoxShapeNative.Backend {
        override fun resolveBoxShape(
            shapeBytes: ByteArray, x: Float, y: Float, w: Float, h: Float, insetPx: Float,
            outVerbs: ByteArray?, outCoords: FloatArray?, outCounts: IntArray,
        ): Int {
            val l = x + insetPx; val t = y + insetPx; val r = x + w - insetPx; val b = y + h - insetPx
            if (r <= l || b <= t) return BoxShapeNative.STATUS_INVALID
            outCounts[0] = 5; outCounts[1] = 8
            if (outVerbs == null || outVerbs.size < 5 || outCoords == null || outCoords.size < 8) {
                return BoxShapeNative.STATUS_TRUNCATED
            }
            outVerbs[0] = BoxShapeNative.VERB_MOVE_TO
            for (i in 1..3) outVerbs[i] = BoxShapeNative.VERB_LINE_TO
            outVerbs[4] = BoxShapeNative.VERB_CLOSE
            System.arraycopy(floatArrayOf(l, t, r, t, r, b, l, b), 0, outCoords, 0, 8)
            return BoxShapeNative.STATUS_OK
        }

        override fun boxShapeContainsPoint(shapeBytes: ByteArray, px: Float, py: Float, w: Float, h: Float) = true
    }

    @After
    fun reset() {
        BoxShapeNative.setTestBackend(null)
        NvShapeShadowPainter.forceSoftwareBlur = false
    }

    private fun render(software: Boolean): Bitmap {
        NvShapeShadowPainter.forceSoftwareBlur = software
        val d = NvBoxDrawable(true)
        val borders = BoxBorders.Resolved()
        BoxBorders.resolve(4f, 0, NvTables.Values.BorderStyle.SOLID, null, false, borders)
        d.painter().update(
            NvBoxOutline.of(byteArrayOf(3, 0, 0, 0), 0f, false, 1f, null), null, 0, borders,
            NvBoxShadowsView.decode(java.nio.ByteBuffer.wrap(NvBoxShadowsView.encode(
                NvBoxShadowsView.BoxShadow(10f, 10f, 8f, 0f, 0xFF000000.toInt(), false), // packed alpha-high: opaque black
                NvBoxShadowsView.BoxShadow(0f, 0f, 6f, 2f, 0xFF0000FF.toInt(), true),
            ))),
        )
        d.setBounds(40, 40, 120, 100)
        val bmp = Bitmap.createBitmap(200, 160, Bitmap.Config.ARGB_8888)
        bmp.eraseColor(Color.WHITE)
        val c = Canvas(bmp)
        d.draw(c)
        d.draw(c) // steady frame reuses cached paths, filters, and the scratch bitmap
        return bmp
    }

    @Test
    fun softwareBlurFallbackMatchesHardwarePathOutsideTheViewBounds() {
        BoxShapeNative.setTestBackend(rectBackend)
        val hw = render(software = false)
        val sw = render(software = true)
        // Outer shadow ink below-right of the box, i.e. outside the drawable bounds.
        val outside = sw.getPixel(125, 105)
        assertTrue(
            "outer shadow paints outside the box: hw=${Integer.toHexString(hw.getPixel(125, 105))} " +
                "sw=${Integer.toHexString(outside)} inset=${Integer.toHexString(sw.getPixel(45, 70))}",
            Color.red(outside) < 250,
        )
        // The box interior stays unpainted by the outer shadow (clipped out), inset shadow is red.
        assertTrue("inset shadow paints red at the padding edge", Color.green(sw.getPixel(45, 70)) < 200)
        var maxDiff = 0
        for (x in 0 until 200) for (y in 0 until 160) {
            val a = hw.getPixel(x, y); val b = sw.getPixel(x, y)
            maxDiff = maxOf(maxDiff, kotlin.math.abs(Color.red(a) - Color.red(b)),
                kotlin.math.abs(Color.green(a) - Color.green(b)), kotlin.math.abs(Color.blue(a) - Color.blue(b)))
        }
        assertTrue("software blur matches the direct blur (max channel diff $maxDiff)", maxDiff <= 8)
        assertEquals(Color.WHITE, sw.getPixel(5, 5))
    }
}
