package io.github.nativeview.modules.svg;

import static org.junit.Assert.*;

import android.content.Context;
import android.graphics.Bitmap;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.RemoteViews;
import io.github.nativeview.host.PackedSceneBuilder;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.svg.generated.NvSvgPicture;
import io.github.nativeview.modules.svg.generated.NvSvgTables;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {24, 34})
public final class SvgRemoteViewsTest {

    @After
    public void tearDown() {
        SvgRemoteViews.clearCache();
    }

    private static SvgModel sampleModel(boolean hasTint, int tintRgba, boolean mirrorDirectional) {
        final int[] ops = new int[] {
            NvSvgPicture.OP_MOVE_TO, SvgModelTest.f(2f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(22f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(22f), SvgModelTest.f(22f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH,
            SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_CURRENT_COLOR,
            0xFF << 24,
            0,
            SvgModelTest.f(0f),
        };
        final byte[] raw = SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 5, ops);
        return SvgModel.decode(raw, hasTint, tintRgba, mirrorDirectional);
    }

    @Test
    public void inflatesRemoteViewsAndCachesBoundedBitmaps() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final SvgModel model = sampleModel(true, SvgModelTest.rgba(0, 122, 255, 255), true);
        assertNotNull(model);

        final RemoteViews rv = SvgRemoteViews.build(ctx, model, 48, 48, false, "Arrow");
        final FrameLayout parent = new FrameLayout(ctx);
        final View inflated = rv.apply(ctx, parent);
        assertTrue(inflated instanceof ImageView);
        assertEquals("Arrow", inflated.getContentDescription());

        // LRU cache returns the exact same Bitmap for identical key.
        final Bitmap first = SvgRemoteViews.renderBitmap(model, 48, 48, false);
        final Bitmap second = SvgRemoteViews.renderBitmap(model, 48, 48, false);
        assertNotNull(first);
        assertSame(first, second);
        assertEquals(48, first.getWidth());
        assertEquals(48, first.getHeight());
        assertTrue(SvgRemoteViews.cacheSizeBytes() > 0);

        // RTL mirroring and different tint produce distinct cached entries.
        final Bitmap rtl = SvgRemoteViews.renderBitmap(model, 48, 48, true);
        assertNotNull(rtl);
        assertNotSame(first, rtl);

        final SvgModel untinted = sampleModel(false, 0, true);
        final Bitmap untintedBmp = SvgRemoteViews.renderBitmap(untinted, 48, 48, false);
        assertNotNull(untintedBmp);
        assertNotSame(first, untintedBmp);

        // Tint-invariant pictures (no currentColor) share one cached Bitmap across different tints.
        final int[] fixedOps = new int[] {
            NvSvgPicture.OP_MOVE_TO, SvgModelTest.f(2f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(22f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(22f), SvgModelTest.f(22f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH,
            NvSvgPicture.PAINT_FILL,
            SvgModelTest.rgba(255, 0, 0, 255),
            0,
            SvgModelTest.f(0f),
        };
        final byte[] fixedRaw = SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 5, fixedOps);
        final SvgModel fixedRedTint = SvgModel.decode(fixedRaw, true, SvgModelTest.rgba(0, 255, 0, 255), false);
        final SvgModel fixedBlueTint = SvgModel.decode(fixedRaw, true, SvgModelTest.rgba(0, 0, 255, 255), false);
        final SvgModel fixedUntinted = SvgModel.decode(fixedRaw, false, 0, false);
        assertNotNull(fixedRedTint);
        assertFalse(fixedRedTint.hasCurrentColor());
        final Bitmap fixedA = SvgRemoteViews.renderBitmap(fixedRedTint, 32, 32, false);
        final Bitmap fixedB = SvgRemoteViews.renderBitmap(fixedBlueTint, 32, 32, false);
        final Bitmap fixedC = SvgRemoteViews.renderBitmap(fixedUntinted, 32, 32, false);
        assertSame(fixedA, fixedB);
        assertSame(fixedA, fixedC);
    }

    @Test
    public void clampsOversizedDimensionsToProtectBinderCap() {
        final SvgModel model = sampleModel(false, 0, false);
        final Bitmap clamped = SvgRemoteViews.renderBitmap(model, 1024, 512, false);
        assertNotNull(clamped);
        assertEquals(SvgRemoteViews.MAX_BITMAP_DIM_PX, clamped.getWidth());
        assertEquals(SvgRemoteViews.MAX_BITMAP_DIM_PX / 2, clamped.getHeight());

        assertNull(SvgRemoteViews.clampDimensions(0, 48, 256));
        assertNull(SvgRemoteViews.clampDimensions(48, -1, 256));
        assertNull(SvgRemoteViews.renderBitmap(model, 0, 48, false));

        // renderBitmapDp rejects non-positive / non-finite dp and preserves aspect ratio for huge dp.
        assertNull(SvgRemoteViews.renderBitmapDp(model, 0f, 48f, 2f, false));
        assertNull(SvgRemoteViews.renderBitmapDp(model, -4f, 48f, 2f, false));
        assertNull(SvgRemoteViews.renderBitmapDp(model, 48f, 0f, 2f, false));
        assertNull(SvgRemoteViews.renderBitmapDp(model, 48f, -4f, 2f, false));
        assertNull(SvgRemoteViews.renderBitmapDp(model, Float.NaN, 48f, 2f, false));
        assertNull(SvgRemoteViews.renderBitmapDp(model, 48f, 48f, 0f, false));

        final Bitmap hugeDp = SvgRemoteViews.renderBitmapDp(model, 1e9f, 5e8f, 3f, false);
        assertNotNull(hugeDp);
        assertEquals(SvgRemoteViews.MAX_BITMAP_DIM_PX, hugeDp.getWidth());
        assertEquals(SvgRemoteViews.MAX_BITMAP_DIM_PX / 2, hugeDp.getHeight());

        final Bitmap normalDp = SvgRemoteViews.renderBitmapDp(model, 24f, 12f, 2f, false);
        assertNotNull(normalDp);
        assertEquals(48, normalDp.getWidth());
        assertEquals(24, normalDp.getHeight());
    }

    @Test
    @Config(sdk = 34)
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    public void rendersPixelsForRtlMirroringTintVsFixedColorAndEvenOddWinding() {
        // Asymmetric filled rectangle on the left half [2..10, 2..22] of 24x24 viewBox.
        final int[] leftRectOps = new int[] {
            NvSvgPicture.OP_MOVE_TO, SvgModelTest.f(2f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(10f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(10f), SvgModelTest.f(22f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(2f), SvgModelTest.f(22f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH,
            SvgPicture.PAINT_FILL,
            SvgModelTest.rgba(0, 0, 255, 255),
            0,
            SvgModelTest.f(0f),
        };
        final byte[] leftRectBytes = SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 6, leftRectOps);

        final SvgModel mirrored = SvgModel.decode(leftRectBytes, false, 0, true);
        assertNotNull(mirrored);
        final Bitmap ltrBmp = SvgRemoteViews.renderBitmap(mirrored, 48, 48, false);
        final Bitmap rtlBmp = SvgRemoteViews.renderBitmap(mirrored, 48, 48, true);
        assertNotNull(ltrBmp);
        assertNotNull(rtlBmp);
        assertEquals(0xFF0000FF, ltrBmp.getPixel(12, 24));
        assertEquals(0, ltrBmp.getPixel(36, 24));
        assertEquals(0, rtlBmp.getPixel(12, 24));
        assertEquals(0xFF0000FF, rtlBmp.getPixel(36, 24));

        // mirrorDirectional == false stays unmirrored even when isRtl == true.
        final SvgModel nonMirrored = SvgModel.decode(leftRectBytes, false, 0, false);
        assertNotNull(nonMirrored);
        final Bitmap rtlNonMirrored = SvgRemoteViews.renderBitmap(nonMirrored, 48, 48, true);
        assertNotNull(rtlNonMirrored);
        assertEquals(0xFF0000FF, rtlNonMirrored.getPixel(12, 24));
        assertEquals(0, rtlNonMirrored.getPixel(36, 24));

        // Tint vs fixed color: left half uses currentColor, right half uses fixed red.
        final int[] twoToneOps = new int[] {
            NvSvgPicture.OP_MOVE_TO, SvgModelTest.f(1f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(11f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(11f), SvgModelTest.f(22f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(1f), SvgModelTest.f(22f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH,
            SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_CURRENT_COLOR,
            0xFF << 24,
            0,
            SvgModelTest.f(0f),
            NvSvgPicture.OP_MOVE_TO, SvgModelTest.f(13f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(23f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(23f), SvgModelTest.f(22f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(13f), SvgModelTest.f(22f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH,
            SvgPicture.PAINT_FILL,
            SvgModelTest.rgba(255, 0, 0, 255),
            0,
            SvgModelTest.f(0f),
        };
        final byte[] twoToneBytes = SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 12, twoToneOps);
        final SvgModel tinted = SvgModel.decode(twoToneBytes, true, SvgModelTest.rgba(0, 255, 0, 255), false);
        final SvgModel untinted = SvgModel.decode(twoToneBytes, false, 0, false);
        assertNotNull(tinted);
        assertNotNull(untinted);

        final Bitmap tintedBmp = SvgRemoteViews.renderBitmap(tinted, 48, 48, false);
        final Bitmap untintedBmp = SvgRemoteViews.renderBitmap(untinted, 48, 48, false);
        assertNotNull(tintedBmp);
        assertNotNull(untintedBmp);
        assertEquals(0xFF00FF00, tintedBmp.getPixel(12, 24));
        assertEquals(0xFFFF0000, tintedBmp.getPixel(36, 24));
        assertEquals(0xFF000000, untintedBmp.getPixel(12, 24));
        assertEquals(0xFFFF0000, untintedBmp.getPixel(36, 24));

        // Even-odd winding punches hole inside concentric same-winding squares; non-zero fills center.
        final int[] evenOddOps = concentricSquareOps(SvgPicture.PAINT_FILL | SvgPicture.PAINT_EVEN_ODD);
        final int[] nonZeroOps = concentricSquareOps(SvgPicture.PAINT_FILL);
        final Bitmap evenOddBmp = SvgRemoteViews.renderBitmap(
                SvgModel.decode(SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 11, evenOddOps), false, 0, false),
                48, 48, false);
        final Bitmap nonZeroBmp = SvgRemoteViews.renderBitmap(
                SvgModel.decode(SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 11, nonZeroOps), false, 0, false),
                48, 48, false);
        assertNotNull(evenOddBmp);
        assertNotNull(nonZeroBmp);
        assertEquals(0xFF0000FF, evenOddBmp.getPixel(6, 24));
        assertEquals(0, evenOddBmp.getPixel(24, 24));
        assertEquals(0xFF0000FF, nonZeroBmp.getPixel(6, 24));
        assertEquals(0xFF0000FF, nonZeroBmp.getPixel(24, 24));
    }

    @Test
    @Config(sdk = 34)
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    public void rendersImplicitSubpathsBareCloseOverflowViewBoxAndZeroCopyLookup() {
        final int red = SvgModelTest.rgba(255, 0, 0, 255);

        // Implicit LineTo at start (no leading MoveTo -> starts at (0, 0)).
        final int[] lineStart = new int[] {
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(24f), SvgModelTest.f(0f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(24f), SvgModelTest.f(24f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(0f), SvgModelTest.f(24f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH, SvgPicture.PAINT_FILL, red, 0, SvgModelTest.f(0f),
        };
        final Bitmap lineStartBmp = SvgRemoteViews.renderBitmap(
                SvgModel.decode(SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 5, lineStart), false, 0, false),
                48, 48, false);
        assertNotNull(lineStartBmp);
        assertEquals(0xFFFF0000, lineStartBmp.getPixel(24, 24));

        // Implicit QuadTo at start.
        final int[] quadStart = new int[] {
            NvSvgPicture.OP_QUAD_TO, SvgModelTest.f(24f), SvgModelTest.f(0f), SvgModelTest.f(24f), SvgModelTest.f(24f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(0f), SvgModelTest.f(24f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH, SvgPicture.PAINT_FILL, red, 0, SvgModelTest.f(0f),
        };
        final Bitmap quadStartBmp = SvgRemoteViews.renderBitmap(
                SvgModel.decode(SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 4, quadStart), false, 0, false),
                48, 48, false);
        assertNotNull(quadStartBmp);
        assertEquals(0xFFFF0000, quadStartBmp.getPixel(12, 36));

        // Implicit CubicTo at start.
        final int[] cubicStart = new int[] {
            NvSvgPicture.OP_CUBIC_TO,
            SvgModelTest.f(16f), SvgModelTest.f(0f),
            SvgModelTest.f(24f), SvgModelTest.f(8f),
            SvgModelTest.f(24f), SvgModelTest.f(24f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(0f), SvgModelTest.f(24f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH, SvgPicture.PAINT_FILL, red, 0, SvgModelTest.f(0f),
        };
        final Bitmap cubicStartBmp = SvgRemoteViews.renderBitmap(
                SvgModel.decode(SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 4, cubicStart), false, 0, false),
                48, 48, false);
        assertNotNull(cubicStartBmp);
        assertEquals(0xFFFF0000, cubicStartBmp.getPixel(12, 36));

        // Implicit LineTo / QuadTo / CubicTo after Close (resumes from first subpath's MoveTo(2, 2)).
        final int[] lineAfterClose = new int[] {
            NvSvgPicture.OP_MOVE_TO, SvgModelTest.f(2f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(4f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(2f), SvgModelTest.f(4f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(22f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(22f), SvgModelTest.f(22f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(2f), SvgModelTest.f(22f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH, SvgPicture.PAINT_FILL, red, 0, SvgModelTest.f(0f),
        };
        final Bitmap lineAfterCloseBmp = SvgRemoteViews.renderBitmap(
                SvgModel.decode(SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 9, lineAfterClose), false, 0, false),
                48, 48, false);
        assertNotNull(lineAfterCloseBmp);
        assertEquals(0xFFFF0000, lineAfterCloseBmp.getPixel(30, 30));

        final int[] quadAfterClose = new int[] {
            NvSvgPicture.OP_MOVE_TO, SvgModelTest.f(2f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(4f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(2f), SvgModelTest.f(4f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_QUAD_TO, SvgModelTest.f(22f), SvgModelTest.f(2f), SvgModelTest.f(22f), SvgModelTest.f(22f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(2f), SvgModelTest.f(22f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH, SvgPicture.PAINT_FILL, red, 0, SvgModelTest.f(0f),
        };
        final Bitmap quadAfterCloseBmp = SvgRemoteViews.renderBitmap(
                SvgModel.decode(SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 8, quadAfterClose), false, 0, false),
                48, 48, false);
        assertNotNull(quadAfterCloseBmp);
        assertEquals(0xFFFF0000, quadAfterCloseBmp.getPixel(20, 36));

        final int[] cubicAfterClose = new int[] {
            NvSvgPicture.OP_MOVE_TO, SvgModelTest.f(2f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(4f), SvgModelTest.f(2f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(2f), SvgModelTest.f(4f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_CUBIC_TO,
            SvgModelTest.f(14f), SvgModelTest.f(2f),
            SvgModelTest.f(22f), SvgModelTest.f(10f),
            SvgModelTest.f(22f), SvgModelTest.f(22f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(2f), SvgModelTest.f(22f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH, SvgPicture.PAINT_FILL, red, 0, SvgModelTest.f(0f),
        };
        final Bitmap cubicAfterCloseBmp = SvgRemoteViews.renderBitmap(
                SvgModel.decode(SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 8, cubicAfterClose), false, 0, false),
                48, 48, false);
        assertNotNull(cubicAfterCloseBmp);
        assertEquals(0xFFFF0000, cubicAfterCloseBmp.getPixel(20, 36));

        // Bare Close draws nothing without crashing.
        final int[] bareClose = new int[] {
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH, SvgPicture.PAINT_FILL, red, 0, SvgModelTest.f(0f),
        };
        final Bitmap bareCloseBmp = SvgRemoteViews.renderBitmap(
                SvgModel.decode(SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 2, bareClose), false, 0, false),
                24, 24, false);
        assertNotNull(bareCloseBmp);
        assertEquals(0, bareCloseBmp.getPixel(12, 12));

        // Overflowing viewBox rejects renderBitmap cleanly.
        final byte[] overflowVbBytes = SvgModelTest.buildPicture(1e38f, 1e38f, 1e-4f, 1e-4f, 5, lineStart);
        final SvgModel overflowModel = SvgModel.decode(overflowVbBytes, false, 0, false);
        assertNotNull(overflowModel);
        assertNull(SvgRemoteViews.renderBitmap(overflowModel, 48, 48, false));

        // Zero-copy BufferResourceLookup end-to-end into renderBitmap, plus forged hash rejection.
        final byte[] raw = SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 5, lineStart);
        final ByteBuffer direct = ByteBuffer.allocateDirect(raw.length + 8);
        direct.position(8);
        direct.put(raw);
        direct.position(8);
        direct.limit(8 + raw.length);
        direct.order(ByteOrder.BIG_ENDIAN);

        final PackedSceneBuilder sb = new PackedSceneBuilder(4, 1L, 1);
        sb.node(2, 1, 0f, 0f, 24f, 24f);
        final PackedTable svgTable = sb.table(NvSvgTables.Svg.KEY, 0, NvSvgTables.Svg.WORDS, false);
        svgTable.set(2, NvSvgTables.Svg.PICTURE, 7);
        final SceneReader reader = new SceneReader().attach(sb.header(), sb.slabs());
        final TableReader table = reader.findTable(NvSvgTables.Svg.KEY);

        final SvgModel decoded = SvgModel.decode(reader, table, 2, id -> id == 7 ? direct : null);
        assertNotNull(decoded);
        final Bitmap zcBmp = SvgRemoteViews.renderBitmap(decoded, 48, 48, false);
        assertNotNull(zcBmp);
        assertEquals(0xFFFF0000, zcBmp.getPixel(24, 24));

        // Forged hash rejected before parse.
        final byte[] forged = raw.clone();
        forged[4] ^= 0x01;
        assertNull(SvgModel.decode(forged, false, 0, false));
    }

    private static int[] concentricSquareOps(int paintFlags) {
        return new int[] {
            // Outer square [0..24, 0..24] CW
            NvSvgPicture.OP_MOVE_TO, SvgModelTest.f(0f), SvgModelTest.f(0f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(24f), SvgModelTest.f(0f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(24f), SvgModelTest.f(24f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(0f), SvgModelTest.f(24f),
            NvSvgPicture.OP_CLOSE,
            // Inner square [8..16, 8..16] CW (same winding)
            NvSvgPicture.OP_MOVE_TO, SvgModelTest.f(8f), SvgModelTest.f(8f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(16f), SvgModelTest.f(8f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(16f), SvgModelTest.f(16f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(8f), SvgModelTest.f(16f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH, paintFlags, SvgModelTest.rgba(0, 0, 255, 255), 0, SvgModelTest.f(0f),
        };
    }
}
