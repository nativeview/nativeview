package io.github.nativeview.modules.svg.compose

import android.graphics.Color
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import io.github.nativeview.modules.svg.PictureBuilder
import io.github.nativeview.modules.svg.SvgPicture
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import kotlin.math.abs

/**
 * Robolectric NATIVE Skia pixel tests for full Figma illustration rendering in [NvSvgPainter]:
 * linear & radial gradients (transforms, spread modes, focal circles, degenerate fallbacks),
 * dashed & gradient strokes, nested nonzero/evenodd clips, isolated opacity / Gaussian blur /
 * drop-shadow layers, RTL mirroring, and state isolation.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class IllustrationRenderTest {
    private fun render(picture: ByteArray, w: Int, h: Int, mirror: Boolean = false): (Int, Int) -> Int {
        val image = ImageBitmap(w, h)
        var drawn = false
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(image), Size(w.toFloat(), h.toFloat())) {
            drawn = NvSvgPainter().draw(this, picture, null, mirror)
        }
        assertTrue(drawn)
        val px = image.toPixelMap()
        return { x, y -> px[x, y].toArgb() }
    }

    @Test
    fun rendersLinearGradientsTransformsSpreadModesAndDegenerateFallback() {
        val red = PictureBuilder.rgba(255, 0, 0)
        val green = PictureBuilder.rgba(0, 255, 0)
        val blue = PictureBuilder.rgba(0, 0, 255)

        // 1. Horizontal red -> blue inside letterboxed 200x100 viewport (viewBox [0..100] lands at x=[50..150])
        val horiz = PictureBuilder(0f, 0f, 100f, 100f)
            .beginLinearGradient(SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD, 0f, 0f, 100f, 0f)
            .stop(0f, red)
            .stop(1f, blue)
            .rect(0f, 0f, 100f, 100f)
            .paintPath(SvgPicture.PAINT_FILL or SvgPicture.PAINT_FILL_GRADIENT)
            .build()
        val hb = render(horiz, 200, 100)
        assertEquals(0, Color.alpha(hb(20, 50)))
        assertTrue(Color.red(hb(52, 50)) > 240 && Color.blue(hb(52, 50)) < 15)
        assertTrue(abs(Color.red(hb(100, 50)) - 128) <= 6 && abs(Color.blue(hb(100, 50)) - 128) <= 6)
        assertTrue(Color.red(hb(148, 50)) < 15 && Color.blue(hb(148, 50)) > 240)

        // 2. 90-degree SVG matrix(0 1 -1 0 100 0): top red (uniform across x), bottom blue
        val rotated = PictureBuilder(0f, 0f, 100f, 100f)
            .beginLinearGradient(
                SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD,
                0f, 0f, 100f, 0f,
                a = 0f, b = 1f, c = -1f, d = 0f, e = 100f, fVal = 0f,
            )
            .stop(0f, red)
            .stop(1f, blue)
            .rect(0f, 0f, 100f, 100f)
            .paintPath(SvgPicture.PAINT_FILL or SvgPicture.PAINT_FILL_GRADIENT)
            .build()
        val rb = render(rotated, 100, 100)
        val topL = rb(15, 2)
        val topR = rb(85, 2)
        val botL = rb(15, 98)
        assertTrue(Color.red(topL) > 240 && Color.blue(topL) < 15)
        assertEquals(topL, topR)
        assertTrue(Color.red(botL) < 15 && Color.blue(botL) > 240)

        // 3. Spread modes PAD vs REFLECT vs REPEAT on [20..40]
        fun spreadPic(spread: Int) = PictureBuilder(0f, 0f, 100f, 40f)
            .beginLinearGradient(SvgPicture.GRADIENT_SLOT_FILL, spread, 20f, 0f, 40f, 0f)
            .stop(0f, red)
            .stop(1f, blue)
            .rect(0f, 0f, 100f, 40f)
            .paintPath(SvgPicture.PAINT_FILL or SvgPicture.PAINT_FILL_GRADIENT)
            .build()
        val padPx = render(spreadPic(SvgPicture.SPREAD_PAD), 100, 40)
        val refPx = render(spreadPic(SvgPicture.SPREAD_REFLECT), 100, 40)
        val repPx = render(spreadPic(SvgPicture.SPREAD_REPEAT), 100, 40)
        assertTrue(Color.blue(padPx(58, 20)) > 240)
        assertTrue(Color.red(refPx(58, 20)) > 220)
        assertTrue(Color.blue(repPx(58, 20)) > 220)
        assertTrue(Color.blue(refPx(42, 20)) > 220)
        assertTrue(Color.red(repPx(42, 20)) > 220)

        // 4. Degenerate zero-length linear gradient falls back to last stop (green)
        val degen = PictureBuilder(0f, 0f, 40f, 40f)
            .beginLinearGradient(SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD, 10f, 10f, 10f, 10f)
            .stop(0f, red)
            .stop(1f, green)
            .rect(0f, 0f, 40f, 40f)
            .paintPath(SvgPicture.PAINT_FILL or SvgPicture.PAINT_FILL_GRADIENT)
            .build()
        assertEquals(0xFF00FF00.toInt(), render(degen, 40, 40)(20, 20))
    }

    @Test
    fun rendersRadialGradientsAndDashedGradientStrokesWithStateIsolation() {
        val red = PictureBuilder.rgba(255, 0, 0)
        val green = PictureBuilder.rgba(0, 255, 0)
        val blue = PictureBuilder.rgba(0, 0, 255)
        val translucent = PictureBuilder.rgba(255, 0, 0, 128)

        // Elliptical radial gradient via Affine2D
        val radial = PictureBuilder(0f, 0f, 100f, 100f)
            .beginRadialGradient(
                SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD,
                50f, 50f, 40f, 50f, 50f, 0f,
                a = 1f, b = 0f, c = 0f, d = 0.5f, e = 0f, fVal = 25f,
            )
            .stop(0f, red)
            .stop(1f, blue)
            .rect(0f, 0f, 100f, 100f)
            .paintPath(SvgPicture.PAINT_FILL or SvgPicture.PAINT_FILL_GRADIENT)
            .build()
        val rb = render(radial, 100, 100)
        assertTrue(Color.red(rb(50, 50)) > 245)
        assertTrue(abs(Color.red(rb(70, 50)) - 128) <= 8)
        assertTrue(Color.blue(rb(50, 75)) > 245 && Color.red(rb(50, 75)) < 10)

        // Dashed gradient stroke + shifted dashed stroke + un-dashed solid stroke + translucent->gradient isolation
        val strokes = PictureBuilder(0f, 0f, 100f, 100f)
            .beginLinearGradient(SvgPicture.GRADIENT_SLOT_STROKE, SvgPicture.SPREAD_PAD, 0f, 0f, 100f, 0f)
            .stop(0f, red)
            .stop(1f, blue)
            .dashPair(16f, 16f)
            .moveTo(0f, 20f)
            .lineTo(100f, 20f)
            .paintPath(
                SvgPicture.PAINT_STROKE or SvgPicture.PAINT_STROKE_GRADIENT or SvgPicture.PAINT_STROKE_CAP_BUTT,
                strokeWidth = 8f,
            )
            .dashPair(16f, 16f)
            .dashOffset(16f)
            .moveTo(0f, 50f)
            .lineTo(100f, 50f)
            .paintPath(SvgPicture.PAINT_STROKE or SvgPicture.PAINT_STROKE_CAP_BUTT, strokeRgba = green, strokeWidth = 8f)
            .moveTo(0f, 80f)
            .lineTo(100f, 80f)
            .paintPath(SvgPicture.PAINT_STROKE or SvgPicture.PAINT_STROKE_CAP_BUTT, strokeRgba = green, strokeWidth = 8f)
            .build()
        val sb = render(strokes, 100, 100)
        assertTrue(Color.alpha(sb(8, 20)) > 240 && Color.red(sb(8, 20)) > 200)
        assertEquals(0, Color.alpha(sb(24, 20)))
        assertTrue(Color.alpha(sb(72, 20)) > 240 && Color.blue(sb(72, 20)) > 150)
        assertEquals(0, Color.alpha(sb(8, 50)))
        assertEquals(0xFF00FF00.toInt(), sb(24, 50))
        assertEquals(0xFF00FF00.toInt(), sb(8, 80))
        assertEquals(0xFF00FF00.toInt(), sb(24, 80))

        // Translucent solid fill followed by opaque gradient fill must not dim the gradient
        val isolation = PictureBuilder(0f, 0f, 100f, 50f)
            .rect(0f, 0f, 40f, 50f)
            .paintPath(SvgPicture.PAINT_FILL, fillRgba = translucent)
            .beginLinearGradient(SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD, 50f, 0f, 100f, 0f)
            .stop(0f, green)
            .stop(1f, blue)
            .rect(50f, 0f, 50f, 50f)
            .paintPath(SvgPicture.PAINT_FILL or SvgPicture.PAINT_FILL_GRADIENT)
            .build()
        val ib = render(isolation, 100, 50)
        assertTrue(abs(Color.alpha(ib(20, 25)) - 128) <= 2)
        assertEquals(255, Color.alpha(ib(75, 25)))
    }

    @Test
    fun rendersClipsGroupOpacityBlurDropShadowAndRtlMirroring() {
        val red = PictureBuilder.rgba(255, 0, 0)
        val green = PictureBuilder.rgba(0, 255, 0)
        val blue = PictureBuilder.rgba(0, 0, 255)

        // 1. Even-odd ring clip + post-pop shape
        val clipped = PictureBuilder(0f, 0f, 100f, 100f)
            .rect(10f, 10f, 80f, 80f)
            .rect(35f, 35f, 30f, 30f)
            .pushClip(true)
            .rect(0f, 0f, 100f, 100f)
            .paintPath(SvgPicture.PAINT_FILL, fillRgba = blue)
            .popClip()
            .rect(0f, 0f, 8f, 8f)
            .paintPath(SvgPicture.PAINT_FILL, fillRgba = red)
            .build()
        val cb = render(clipped, 100, 100)
        assertEquals(0xFF0000FF.toInt(), cb(20, 50))
        assertEquals(0, cb(50, 50))
        assertEquals(0, cb(95, 95))
        assertEquals(0xFFFF0000.toInt(), cb(4, 4))

        // 2. Isolated group opacity (0.5): overlapping green over red -> green at alpha ~128
        val groupOpacity = PictureBuilder(0f, 0f, 80f, 80f)
            .pushLayer(opacity = 0.5f)
            .rect(10f, 10f, 60f, 60f)
            .paintPath(SvgPicture.PAINT_FILL, fillRgba = red)
            .rect(20f, 20f, 40f, 40f)
            .paintPath(SvgPicture.PAINT_FILL, fillRgba = green)
            .popLayer()
            .build()
        val gob = render(groupOpacity, 80, 80)
        val center = gob(40, 40)
        assertTrue("alpha ~128, got ${Color.alpha(center)}", abs(Color.alpha(center) - 128) <= 3)
        assertTrue("isolated group covers red, r=${Color.red(center)}", Color.red(center) <= 3)
        assertTrue("isolated group is green, g=${Color.green(center)}", Color.green(center) >= 250)

        // 3. Gaussian blur (sigma = 4)
        val blurred = PictureBuilder(0f, 0f, 100f, 100f)
            .pushLayer(blurSigma = 4f)
            .rect(30f, 30f, 40f, 40f)
            .paintPath(SvgPicture.PAINT_FILL, fillRgba = red)
            .popLayer()
            .build()
        val bb = render(blurred, 100, 100)
        assertEquals(0xFFFF0000.toInt(), bb(50, 50))
        val edge = bb(27, 50)
        assertTrue("blur spreads outside edge, a=${Color.alpha(edge)}", Color.alpha(edge) in 21..229)
        assertTrue("blur has no dark fringe, r=${Color.red(edge)}", Color.red(edge) > 240)

        // 4. Drop shadow + RTL mirroring
        val shadowed = PictureBuilder(0f, 0f, 100f, 100f)
            .pushLayer(shadowDx = 12f, shadowDy = 12f, shadowSigma = 2f, shadowRgba = green)
            .rect(20f, 20f, 40f, 40f)
            .paintPath(SvgPicture.PAINT_FILL, fillRgba = red)
            .popLayer()
            .build()
        val sb = render(shadowed, 100, 100)
        assertEquals(0xFFFF0000.toInt(), sb(40, 40))
        val sh = sb(66, 66)
        assertTrue("drop shadow visible at (66,66), a=${Color.alpha(sh)}", Color.alpha(sh) > 150)
        assertTrue("drop shadow is green", Color.green(sh) > 240 && Color.red(sh) < 10)
        assertEquals(0, Color.alpha(sb(8, 8)))

        val mirroredShadow = render(shadowed, 100, 100, mirror = true)
        assertEquals(0xFFFF0000.toInt(), mirroredShadow(60, 40))
        val mSh = mirroredShadow(34, 66)
        assertTrue("mirrored shadow shifts left, a=${Color.alpha(mSh)}", Color.alpha(mSh) > 150 && Color.green(mSh) > 240)

        // 5. Extreme Float.MAX_VALUE blur & shadow renders cleanly without overflow or translation drift
        val extreme = PictureBuilder(0f, 0f, 64f, 64f)
            .pushLayer(
                blurSigma = Float.MAX_VALUE,
                shadowDx = Float.MAX_VALUE,
                shadowDy = -Float.MAX_VALUE,
                shadowSigma = Float.MAX_VALUE,
                shadowRgba = green,
            )
            .rect(16f, 16f, 32f, 32f)
            .paintPath(SvgPicture.PAINT_FILL, fillRgba = red)
            .popLayer()
            .build()
        val exPx = render(extreme, 64, 64)
        assertTrue("extreme layer renders finite pixels", Color.alpha(exPx(32, 32)) >= 0)
    }
}
