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
        NvMaskPainter.forceLegacyClipOut = false
    }

    @Test
    fun scalarCircularAndContinuousShadowsPaintOuterAndInset() {
        BoxShapeNative.setTestBackend(rectBackend)
        for (continuous in booleanArrayOf(false, true)) {
            val d = NvBoxDrawable(true)
            val borders = BoxBorders.Resolved()
            BoxBorders.resolve(2f, 0, NvTables.Values.BorderStyle.SOLID, null, false, borders)
            d.painter().update(
                NvBoxOutline.of(null, 16f, continuous, 1f, null), null, 0, borders,
                NvBoxShadowsView.decode(java.nio.ByteBuffer.wrap(NvBoxShadowsView.encode(
                    NvBoxShadowsView.BoxShadow(8f, 8f, 6f, 0f, 0xFF000000.toInt(), false),
                    NvBoxShadowsView.BoxShadow(0f, 0f, 6f, 2f, 0xFF0000FF.toInt(), true),
                ))),
            )
            assertTrue("shadow-only scalar box is visible (continuous=$continuous)", d.painter().isVisible())
            d.setBounds(40, 40, 120, 100)
            val bmp = Bitmap.createBitmap(200, 160, Bitmap.Config.ARGB_8888)
            bmp.eraseColor(Color.WHITE)
            d.draw(Canvas(bmp))
            assertTrue("outer shadow paints outside scalar box (continuous=$continuous)", Color.red(bmp.getPixel(123, 103)) < 250)
            assertTrue("inset shadow paints inside scalar box (continuous=$continuous)", Color.green(bmp.getPixel(44, 70)) < 200)
            assertEquals("far corner stays white", Color.WHITE, bmp.getPixel(5, 5))
        }
    }

    @Test
    fun cutoutMaskClipsOutOverlappingHolesOnModernAndLegacyPaths() {
        // Two overlapping shapes encoded via test backend: shape tag 1 = [10..50, 10..50], tag 2 = [30..70, 10..50].
        BoxShapeNative.setTestBackend(object : BoxShapeNative.Backend {
            override fun resolveBoxShape(
                shapeBytes: ByteArray, x: Float, y: Float, w: Float, h: Float, insetPx: Float,
                outVerbs: ByteArray?, outCoords: FloatArray?, outCounts: IntArray,
            ): Int {
                val tag = shapeBytes[0].toInt() and 0xFF
                val l = if (tag == 1) 10f else 30f
                val r = if (tag == 1) 50f else 70f
                outCounts[0] = 5; outCounts[1] = 8
                if (outVerbs == null || outVerbs.size < 5 || outCoords == null || outCoords.size < 8) {
                    return BoxShapeNative.STATUS_TRUNCATED
                }
                outVerbs[0] = BoxShapeNative.VERB_MOVE_TO
                for (i in 1..3) outVerbs[i] = BoxShapeNative.VERB_LINE_TO
                outVerbs[4] = BoxShapeNative.VERB_CLOSE
                System.arraycopy(floatArrayOf(l, 10f, r, 10f, r, 50f, l, 50f), 0, outCoords, 0, 8)
                return BoxShapeNative.STATUS_OK
            }
            override fun boxShapeContainsPoint(shapeBytes: ByteArray, px: Float, py: Float, w: Float, h: Float) = true
        })
        val buf = java.nio.ByteBuffer.allocate(7 * 4).order(java.nio.ByteOrder.LITTLE_ENDIAN)
        buf.putInt(io.github.nativeview.host.generated.NvRuntimeAbi.MASK_IMAGE_TAG_CUTOUT)
            .putInt(0).putInt(2).putInt(6).putInt(7).putInt(1).putInt(2).flip()
        val mask = io.github.nativeview.host.generated.NvMaskImageView.decode(buf)!!
        for (legacy in booleanArrayOf(false, true)) {
            NvMaskPainter.forceLegacyClipOut = legacy
            val painter = NvMaskPainter()
            painter.update(mask)
            assertTrue(painter.isCutout())
            val bmp = Bitmap.createBitmap(100, 80, Bitmap.Config.ARGB_8888)
            bmp.eraseColor(Color.WHITE)
            val canvas = Canvas(bmp)
            val fill = android.graphics.Paint().apply { color = Color.RED }
            val saved = canvas.save()
            painter.clipOut(canvas, 0f, 0f, 100f, 80f, 1f)
            canvas.drawRect(0f, 0f, 100f, 80f, fill)
            canvas.restoreToCount(saved)
            assertEquals("overlap stays punched out (De Morgan, legacy=$legacy)", Color.WHITE, bmp.getPixel(40, 30))
            assertEquals("left hole punched out (legacy=$legacy)", Color.WHITE, bmp.getPixel(20, 30))
            assertEquals("right hole punched out (legacy=$legacy)", Color.WHITE, bmp.getPixel(60, 30))
            assertEquals("outside holes stays red (legacy=$legacy)", Color.RED, bmp.getPixel(5, 5))
        }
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

    @Test
    fun nonZeroVsEvenOddStarShadowsHonorFillRule() {
        BoxShapeNative.setTestBackend(object : BoxShapeNative.Backend {
            override fun resolveBoxShape(
                shapeBytes: ByteArray, x: Float, y: Float, w: Float, h: Float, insetPx: Float,
                outVerbs: ByteArray?, outCoords: FloatArray?, outCounts: IntArray,
            ): Int {
                outCounts[0] = 6; outCounts[1] = 10
                if (outVerbs == null || outVerbs.size < 6 || outCoords == null || outCoords.size < 10) {
                    return BoxShapeNative.STATUS_TRUNCATED
                }
                val pts = floatArrayOf(50f, 0f, 80f, 100f, 0f, 38f, 100f, 38f, 20f, 100f)
                outVerbs[0] = BoxShapeNative.VERB_MOVE_TO
                for (i in 1..4) outVerbs[i] = BoxShapeNative.VERB_LINE_TO
                outVerbs[5] = BoxShapeNative.VERB_CLOSE
                for (i in 0 until 5) {
                    outCoords[i * 2] = x + pts[i * 2]
                    outCoords[i * 2 + 1] = y + pts[i * 2 + 1]
                }
                return BoxShapeNative.STATUS_OK
            }
            override fun boxShapeContainsPoint(shapeBytes: ByteArray, px: Float, py: Float, w: Float, h: Float) = true
        })
        val nzBytes = byteArrayOf(BoxShapeNative.TAG_PATH_NONZERO.toByte(), 0, 0, 0)
        val eoBytes = byteArrayOf(7, 0, 0, 0)
        fun renderStar(shape: ByteArray, shadow: NvBoxShadowsView.BoxShadow): Bitmap {
            val d = NvBoxDrawable(true)
            val borders = BoxBorders.Resolved()
            BoxBorders.resolve(0f, 0, NvTables.Values.BorderStyle.SOLID, null, false, borders)
            d.painter().update(
                NvBoxOutline.of(shape, 0f, false, 1f, null), null, 0, borders,
                NvBoxShadowsView.decode(java.nio.ByteBuffer.wrap(NvBoxShadowsView.encode(shadow))),
            )
            d.setBounds(20, 20, 120, 120)
            val bmp = Bitmap.createBitmap(160, 140, Bitmap.Config.ARGB_8888)
            bmp.eraseColor(Color.WHITE)
            d.draw(Canvas(bmp))
            return bmp
        }
        // Center (70, 72) is winding 2: excluded from NonZero outer shadow, visible in EvenOdd hole.
        val outerSharp = NvBoxShadowsView.BoxShadow(24f, 0f, 0f, 0f, 0xFF000000.toInt(), false)
        assertEquals("NonZero star center stays clear under outer shadow", Color.WHITE, renderStar(nzBytes, outerSharp).getPixel(70, 72))
        assertTrue("EvenOdd star center hole shows outer shadow", Color.red(renderStar(eoBytes, outerSharp).getPixel(70, 72)) < 25)
        val outerBlur = NvBoxShadowsView.BoxShadow(24f, 0f, 8f, 0f, 0xFF000000.toInt(), false)
        assertEquals("NonZero star center stays clear under blurred outer shadow", Color.WHITE, renderStar(nzBytes, outerBlur).getPixel(70, 72))
        assertTrue("EvenOdd star center hole shows blurred outer shadow", Color.red(renderStar(eoBytes, outerBlur).getPixel(70, 72)) < 150)

        // Inset shadow: center stays clear inside shifted NonZero hole, fills when hole moves away.
        val insetSame = NvBoxShadowsView.BoxShadow(4f, 0f, 0f, 0f, 0xFF000000.toInt(), true)
        assertEquals("NonZero star center stays clear inside inset hole", Color.WHITE, renderStar(nzBytes, insetSame).getPixel(70, 72))
        val insetFar = NvBoxShadowsView.BoxShadow(60f, 0f, 0f, 0f, 0xFF000000.toInt(), true)
        assertTrue("NonZero star center paints inset shadow when hole moves away", Color.red(renderStar(nzBytes, insetFar).getPixel(70, 72)) < 25)
        assertEquals("EvenOdd star center hole stays clear of inset shadow", Color.WHITE, renderStar(eoBytes, insetFar).getPixel(70, 72))
    }
}
