package io.github.nativeview.modules.svg;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

/**
 * Robolectric NATIVE Skia pixel tests for full Figma illustration rendering in
 * {@link NvSvgAndroidComponent}: linear &amp; radial gradients (transforms, spread modes, focal
 * circles, degenerate fallbacks), dashed &amp; gradient strokes, nested nonzero/evenodd clips,
 * isolated opacity / Gaussian blur / drop-shadow layers, RTL mirroring, and state isolation.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public final class IllustrationRenderTest {
    private static Bitmap render(byte[] picture, int w, int h, boolean mirror) {
        final Bitmap bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        final NvSvgAndroidComponent comp = new NvSvgAndroidComponent();
        assertTrue(comp.drawPicture(new Canvas(bmp), w, h, picture, false, 0, mirror));
        return bmp;
    }

    private static Bitmap render(byte[] picture, int w, int h) {
        return render(picture, w, h, false);
    }

    @Test
    public void rendersLinearGradientsTransformsSpreadModesAndDegenerateFallback() {
        final int red = PictureBuilder.rgba(255, 0, 0, 255);
        final int green = PictureBuilder.rgba(0, 255, 0, 255);
        final int blue = PictureBuilder.rgba(0, 0, 255, 255);

        // 1. Horizontal red -> blue across [0..100]
        final byte[] horiz = new PictureBuilder(0f, 0f, 100f, 100f)
                .beginLinearGradient(SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD,
                        0f, 0f, 100f, 0f, 1f, 0f, 0f, 1f, 0f, 0f)
                .stop(0f, red)
                .stop(1f, blue)
                .rect(0f, 0f, 100f, 100f)
                .paintPath(SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_GRADIENT, 0, 0, 0f)
                .build();
        final Bitmap hb = render(horiz, 100, 100);
        assertTrue(Color.red(hb.getPixel(2, 50)) > 240 && Color.blue(hb.getPixel(2, 50)) < 15);
        assertTrue(Math.abs(Color.red(hb.getPixel(50, 50)) - 128) <= 6);
        assertTrue(Math.abs(Color.blue(hb.getPixel(50, 50)) - 128) <= 6);
        assertTrue(Color.red(hb.getPixel(98, 50)) < 15 && Color.blue(hb.getPixel(98, 50)) > 240);

        // 2. 90-degree SVG matrix(0 1 -1 0 100 0): red at top (y=2), blue at bottom (y=98), uniform horizontally
        final byte[] rotated = new PictureBuilder(0f, 0f, 100f, 100f)
                .beginLinearGradient(SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD,
                        0f, 0f, 100f, 0f, 0f, 1f, -1f, 0f, 100f, 0f)
                .stop(0f, red)
                .stop(1f, blue)
                .rect(0f, 0f, 100f, 100f)
                .paintPath(SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_GRADIENT, 0, 0, 0f)
                .build();
        final Bitmap rb = render(rotated, 100, 100);
        final int topL = rb.getPixel(15, 2);
        final int topR = rb.getPixel(85, 2);
        final int botL = rb.getPixel(15, 98);
        assertTrue(Color.red(topL) > 240 && Color.blue(topL) < 15);
        assertEquals(topL, topR);
        assertTrue(Color.red(botL) < 15 && Color.blue(botL) > 240);

        // 3. Spread modes PAD vs REFLECT vs REPEAT on [20..40]
        final Bitmap padBmp = render(spreadPicture(SvgPicture.SPREAD_PAD, red, blue), 100, 40);
        final Bitmap reflectBmp = render(spreadPicture(SvgPicture.SPREAD_REFLECT, red, blue), 100, 40);
        final Bitmap repeatBmp = render(spreadPicture(SvgPicture.SPREAD_REPEAT, red, blue), 100, 40);
        // At x=58 (just before end of second period [40..60]): PAD=blue, REFLECT=red, REPEAT=blue
        assertTrue(Color.blue(padBmp.getPixel(58, 20)) > 240);
        assertTrue(Color.red(reflectBmp.getPixel(58, 20)) > 220);
        assertTrue(Color.blue(repeatBmp.getPixel(58, 20)) > 220);
        // At x=42 (just after 40): REFLECT=blue, REPEAT=red
        assertTrue(Color.blue(reflectBmp.getPixel(42, 20)) > 220);
        assertTrue(Color.red(repeatBmp.getPixel(42, 20)) > 220);

        // 4. Degenerate zero-length linear gradient falls back to last stop (green)
        final byte[] degen = new PictureBuilder(0f, 0f, 40f, 40f)
                .beginLinearGradient(SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD,
                        10f, 10f, 10f, 10f, 1f, 0f, 0f, 1f, 0f, 0f)
                .stop(0f, red)
                .stop(1f, green)
                .rect(0f, 0f, 40f, 40f)
                .paintPath(SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_GRADIENT, 0, 0, 0f)
                .build();
        assertEquals(0xFF00FF00, render(degen, 40, 40).getPixel(20, 20));

        // 5. Singular transform draws nothing
        final byte[] singular = new PictureBuilder(0f, 0f, 40f, 40f)
                .beginLinearGradient(SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD,
                        0f, 0f, 40f, 0f, 0f, 0f, 0f, 0f, 0f, 0f)
                .stop(0f, red)
                .stop(1f, blue)
                .rect(0f, 0f, 40f, 40f)
                .paintPath(SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_GRADIENT, 0, 0, 0f)
                .build();
        assertEquals(0, render(singular, 40, 40).getPixel(20, 20));
    }

    private static byte[] spreadPicture(int spread, int c0, int c1) {
        return new PictureBuilder(0f, 0f, 100f, 40f)
                .beginLinearGradient(SvgPicture.GRADIENT_SLOT_FILL, spread,
                        20f, 0f, 40f, 0f, 1f, 0f, 0f, 1f, 0f, 0f)
                .stop(0f, c0)
                .stop(1f, c1)
                .rect(0f, 0f, 100f, 40f)
                .paintPath(SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_GRADIENT, 0, 0, 0f)
                .build();
    }

    @Test
    public void rendersRadialGradientsEllipticalFocalAndDegenerate() {
        final int red = PictureBuilder.rgba(255, 0, 0, 255);
        final int blue = PictureBuilder.rgba(0, 0, 255, 255);

        // 1. Centered radial gradient
        final byte[] centered = new PictureBuilder(0f, 0f, 100f, 100f)
                .beginRadialGradient(SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD,
                        50f, 50f, 40f, 50f, 50f, 0f, 1f, 0f, 0f, 1f, 0f, 0f)
                .stop(0f, red)
                .stop(1f, blue)
                .rect(0f, 0f, 100f, 100f)
                .paintPath(SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_GRADIENT, 0, 0, 0f)
                .build();
        final Bitmap cb = render(centered, 100, 100);
        assertTrue(Color.red(cb.getPixel(50, 50)) > 245);
        assertTrue(Math.abs(Color.red(cb.getPixel(70, 50)) - 128) <= 8);
        assertTrue(Color.blue(cb.getPixel(95, 50)) > 245);

        // 2. Elliptical radial via Affine2D scaleY=0.5, ty=25 -> vertical radius is 20, horizontal radius is 40
        final byte[] elliptical = new PictureBuilder(0f, 0f, 100f, 100f)
                .beginRadialGradient(SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD,
                        50f, 50f, 40f, 50f, 50f, 0f, 1f, 0f, 0f, 0.5f, 0f, 25f)
                .stop(0f, red)
                .stop(1f, blue)
                .rect(0f, 0f, 100f, 100f)
                .paintPath(SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_GRADIENT, 0, 0, 0f)
                .build();
        final Bitmap eb = render(elliptical, 100, 100);
        assertTrue(Color.red(eb.getPixel(50, 50)) > 245);
        // (70, 50) is at distance 20 along x (t = 0.5 -> purple), while (50, 75) is beyond vertical radius 20 (t >= 1 -> blue)
        assertTrue(Math.abs(Color.red(eb.getPixel(70, 50)) - 128) <= 8);
        assertTrue(Color.blue(eb.getPixel(50, 75)) > 245 && Color.red(eb.getPixel(50, 75)) < 10);

        // 3. Concentric focal radius fr=20, r=40: inside r<20 stays pure red
        final byte[] concentricFr = new PictureBuilder(0f, 0f, 100f, 100f)
                .beginRadialGradient(SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD,
                        50f, 50f, 40f, 50f, 50f, 20f, 1f, 0f, 0f, 1f, 0f, 0f)
                .stop(0f, red)
                .stop(1f, blue)
                .rect(0f, 0f, 100f, 100f)
                .paintPath(SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_GRADIENT, 0, 0, 0f)
                .build();
        final Bitmap frb = render(concentricFr, 100, 100);
        assertTrue(Color.red(frb.getPixel(65, 50)) > 245);
        assertTrue(Math.abs(Color.red(frb.getPixel(80, 50)) - 128) <= 8);
        assertTrue(Color.blue(frb.getPixel(95, 50)) > 245);

        // 4. Off-center focal point (fx=25, fy=50) inside (cx=50, cy=50, r=45)
        final byte[] offCenter = new PictureBuilder(0f, 0f, 100f, 100f)
                .beginRadialGradient(SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD,
                        50f, 50f, 45f, 25f, 50f, 0f, 1f, 0f, 0f, 1f, 0f, 0f)
                .stop(0f, red)
                .stop(1f, blue)
                .rect(0f, 0f, 100f, 100f)
                .paintPath(SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_GRADIENT, 0, 0, 0f)
                .build();
        final Bitmap ocb = render(offCenter, 100, 100);
        assertTrue("focal point must be redder than opposite side",
                Color.red(ocb.getPixel(25, 50)) > Color.red(ocb.getPixel(75, 50)));

        // 5. Degenerate zero-radius radial gradient falls back to last stop (blue)
        final byte[] degen = new PictureBuilder(0f, 0f, 40f, 40f)
                .beginRadialGradient(SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD,
                        20f, 20f, 0f, 20f, 20f, 0f, 1f, 0f, 0f, 1f, 0f, 0f)
                .stop(0f, red)
                .stop(1f, blue)
                .rect(0f, 0f, 40f, 40f)
                .paintPath(SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_GRADIENT, 0, 0, 0f)
                .build();
        assertEquals(0xFF0000FF, render(degen, 40, 40).getPixel(20, 20));
    }

    @Test
    public void rendersDashedAndGradientStrokesWithStateIsolation() {
        final int red = PictureBuilder.rgba(255, 0, 0, 255);
        final int blue = PictureBuilder.rgba(0, 0, 255, 255);
        final int green = PictureBuilder.rgba(0, 255, 0, 255);
        final int translucent = PictureBuilder.rgba(255, 0, 0, 128);

        // Dashed gradient stroke along y=20 (on=16, off=16, butt cap) + shifted offset=16 along y=50
        final byte[] dashed = new PictureBuilder(0f, 0f, 100f, 100f)
                .beginLinearGradient(SvgPicture.GRADIENT_SLOT_STROKE, SvgPicture.SPREAD_PAD,
                        0f, 0f, 100f, 0f, 1f, 0f, 0f, 1f, 0f, 0f)
                .stop(0f, red)
                .stop(1f, blue)
                .dashPair(16f, 16f)
                .moveTo(0f, 20f)
                .lineTo(100f, 20f)
                .paintPath(
                        SvgPicture.PAINT_STROKE | SvgPicture.PAINT_STROKE_GRADIENT | SvgPicture.PAINT_STROKE_CAP_BUTT,
                        0, 0, 8f)
                .dashPair(16f, 16f)
                .dashOffset(16f)
                .moveTo(0f, 50f)
                .lineTo(100f, 50f)
                .paintPath(
                        SvgPicture.PAINT_STROKE | SvgPicture.PAINT_STROKE_CAP_BUTT,
                        0, green, 8f)
                // Solid stroke on y=80 verifies dash and gradient never leak from previous strokes
                .moveTo(0f, 80f)
                .lineTo(100f, 80f)
                .paintPath(SvgPicture.PAINT_STROKE | SvgPicture.PAINT_STROKE_CAP_BUTT, 0, green, 8f)
                .build();
        final Bitmap bmp = render(dashed, 100, 100);
        // Line 1 (y=20): dash at x=8 (reddish), gap at x=24 (transparent), dash at x=72 (bluish)
        assertTrue(Color.alpha(bmp.getPixel(8, 20)) > 240 && Color.red(bmp.getPixel(8, 20)) > 200);
        assertEquals(0, Color.alpha(bmp.getPixel(24, 20)));
        assertTrue(Color.alpha(bmp.getPixel(72, 20)) > 240 && Color.blue(bmp.getPixel(72, 20)) > 150);
        // Line 2 (y=50, offset=16): gap at x=8, dash at x=24 (green)
        assertEquals(0, Color.alpha(bmp.getPixel(8, 50)));
        assertEquals(0xFF00FF00, bmp.getPixel(24, 50));
        // Line 3 (y=80): continuous solid green across both x=8 and x=24
        assertEquals(0xFF00FF00, bmp.getPixel(8, 80));
        assertEquals(0xFF00FF00, bmp.getPixel(24, 80));

        // Translucent solid fill followed by opaque gradient fill must NOT dim the gradient
        final byte[] isolation = new PictureBuilder(0f, 0f, 100f, 50f)
                .rect(0f, 0f, 40f, 50f)
                .paintPath(SvgPicture.PAINT_FILL, translucent, 0, 0f)
                .beginLinearGradient(SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD,
                        50f, 0f, 100f, 0f, 1f, 0f, 0f, 1f, 0f, 0f)
                .stop(0f, green)
                .stop(1f, blue)
                .rect(50f, 0f, 50f, 50f)
                .paintPath(SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_GRADIENT, 0, 0, 0f)
                .build();
        final Bitmap ib = render(isolation, 100, 50);
        assertTrue(Math.abs(Color.alpha(ib.getPixel(20, 25)) - 128) <= 2);
        assertEquals(255, Color.alpha(ib.getPixel(75, 25)));
    }

    @Test
    public void rendersNonZeroAndEvenOddClipsAndNestedLayersWithBlurAndDropShadow() {
        final int red = PictureBuilder.rgba(255, 0, 0, 255);
        final int green = PictureBuilder.rgba(0, 255, 0, 255);
        final int blue = PictureBuilder.rgba(0, 0, 255, 255);

        // 1. Even-odd ring clip + post-pop unclipped dot
        final byte[] clipped = new PictureBuilder(0f, 0f, 100f, 100f)
                .rect(10f, 10f, 80f, 80f)
                .rect(35f, 35f, 30f, 30f)
                .pushClip(true)
                .rect(0f, 0f, 100f, 100f)
                .paintPath(SvgPicture.PAINT_FILL, blue, 0, 0f)
                .popClip()
                .rect(0f, 0f, 8f, 8f)
                .paintPath(SvgPicture.PAINT_FILL, red, 0, 0f)
                .build();
        final Bitmap cb = render(clipped, 100, 100);
        assertEquals(0xFF0000FF, cb.getPixel(20, 50));
        assertEquals("center hole of even-odd clip stays transparent", 0, cb.getPixel(50, 50));
        assertEquals("outside clip stays transparent", 0, cb.getPixel(95, 95));
        assertEquals("post-pop shape draws outside clip", 0xFFFF0000, cb.getPixel(4, 4));

        // 2. Isolated group opacity (0.5): overlapping green over red yields pure green at alpha ~128 (zero red bleed)
        final byte[] groupOpacity = new PictureBuilder(0f, 0f, 80f, 80f)
                .pushLayer(0.5f, 0f, 0f, 0f, 0f, 0)
                .rect(10f, 10f, 60f, 60f)
                .paintPath(SvgPicture.PAINT_FILL, red, 0, 0f)
                .rect(20f, 20f, 40f, 40f)
                .paintPath(SvgPicture.PAINT_FILL, green, 0, 0f)
                .popLayer()
                .build();
        final Bitmap gob = render(groupOpacity, 80, 80);
        final int center = gob.getPixel(40, 40);
        assertTrue("group opacity alpha ~128, got " + Color.alpha(center), Math.abs(Color.alpha(center) - 128) <= 3);
        assertTrue("isolated group covers red completely, r=" + Color.red(center), Color.red(center) <= 3);
        assertTrue("isolated group is green, g=" + Color.green(center), Color.green(center) >= 250);

        // 3. Gaussian blur (sigma = 4) spreads red outside [30..70] without dark halo
        final byte[] blurred = new PictureBuilder(0f, 0f, 100f, 100f)
                .pushLayer(1f, 4f, 0f, 0f, 0f, 0)
                .rect(30f, 30f, 40f, 40f)
                .paintPath(SvgPicture.PAINT_FILL, red, 0, 0f)
                .popLayer()
                .build();
        final Bitmap bb = render(blurred, 100, 100);
        assertEquals(0xFFFF0000, bb.getPixel(50, 50));
        final int blurEdge = bb.getPixel(27, 50);
        assertTrue("blur extends outside hard edge, a=" + Color.alpha(blurEdge),
                Color.alpha(blurEdge) > 20 && Color.alpha(blurEdge) < 230);
        assertTrue("blur has no dark fringe, r=" + Color.red(blurEdge), Color.red(blurEdge) > 240);

        // 4. Drop shadow (dx=12, dy=12, sigma=2, green) under red square [20..60]
        final byte[] shadowed = new PictureBuilder(0f, 0f, 100f, 100f)
                .pushLayer(1f, 0f, 12f, 12f, 2f, green)
                .rect(20f, 20f, 40f, 40f)
                .paintPath(SvgPicture.PAINT_FILL, red, 0, 0f)
                .popLayer()
                .build();
        final Bitmap sb = render(shadowed, 100, 100);
        assertEquals(0xFFFF0000, sb.getPixel(40, 40));
        final int shPx = sb.getPixel(66, 66);
        assertTrue("drop shadow visible at (66,66), a=" + Color.alpha(shPx), Color.alpha(shPx) > 150);
        assertTrue("drop shadow is green, g=" + Color.green(shPx), Color.green(shPx) > 240 && Color.red(shPx) < 10);
        assertEquals(0, Color.alpha(sb.getPixel(8, 8)));

        // 5. Horizontal RTL mirror flips drop shadow offset to the left
        final Bitmap mirroredShadow = render(shadowed, 100, 100, true);
        assertEquals(0xFFFF0000, mirroredShadow.getPixel(60, 40));
        final int mirroredSh = mirroredShadow.getPixel(34, 66);
        assertTrue("mirrored shadow shifts left to (34,66), a=" + Color.alpha(mirroredSh),
                Color.alpha(mirroredSh) > 150 && Color.green(mirroredSh) > 240);

        // 6. Combined blur+shadow padding uses sum (not max) and extreme Float.MAX_VALUE never overflows
        final SvgPicture.LayerSpec combined = new SvgPicture.LayerSpec(1f, 10f, 5f, 7f, 10f, 0xFF000000);
        final PictureEffects.LayerBounds combBounds = PictureEffects.computeLayerBounds(combined, 100.0, 100.0, 1f);
        assertEquals(65, combBounds.padX);
        assertEquals(67, combBounds.padY);
        assertEquals(230, combBounds.widthPx);
        assertEquals(234, combBounds.heightPx);

        final SvgPicture.LayerSpec extremeSpec = new SvgPicture.LayerSpec(
                1f, Float.MAX_VALUE, Float.MAX_VALUE, -Float.MAX_VALUE, Float.MAX_VALUE, 0xFF00FF00);
        final PictureEffects.LayerBounds extBounds = PictureEffects.computeLayerBounds(extremeSpec, 200.0, 100.0, 2f);
        assertEquals((PictureEffects.MAX_LAYER_DIM - 200) / 2, extBounds.padX);
        assertEquals((PictureEffects.MAX_LAYER_DIM - 100) / 2, extBounds.padY);
        assertTrue(extBounds.widthPx <= PictureEffects.MAX_LAYER_DIM
                && extBounds.heightPx <= PictureEffects.MAX_LAYER_DIM);

        final byte[] extremeLayer = new PictureBuilder(0f, 0f, 64f, 64f)
                .pushLayer(1f, Float.MAX_VALUE, Float.MAX_VALUE, -Float.MAX_VALUE, Float.MAX_VALUE, green)
                .rect(16f, 16f, 32f, 32f)
                .paintPath(SvgPicture.PAINT_FILL, red, 0, 0f)
                .popLayer()
                .build();
        final Bitmap extremeBmp = render(extremeLayer, 64, 64);
        assertEquals(64, extremeBmp.getWidth());
    }
}
