package io.github.nativeview.android.internal

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.view.View
import android.widget.FrameLayout
import io.github.nativeview.android.FakeFrameHost
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.TestScene
import io.github.nativeview.host.BoxBorders
import io.github.nativeview.host.BoxShapeNative
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables.Values.BorderCornerJoin
import io.github.nativeview.host.generated.NvTables.Values.BorderStyle
import io.github.nativeview.host.generated.NvTables.Visual
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer
import java.nio.ByteOrder

private const val ABGR_RED = 0xFF0000FF.toInt()
private const val ABGR_BLUE = 0xFFFF0000.toInt()
private const val ABGR_GRAY = 0xFF808080.toInt()
private const val ABGR_WHITE = 0xFFFFFFFF.toInt()

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvBorderPainterTest {
    @After
    fun tearDown() {
        BoxShapeNative.setTestBackend(null)
    }

    private fun encodeBoxBorders(
        widths: FloatArray? = null,
        colors: IntArray? = null,
        styles: IntArray? = null,
        logicalInline: Boolean = false,
        dash: Triple<Float, Float, Pair<Int, Int>>? = null,
        stripe: Triple<Int, Float, Int>? = null,
    ): ByteBuffer {
        var flags = 0
        val hasSides = widths != null || colors != null || styles != null
        if (widths != null) flags = flags or (0xF shl NvRuntimeAbi.BOX_BORDERS_SIDE_WIDTH_SHIFT)
        if (colors != null) flags = flags or (0xF shl NvRuntimeAbi.BOX_BORDERS_SIDE_COLOR_SHIFT)
        if (styles != null) {
            flags = flags or (0xF shl NvRuntimeAbi.BOX_BORDERS_SIDE_STYLE_SHIFT)
            for (i in 0 until 4) {
                flags = flags or (styles[i] shl (NvRuntimeAbi.BOX_BORDERS_STYLE_BITS_SHIFT + i * NvRuntimeAbi.BOX_BORDERS_STYLE_BITS_PER_SIDE))
            }
        }
        if (logicalInline && hasSides) flags = flags or NvRuntimeAbi.BOX_BORDERS_FLAG_LOGICAL_INLINE
        val words = NvRuntimeAbi.BOX_BORDERS_HEADER_WORDS +
            (if (hasSides) NvRuntimeAbi.BOX_BORDERS_SIDES_WORDS else 0) +
            (if (dash != null) NvRuntimeAbi.BOX_BORDERS_DASH_WORDS else 0) +
            (if (stripe != null) NvRuntimeAbi.BOX_BORDERS_STRIPE_WORDS else 0)
        val buf = ByteBuffer.allocate(words * 4).order(ByteOrder.LITTLE_ENDIAN)
        buf.putInt(flags)
        if (hasSides) {
            for (i in 0 until 4) buf.putFloat(widths?.get(i) ?: 0f)
            for (i in 0 until 4) buf.putInt(colors?.get(i) ?: 0)
        }
        if (dash != null) {
            buf.putFloat(dash.first)
            buf.putFloat(dash.second)
            val meta = (dash.third.first and NvRuntimeAbi.BOX_BORDERS_DASH_CAP_MASK) or
                ((dash.third.second and NvRuntimeAbi.BOX_BORDERS_DASH_ALIGN_MASK) shl NvRuntimeAbi.BOX_BORDERS_DASH_ALIGN_SHIFT)
            buf.putInt(meta)
        }
        if (stripe != null) {
            val wh = Math.round(stripe.second * 100f).coerceIn(1, 65535)
            val meta = (stripe.first shl NvRuntimeAbi.BOX_BORDERS_STRIPE_SIDE_SHIFT) or
                (NvRuntimeAbi.BOX_BORDERS_STRIPE_SEM_NONE shl NvRuntimeAbi.BOX_BORDERS_STRIPE_SEM_SHIFT) or
                (wh shl NvRuntimeAbi.BOX_BORDERS_STRIPE_WIDTH_SHIFT)
            buf.putInt(stripe.third)
            buf.putInt(meta)
        }
        buf.flip()
        return buf
    }

    private fun renderBox(
        w: Int,
        h: Int,
        outline: NvBoxOutline,
        borders: BoxBorders.Resolved,
        bgRgba: Int = ABGR_WHITE,
        canvasClear: Int = Color.WHITE,
    ): Bitmap {
        val painter = NvBoxPainter()
        painter.update(outline, null, bgRgba, borders, null)
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        bmp.eraseColor(canvasClear)
        val c = Canvas(bmp)
        painter.paintBackground(c, 0f, 0f, w.toFloat(), h.toFloat())
        painter.paintBorders(c, 0f, 0f, w.toFloat(), h.toFloat())
        return bmp
    }

    private fun isRed(px: Int): Boolean = Color.red(px) > 200 && Color.green(px) < 40 && Color.blue(px) < 40
    private fun isBlue(px: Int): Boolean = Color.blue(px) > 200 && Color.red(px) < 40 && Color.green(px) < 40
    private fun isGray(px: Int): Boolean = Color.red(px) in 110..150 && Color.green(px) in 110..150 && Color.blue(px) in 110..150
    private fun isWhite(px: Int): Boolean = Color.red(px) > 245 && Color.green(px) > 245 && Color.blue(px) > 245

    /** Different widths can round to the same pixels, yet the corners are drawn differently. */
    @Test
    fun sidesThatOnlyStopBeingEvenRepaint() {
        val borders = BoxBorders.Resolved()
        BoxBorders.resolve(1f, ABGR_RED, BorderStyle.SOLID, null, false, borders)
        val painter = NvBorderPainter()
        painter.update(borders, 1f)
        assertFalse(painter.update(borders, 1f))
        borders.widths[0] = 1.1f
        assertFalse("the premise: the sides differ now", borders.isUniformBorder)
        assertTrue(painter.update(borders, 1f))
        assertFalse(painter.update(borders, 1f))
    }

    @Test
    fun aStrokeKeepsItsDashPattern() {
        val stroke = NvBorderPainter.Stroke()
        val first = stroke.set(BorderStyle.DASHED, 2f, 2f, 0, Paint.Join.MITER).pathEffect
        assertSame(first, stroke.set(BorderStyle.DASHED, 2f, 2f, 0, Paint.Join.MITER).pathEffect)
        assertNotSame(first, stroke.set(BorderStyle.DOTTED, 2f, 2f, 0, Paint.Join.MITER).pathEffect)
    }

    @Test
    fun updateDetectsFlatClipToggleAndStripeChanges() {
        val painter = NvBorderPainter()
        val resolved = BoxBorders.Resolved()
        val leftBb = BoxBorders.decode(
            encodeBoxBorders(
                widths = floatArrayOf(0f, 0f, 0f, 6f),
                colors = intArrayOf(0, 0, 0, ABGR_RED),
                styles = intArrayOf(BorderStyle.NONE, BorderStyle.NONE, BorderStyle.NONE, BorderStyle.SOLID),
            ),
        )!!
        BoxBorders.resolve(0f, 0, BorderStyle.NONE, leftBb, false, false, resolved)
        assertTrue(resolved.isFlatClippedSide(3))
        assertTrue(painter.update(resolved, 1f))
        assertFalse("steady frame is clean", painter.update(resolved, 1f))

        // Toggling BorderCornerJoin FlatClip -> FollowCurve invalidates painter with identical widths/colors.
        BoxBorders.resolve(0f, 0, BorderStyle.NONE, leftBb, false, true, resolved)
        assertFalse(resolved.isFlatClippedSide(3))
        assertTrue("followCurve toggle must trigger repaint", painter.update(resolved, 1f))
        assertFalse(painter.update(resolved, 1f))

        // Borderless EdgeStripe-only box is visible and clearing via stripe-none marks dirty + invisible.
        val stripeBb = BoxBorders.decode(
            encodeBoxBorders(stripe = Triple(NvRuntimeAbi.EDGE_STRIPE_SIDE_START, 4f, ABGR_BLUE)),
        )!!
        BoxBorders.resolve(0f, 0, BorderStyle.NONE, stripeBb, false, false, resolved)
        assertTrue(resolved.hasVisibleStripe())
        assertTrue(painter.update(resolved, 1f))
        assertTrue("borderless stripe-only painter is visible", painter.isVisible)
        assertFalse(painter.update(resolved, 1f))

        BoxBorders.resolve(0f, 0, BorderStyle.NONE, null, false, false, resolved)
        assertTrue("clearing stripe triggers repaint", painter.update(resolved, 1f))
        assertFalse("cleared painter is no longer visible", painter.isVisible)
    }

    @Test
    fun flatClipDefaultHasZeroCornerHornsOnAllSidesRtlAndOppositeSides() {
        val outline = NvBoxOutline.of(null, 16f, false, 1f, null)
        val resolved = BoxBorders.Resolved()

        // 1-sided T, R, B, L (8px RED on 100x60 rounded r=16).
        for (side in 0 until 4) {
            val w = FloatArray(4).also { it[side] = 8f }
            val c = IntArray(4).also { it[side] = ABGR_RED }
            val st = IntArray(4) { BorderStyle.NONE }.also { it[side] = BorderStyle.SOLID }
            val bb = BoxBorders.decode(encodeBoxBorders(widths = w, colors = c, styles = st))!!
            BoxBorders.resolve(0f, 0, BorderStyle.NONE, bb, false, false, resolved)
            assertTrue("side $side must be flat-clipped", resolved.isFlatClippedSide(side))
            val bmp = renderBox(100, 60, outline, resolved)
            when (side) {
                0 -> { // Top
                    assertTrue("top center red", isRed(bmp.getPixel(50, 4)))
                    assertTrue("no TL horn past y=8", isWhite(bmp.getPixel(2, 10)))
                    assertTrue("no TR horn past y=8", isWhite(bmp.getPixel(97, 10)))
                }
                1 -> { // Right
                    assertTrue("right center red", isRed(bmp.getPixel(95, 30)))
                    assertTrue("no TR horn past x=92", isWhite(bmp.getPixel(89, 2)))
                    assertTrue("no BR horn past x=92", isWhite(bmp.getPixel(89, 57)))
                }
                2 -> { // Bottom
                    assertTrue("bottom center red", isRed(bmp.getPixel(50, 55)))
                    assertTrue("no BL horn past y=52", isWhite(bmp.getPixel(2, 49)))
                    assertTrue("no BR horn past y=52", isWhite(bmp.getPixel(97, 49)))
                }
                3 -> { // Left
                    assertTrue("left center red", isRed(bmp.getPixel(4, 30)))
                    assertTrue("no TL horn past x=8", isWhite(bmp.getPixel(10, 2)))
                    assertTrue("no BL horn past x=8", isWhite(bmp.getPixel(10, 57)))
                }
            }
        }

        // RTL logical Start (slot 3 -> physical Right=1) and End (slot 1 -> physical Left=3).
        val startBb = BoxBorders.decode(
            encodeBoxBorders(
                widths = floatArrayOf(0f, 0f, 0f, 8f),
                colors = intArrayOf(0, 0, 0, ABGR_RED),
                styles = intArrayOf(BorderStyle.NONE, BorderStyle.NONE, BorderStyle.NONE, BorderStyle.SOLID),
                logicalInline = true,
            ),
        )!!
        BoxBorders.resolve(0f, 0, BorderStyle.NONE, startBb, true, false, resolved)
        assertTrue("RTL Start resolves to flat-clipped Right", resolved.isFlatClippedSide(1))
        val rtlStartBmp = renderBox(100, 60, outline, resolved)
        assertTrue("RTL Start paints Right edge", isRed(rtlStartBmp.getPixel(95, 30)))
        assertTrue("RTL Start leaves Left edge white", isWhite(rtlStartBmp.getPixel(4, 30)))
        assertTrue("RTL Start has zero TR horn", isWhite(rtlStartBmp.getPixel(89, 2)))

        val endBb = BoxBorders.decode(
            encodeBoxBorders(
                widths = floatArrayOf(0f, 8f, 0f, 0f),
                colors = intArrayOf(0, ABGR_RED, 0, 0),
                styles = intArrayOf(BorderStyle.NONE, BorderStyle.SOLID, BorderStyle.NONE, BorderStyle.NONE),
                logicalInline = true,
            ),
        )!!
        BoxBorders.resolve(0f, 0, BorderStyle.NONE, endBb, true, false, resolved)
        assertTrue("RTL End resolves to flat-clipped Left", resolved.isFlatClippedSide(3))
        val rtlEndBmp = renderBox(100, 60, outline, resolved)
        assertTrue("RTL End paints Left edge", isRed(rtlEndBmp.getPixel(4, 30)))
        assertTrue("RTL End leaves Right edge white", isWhite(rtlEndBmp.getPixel(95, 30)))
        assertTrue("RTL End has zero TL horn", isWhite(rtlEndBmp.getPixel(10, 2)))

        // Opposite-sided L + R: both flat-clipped with zero corner horns at all 4 corners.
        val oppBb = BoxBorders.decode(
            encodeBoxBorders(
                widths = floatArrayOf(0f, 8f, 0f, 8f),
                colors = intArrayOf(0, ABGR_BLUE, 0, ABGR_RED),
                styles = intArrayOf(BorderStyle.NONE, BorderStyle.SOLID, BorderStyle.NONE, BorderStyle.SOLID),
            ),
        )!!
        BoxBorders.resolve(0f, 0, BorderStyle.NONE, oppBb, false, false, resolved)
        assertTrue(resolved.isFlatClippedSide(1) && resolved.isFlatClippedSide(3))
        val oppBmp = renderBox(100, 60, outline, resolved)
        assertTrue(isRed(oppBmp.getPixel(4, 30)))
        assertTrue(isBlue(oppBmp.getPixel(95, 30)))
        assertTrue("no TL horn", isWhite(oppBmp.getPixel(10, 2)))
        assertTrue("no TR horn", isWhite(oppBmp.getPixel(89, 2)))
        assertTrue("no BL horn", isWhite(oppBmp.getPixel(10, 57)))
        assertTrue("no BR horn", isWhite(oppBmp.getPixel(89, 57)))
    }

    @Test
    fun followCurveOptOutPaintsCurvedCornerArcPixels() {
        val outline = NvBoxOutline.of(null, 16f, false, 1f, null)
        val resolved = BoxBorders.Resolved()
        val leftBb = BoxBorders.decode(
            encodeBoxBorders(
                widths = floatArrayOf(0f, 0f, 0f, 8f),
                colors = intArrayOf(0, 0, 0, ABGR_RED),
                styles = intArrayOf(BorderStyle.NONE, BorderStyle.NONE, BorderStyle.NONE, BorderStyle.SOLID),
            ),
        )!!
        BoxBorders.resolve(0f, 0, BorderStyle.NONE, leftBb, false, true, resolved)
        assertFalse(resolved.isFlatClippedSide(3))
        val bmp = renderBox(100, 60, outline, resolved)
        assertTrue("left edge body red", isRed(bmp.getPixel(4, 30)))
        assertTrue("FollowCurve curves into TL corner arc past x=8", isRed(bmp.getPixel(10, 2)))
        assertTrue("FollowCurve curves into BL corner arc past x=8", isRed(bmp.getPixel(10, 57)))
        assertTrue("interior remains white", isWhite(bmp.getPixel(50, 30)))
        assertTrue("outside outer corner stays white", isWhite(bmp.getPixel(1, 1)))
    }

    @Test
    fun spinnerRecipeAndMultiSidedRoundedBordersPaintCurvedArcsWithoutFlatChord() {
        val circleOutline = NvBoxOutline.of(null, 30f, false, 1f, null)
        val resolved = BoxBorders.Resolved()

        // 4-sided SpinnerRecipe: rounded-full (60x60 r=30) border-4 border-gray border-t-blue.
        val spinnerBb = BoxBorders.decode(
            encodeBoxBorders(
                widths = floatArrayOf(4f, 4f, 4f, 4f),
                colors = intArrayOf(ABGR_BLUE, ABGR_GRAY, ABGR_GRAY, ABGR_GRAY),
                styles = intArrayOf(BorderStyle.SOLID, BorderStyle.SOLID, BorderStyle.SOLID, BorderStyle.SOLID),
            ),
        )!!
        BoxBorders.resolve(0f, 0, BorderStyle.NONE, spinnerBb, false, false, resolved)
        assertFalse(resolved.hasAnyFlatClippedSide())
        val spinBmp = renderBox(60, 60, circleOutline, resolved)
        assertTrue("12 o'clock top arc is blue", isBlue(spinBmp.getPixel(30, 2)))
        assertTrue("upper-left curved arc (16, 5) is blue", isBlue(spinBmp.getPixel(16, 5)))
        assertTrue("upper-right curved arc (44, 5) is blue", isBlue(spinBmp.getPixel(44, 5)))
        assertTrue("interior below top arc (30, 6) stays white (no flat chord)", isWhite(spinBmp.getPixel(30, 6)))
        assertTrue("3 o'clock track gray", isGray(spinBmp.getPixel(57, 30)))
        assertTrue("6 o'clock track gray", isGray(spinBmp.getPixel(30, 57)))
        assertTrue("9 o'clock track gray", isGray(spinBmp.getPixel(2, 30)))
        assertTrue("bottom-right track diagonal (50, 50) seamless gray", isGray(spinBmp.getPixel(50, 50)))

        // Transparent-track spinner: border-4 border-transparent border-t-blue stays curved.
        val transparentTrackBb = BoxBorders.decode(
            encodeBoxBorders(
                widths = floatArrayOf(4f, 4f, 4f, 4f),
                colors = intArrayOf(ABGR_BLUE, 0, 0, 0),
                styles = intArrayOf(BorderStyle.SOLID, BorderStyle.SOLID, BorderStyle.SOLID, BorderStyle.SOLID),
            ),
        )!!
        BoxBorders.resolve(0f, 0, BorderStyle.NONE, transparentTrackBb, false, false, resolved)
        assertFalse("transparent-track spinner is not flat-clipped", resolved.isFlatClippedSide(0))
        val transBmp = renderBox(60, 60, circleOutline, resolved)
        assertTrue("top curved arc (16, 5) is blue", isBlue(transBmp.getPixel(16, 5)))
        assertTrue("top curved arc (44, 5) is blue", isBlue(transBmp.getPixel(44, 5)))
        assertTrue("3 o'clock transparent track stays white", isWhite(transBmp.getPixel(57, 30)))
        assertTrue("6 o'clock transparent track stays white", isWhite(transBmp.getPixel(30, 57)))

        // 2 adjacent sides (T + L) on rounded 100x60 r=16 curve smoothly around TL corner.
        val rOutline = NvBoxOutline.of(null, 16f, false, 1f, null)
        val twoSideBb = BoxBorders.decode(
            encodeBoxBorders(
                widths = floatArrayOf(6f, 0f, 0f, 6f),
                colors = intArrayOf(ABGR_RED, 0, 0, ABGR_RED),
                styles = intArrayOf(BorderStyle.SOLID, BorderStyle.NONE, BorderStyle.NONE, BorderStyle.SOLID),
            ),
        )!!
        BoxBorders.resolve(0f, 0, BorderStyle.NONE, twoSideBb, false, false, resolved)
        assertFalse(resolved.hasAnyFlatClippedSide())
        val twoBmp = renderBox(100, 60, rOutline, resolved)
        assertTrue("TL curved corner diagonal (7, 7) is red", isRed(twoBmp.getPixel(7, 7)))
        assertTrue("interior (30, 30) stays white", isWhite(twoBmp.getPixel(30, 30)))
    }

    @Test
    fun edgeStripeWithBorderBorderlessRtlAndDynamicViewClear() {
        val outline = NvBoxOutline.of(null, 12f, false, 1f, null)
        val resolved = BoxBorders.Resolved()
        val stripeBb = BoxBorders.decode(
            encodeBoxBorders(stripe = Triple(NvRuntimeAbi.EDGE_STRIPE_SIDE_START, 4f, ABGR_BLUE)),
        )!!

        // LTR: 1px uniform GRAY perimeter + 4px flush padding-box BLUE stripe on Left.
        BoxBorders.resolve(1f, ABGR_GRAY, BorderStyle.SOLID, stripeBb, false, false, resolved)
        assertTrue(resolved.hasVisibleStripe())
        val ltrBmp = renderBox(100, 60, outline, resolved, canvasClear = Color.TRANSPARENT)
        assertTrue("x=0 preserves 1px outer left border", isGray(ltrBmp.getPixel(0, 30)))
        for (x in 1..4) assertTrue("x=$x is flush 4px padding-box blue stripe", isBlue(ltrBmp.getPixel(x, 30)))
        assertTrue("x=5 is card white background", isWhite(ltrBmp.getPixel(5, 30)))
        assertTrue("top 1px border preserved", isGray(ltrBmp.getPixel(50, 0)))
        assertTrue("bottom 1px border preserved", isGray(ltrBmp.getPixel(50, 59)))
        assertTrue("right 1px border preserved", isGray(ltrBmp.getPixel(99, 30)))
        assertEquals("outside rounded corner stays transparent", 0, Color.alpha(ltrBmp.getPixel(1, 1)))
        assertFalse("corner (3, 3) outside inner border curve has zero blue bleed", isBlue(ltrBmp.getPixel(3, 3)))
        assertTrue("inner corner inside stripe (4, 6) paints blue", isBlue(ltrBmp.getPixel(4, 6)))

        // RTL: Start resolves to physical Right (x=95..98 blue, x=99 gray, Left white).
        BoxBorders.resolve(1f, ABGR_GRAY, BorderStyle.SOLID, stripeBb, true, false, resolved)
        val rtlBmp = renderBox(100, 60, outline, resolved, canvasClear = Color.TRANSPARENT)
        assertTrue("x=99 preserves 1px outer right border", isGray(rtlBmp.getPixel(99, 30)))
        for (x in 95..98) assertTrue("x=$x is flush 4px RTL blue stripe", isBlue(rtlBmp.getPixel(x, 30)))
        assertTrue("x=94 is card white background", isWhite(rtlBmp.getPixel(94, 30)))
        assertTrue("LTR left interior stays white in RTL", isWhite(rtlBmp.getPixel(2, 30)))

        // Borderless EdgeStripe flushes directly to outer rounded contour.
        BoxBorders.resolve(0f, 0, BorderStyle.NONE, stripeBb, false, false, resolved)
        val borderlessBmp = renderBox(100, 60, outline, resolved, canvasClear = Color.TRANSPARENT)
        for (x in 0..3) assertTrue("borderless stripe x=$x is blue", isBlue(borderlessBmp.getPixel(x, 30)))
        assertTrue("x=4 is card white background", isWhite(borderlessBmp.getPixel(4, 30)))
        assertEquals("outside outer corner stays transparent", 0, Color.alpha(borderlessBmp.getPixel(1, 1)))

        // End-to-end Android View (NvSceneRenderer + NvViewStyle): borderless stripe-only attaches
        // drawable, dynamic stripe-none clears it, and BORDER_CORNER_JOIN flips FlatClip <-> FollowCurve.
        val ctx = RuntimeEnvironment.getApplication()
        val root = FrameLayout(ctx)
        val renderer = NvSceneRenderer(ctx, root, 1f)
        val host = FakeFrameHost()
        host.resources[50] = encodeBoxBorders(stripe = Triple(NvRuntimeAbi.EDGE_STRIPE_SIDE_START, 4f, ABGR_BLUE))
        host.resourceKinds[50] = BoxBorders.KIND
        host.resources[51] = encodeBoxBorders(
            widths = floatArrayOf(0f, 0f, 0f, 8f),
            colors = intArrayOf(0, 0, 0, ABGR_RED),
            styles = intArrayOf(BorderStyle.NONE, BorderStyle.NONE, BorderStyle.NONE, BorderStyle.SOLID),
        )
        host.resourceKinds[51] = BoxBorders.KIND

        fun drawRoot(): Bitmap {
            root.measure(View.MeasureSpec.makeMeasureSpec(100, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(60, View.MeasureSpec.EXACTLY))
            root.layout(0, 0, 100, 60)
            return Bitmap.createBitmap(100, 60, Bitmap.Config.ARGB_8888).also {
                it.eraseColor(Color.WHITE)
                root.draw(Canvas(it))
            }
        }

        val s1 = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 100f, 60f)
        val v1 = s1.table(Visual.KEY, Visual.WORDS)
        s1.set(v1, 2, Visual.OPACITY, 1f).set(v1, 2, Visual.BOX_BORDERS, 50)
        renderer.apply(s1.reader(), host)
        assertTrue("borderless stripe-only box paints blue via NvViewStyle", isBlue(drawRoot().getPixel(2, 30)))

        val s2 = TestScene(frameId = 2, epoch = 1).node(2, 1, 0f, 0f, 100f, 60f).also { it.dirty = intArrayOf(2) }
        val v2 = s2.table(Visual.KEY, Visual.WORDS)
        s2.set(v2, 2, Visual.OPACITY, 1f)
        renderer.apply(s2.reader(), host)
        assertTrue("stripe-none clears stripe pixels", isWhite(drawRoot().getPixel(2, 30)))

        val s3 = TestScene(frameId = 3, epoch = 1).node(2, 1, 0f, 0f, 100f, 60f).also { it.dirty = intArrayOf(2) }
        val v3 = s3.table(Visual.KEY, Visual.WORDS)
        s3.set(v3, 2, Visual.OPACITY, 1f).set(v3, 2, Visual.BORDER_RADIUS, 16f)
            .set(v3, 2, Visual.BOX_BORDERS, 51)
            .set(v3, 2, Visual.BORDER_CORNER_JOIN, BorderCornerJoin.FLAT_CLIP)
        renderer.apply(s3.reader(), host)
        assertTrue("NvViewStyle FlatClip has zero corner horn", isWhite(drawRoot().getPixel(10, 2)))

        val s4 = TestScene(frameId = 4, epoch = 1).node(2, 1, 0f, 0f, 100f, 60f).also { it.dirty = intArrayOf(2) }
        val v4 = s4.table(Visual.KEY, Visual.WORDS)
        s4.set(v4, 2, Visual.OPACITY, 1f).set(v4, 2, Visual.BORDER_RADIUS, 16f)
            .set(v4, 2, Visual.BOX_BORDERS, 51)
            .set(v4, 2, Visual.BORDER_CORNER_JOIN, BorderCornerJoin.FOLLOW_CURVE)
        renderer.apply(s4.reader(), host)
        assertTrue("NvViewStyle FollowCurve paints curved corner arc", isRed(drawRoot().getPixel(10, 2)))
    }

    @Test
    fun boxShapeInsetContinuousSquircleAndCurvedDashPatternRenderCleanly() {
        // BoxShape::Inset fake backend: insets [10..90, 10..70] with bevel corners of 10px inside 100x80.
        val insetBevel = object : BoxShapeNative.Backend {
            override fun resolveBoxShape(
                shapeBytes: ByteArray, x: Float, y: Float, w: Float, h: Float, insetPx: Float,
                outVerbs: ByteArray?, outCoords: FloatArray?, outCounts: IntArray,
            ): Int {
                val l = x + 10f + insetPx; val t = y + 10f + insetPx
                val r = x + w - 10f - insetPx; val b = y + h - 10f - insetPx
                if (r <= l || b <= t) return BoxShapeNative.STATUS_INVALID
                val c = (10f - insetPx).coerceAtLeast(0f).coerceAtMost(minOf(r - l, b - t) * 0.5f)
                outCounts[0] = 9; outCounts[1] = 16
                if (outVerbs == null || outVerbs.size < 9 || outCoords == null || outCoords.size < 16) {
                    return BoxShapeNative.STATUS_TRUNCATED
                }
                outVerbs[0] = BoxShapeNative.VERB_MOVE_TO
                for (i in 1..7) outVerbs[i] = BoxShapeNative.VERB_LINE_TO
                outVerbs[8] = BoxShapeNative.VERB_CLOSE
                floatArrayOf(l + c, t, r - c, t, r, t + c, r, b - c, r - c, b, l + c, b, l, b - c, l, t + c).copyInto(outCoords)
                return BoxShapeNative.STATUS_OK
            }
            override fun boxShapeContainsPoint(shapeBytes: ByteArray, px: Float, py: Float, w: Float, h: Float): Boolean =
                px in 10f..(w - 10f) && py in 10f..(h - 10f)
        }
        BoxShapeNative.setTestBackend(insetBevel)
        val shapeOutline = NvBoxOutline.of(byteArrayOf(6, 0, 0, 0), 0f, false, 1f, null)
        val resolved = BoxBorders.Resolved()

        // Flat-clipped 4px left border anchors to the inset shape's outer left edge (x=10..14), not x=0..4!
        val leftBb = BoxBorders.decode(
            encodeBoxBorders(
                widths = floatArrayOf(0f, 0f, 0f, 4f),
                colors = intArrayOf(0, 0, 0, ABGR_RED),
                styles = intArrayOf(BorderStyle.NONE, BorderStyle.NONE, BorderStyle.NONE, BorderStyle.SOLID),
            ),
        )!!
        BoxBorders.resolve(0f, 0, BorderStyle.NONE, leftBb, false, false, resolved)
        val insetFlatBmp = renderBox(100, 80, shapeOutline, resolved)
        assertTrue("outside inset shape x=5 stays white", isWhite(insetFlatBmp.getPixel(5, 40)))
        assertTrue("flat-clipped border anchors to inset edge x=12", isRed(insetFlatBmp.getPixel(12, 40)))
        assertTrue("flat-clipped bevel corner has zero horn past x=14", isWhite(insetFlatBmp.getPixel(16, 12)))

        // 1px border + 4px EdgeStripe on BoxShape::Inset anchors to inset padding-box [11..15].
        val stripeBb = BoxBorders.decode(
            encodeBoxBorders(stripe = Triple(NvRuntimeAbi.EDGE_STRIPE_SIDE_LEFT, 4f, ABGR_BLUE)),
        )!!
        BoxBorders.resolve(1f, ABGR_GRAY, BorderStyle.SOLID, stripeBb, false, false, resolved)
        val insetStripeBmp = renderBox(100, 80, shapeOutline, resolved)
        assertTrue("inset shape 1px border at x=10", isGray(insetStripeBmp.getPixel(10, 40)))
        assertTrue("inset shape 4px padding-box stripe at x=12", isBlue(insetStripeBmp.getPixel(12, 40)))
        assertTrue("interior past stripe x=17 stays white", isWhite(insetStripeBmp.getPixel(17, 40)))

        // Continuous squircle (fallback circular in Robolectric without JNI) + DashPattern on curved side.
        BoxShapeNative.setTestBackend(null)
        val squircleOutline = NvBoxOutline.of(null, 16f, true, 1f, null)
        val dashBb = BoxBorders.decode(
            encodeBoxBorders(
                widths = floatArrayOf(4f, 4f, 4f, 4f),
                colors = intArrayOf(ABGR_BLUE, ABGR_GRAY, ABGR_GRAY, ABGR_GRAY),
                styles = intArrayOf(BorderStyle.DASHED, BorderStyle.SOLID, BorderStyle.SOLID, BorderStyle.SOLID),
                dash = Triple(8f, 6f, NvRuntimeAbi.STROKE_CAP_ROUND to NvRuntimeAbi.DASH_ALIGN_EVEN),
            ),
        )!!
        BoxBorders.resolve(0f, 0, BorderStyle.NONE, dashBb, false, false, resolved)
        val dashBmp = renderBox(100, 60, squircleOutline, resolved)
        var blueCount = 0
        var whiteCount = 0
        for (x in 20..80) {
            val px = dashBmp.getPixel(x, 2)
            if (isBlue(px)) blueCount++
            if (isWhite(px)) whiteCount++
        }
        assertTrue("curved dashed top border paints dashes ($blueCount) and gaps ($whiteCount)", blueCount > 10 && whiteCount > 10)
    }
}
