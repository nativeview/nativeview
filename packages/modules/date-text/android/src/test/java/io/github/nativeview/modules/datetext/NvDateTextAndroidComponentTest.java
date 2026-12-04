package io.github.nativeview.modules.datetext;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.os.Build;
import android.os.Looper;
import android.view.View;
import android.widget.FrameLayout;
import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvAndroidPaintView;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestResourceHost;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.datetext.generated.NvDateTextTables;
import java.time.Duration;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicLong;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public final class NvDateTextAndroidComponentTest {
    private static int packRgba(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
    }

    private static final class RecordingCanvas extends Canvas {
        final List<String> drawn = new ArrayList<>();
        int lastColor;
        float lastTextSize;
        float lastLetterSpacing;
        Paint.Align lastAlign;
        Typeface lastTypeface;

        RecordingCanvas(Bitmap bmp) {
            super(bmp);
        }

        @Override
        public void drawText(CharSequence text, int start, int end, float x, float y, Paint paint) {
            drawn.add(text.subSequence(start, end).toString());
            lastColor = paint.getColor();
            lastTextSize = paint.getTextSize();
            lastLetterSpacing = paint.getLetterSpacing();
            lastAlign = paint.getTextAlign();
            lastTypeface = paint.getTypeface();
            super.drawText(text, start, end, x, y, paint);
        }
    }

    private static int countNonZeroPixels(Bitmap bmp) {
        int count = 0;
        for (int y = 0; y < bmp.getHeight(); y++) {
            for (int x = 0; x < bmp.getWidth(); x++) {
                if ((bmp.getPixel(x, y) >>> 24) != 0) count++;
            }
        }
        return count;
    }

    private static RecordingCanvas drawView(View v, int w, int h) {
        v.measure(
                View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY));
        v.layout(0, 0, w, h);
        final Bitmap bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        final RecordingCanvas rec = new RecordingCanvas(bmp);
        v.draw(rec);
        return rec;
    }

    @Test
    public void paintsAllSixModesWithDeterministicClockTypographyAndExtremes() {
        final Context context = RuntimeEnvironment.getApplication();
        final long nowS = 1_781_526_600L; // 2026-06-15 12:30:00Z
        final AtomicLong clock = new AtomicLong(nowS);
        final NvDateTextAndroidComponent comp = new NvDateTextAndroidComponent(clock::get);
        final NvAndroidComponentRegistry registry = new NvAndroidComponentRegistry().register(comp);
        final NvSceneRenderer renderer = new NvSceneRenderer(context, new FrameLayout(context), 2f, registry);
        final TestResourceHost host = new TestResourceHost();

        final TestScene s = new TestScene(16, 1L, 1)
                .node(2, 1, 0f, 0f, 160f, 32f) // TIMER
                .node(3, 1, 0f, 36f, 160f, 32f) // BOUNDED_COUNTDOWN
                .node(4, 1, 0f, 72f, 160f, 32f) // RELATIVE
                .node(5, 1, 0f, 108f, 160f, 32f) // TIME
                .node(6, 1, 0f, 144f, 160f, 32f) // DATE
                .node(7, 1, 0f, 180f, 160f, 32f) // OFFSET
                .node(8, 1, 0f, 216f, 160f, 32f) // fallback
                .node(9, 1, 0f, 252f, 160f, 32f) // negative epoch
                .node(10, 1, 0f, 288f, 160f, 32f); // Long.MIN_VALUE
        s.table(NvTables.Typography.KEY, NvTables.Typography.WORDS, false)
                .set(1, NvTables.Typography.COLOR, packRgba(240, 240, 245, 255))
                .set(1, NvTables.Typography.FONT_SIZE, 16f)
                .set(1, NvTables.Typography.FONT_WEIGHT, 700)
                .set(1, NvTables.Typography.FONT_STYLE, NvTables.Values.FontStyle.ITALIC)
                .set(1, NvTables.Typography.TEXT_ALIGN, NvTables.Values.TextAlign.CENTER)
                .set(1, NvTables.Typography.LETTER_SPACING, 2f);
        final PackedTable dt = s.table(NvDateTextTables.DateText.KEY, NvDateTextTables.DateText.WORDS, false);
        dt.set(2, NvDateTextTables.DateText.TARGET_EPOCH_S, nowS + 125L)
                .set(2, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.TIMER);
        dt.set(3, NvDateTextTables.DateText.START_EPOCH_S, nowS - 10L)
                .set(3, NvDateTextTables.DateText.TARGET_EPOCH_S, nowS + 90L)
                .set(3, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.BOUNDED_COUNTDOWN);
        dt.set(4, NvDateTextTables.DateText.TARGET_EPOCH_S, nowS + 3660L)
                .set(4, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.RELATIVE);
        dt.set(5, NvDateTextTables.DateText.TARGET_EPOCH_S, nowS)
                .set(5, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.TIME);
        dt.set(6, NvDateTextTables.DateText.TARGET_EPOCH_S, nowS)
                .set(6, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.DATE);
        dt.set(7, NvDateTextTables.DateText.TARGET_EPOCH_S, nowS - 45L)
                .set(7, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.OFFSET);
        dt.set(8, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.TIMER)
                .set(8, NvDateTextTables.DateText.FALLBACK, "Idle");
        dt.set(9, NvDateTextTables.DateText.TARGET_EPOCH_S, -1L)
                .set(9, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.DATE);
        dt.set(10, NvDateTextTables.DateText.TARGET_EPOCH_S, Long.MIN_VALUE)
                .set(10, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.DATE);
        for (int n = 2; n <= 10; n++) s.primary(n, 1);

        renderer.apply(s.reader(), host);
        assertFalse("deterministic clock never schedules 1Hz tick", comp.isTickScheduledForTest());

        final String[] expected = {"2:05", "1:30", "1h 1m", "12:30", "2026-06-15", "-45s", "Idle", "1969-12-31"};
        for (int i = 0; i < expected.length; i++) {
            final View v = renderer.viewOf(s.id(2 + i));
            assertTrue(v instanceof NvAndroidPaintView);
            final Bitmap bmp = Bitmap.createBitmap(320, 64, Bitmap.Config.ARGB_8888);
            v.measure(View.MeasureSpec.makeMeasureSpec(320, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(64, View.MeasureSpec.EXACTLY));
            v.layout(0, 0, 320, 64);
            final RecordingCanvas rec = new RecordingCanvas(bmp);
            v.draw(rec);
            assertEquals("mode #" + i + " text", List.of(expected[i]), rec.drawn);
            assertTrue("mode #" + i + " painted pixels", countNonZeroPixels(bmp) > 20);
            if (i == 0) {
                assertEquals(Color.argb(255, 240, 240, 245), rec.lastColor);
                assertEquals(32f, rec.lastTextSize, 1e-3f);
                assertEquals((2f * 2f) / 32f, rec.lastLetterSpacing, 1e-4f);
                assertEquals(Paint.Align.CENTER, rec.lastAlign);
                assertNotNull(rec.lastTypeface);
                if (Build.VERSION.SDK_INT >= 28) {
                    assertEquals(700, rec.lastTypeface.getWeight());
                    assertTrue(rec.lastTypeface.isItalic());
                }
            }
        }
        // Long.MIN_VALUE renders a valid negative year without throwing.
        final RecordingCanvas minRec = drawView(renderer.viewOf(s.id(10)), 320, 64);
        assertEquals(1, minRec.drawn.size());
        assertTrue(minRec.drawn.get(0).startsWith("-"));

        // Dynamic ancestor-only Typography delta updates color, weight, italic, align, letterSpacing!
        final TestScene s2 = new TestScene(16, 2L, 1).node(2, 1, 0f, 0f, 160f, 32f);
        final PackedTable typo2 = s2.table(NvTables.Typography.KEY, NvTables.Typography.WORDS, false);
        typo2.set(1, NvTables.Typography.COLOR, packRgba(16, 185, 129, 255))
                .set(1, NvTables.Typography.FONT_SIZE, 20f)
                .set(1, NvTables.Typography.FONT_WEIGHT, 500)
                .set(1, NvTables.Typography.FONT_STYLE, NvTables.Values.FontStyle.NORMAL)
                .set(1, NvTables.Typography.TEXT_ALIGN, NvTables.Values.TextAlign.RIGHT)
                .set(1, NvTables.Typography.LETTER_SPACING, 0f);
        typo2.dirtyOwners(s2.id(1));
        final PackedTable dt2 = s2.table(NvDateTextTables.DateText.KEY, NvDateTextTables.DateText.WORDS, false);
        dt2.set(2, NvDateTextTables.DateText.TARGET_EPOCH_S, nowS + 125L)
                .set(2, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.TIMER);
        s2.primary(2, 1);
        s2.setDirty(new int[0]);
        renderer.apply(s2.reader(), host);

        clock.set(nowS + 5L);
        final RecordingCanvas updated = drawView(renderer.viewOf(s2.id(2)), 320, 64);
        assertEquals(List.of("2:00"), updated.drawn);
        assertEquals(Color.argb(255, 16, 185, 129), updated.lastColor);
        assertEquals(40f, updated.lastTextSize, 1e-3f);
        assertEquals(0f, updated.lastLetterSpacing, 1e-4f);
        assertEquals(Paint.Align.RIGHT, updated.lastAlign);
        if (Build.VERSION.SDK_INT >= 28) {
            assertEquals(500, updated.lastTypeface.getWeight());
            assertFalse(updated.lastTypeface.isItalic());
        }
    }

    @Test
    public void liveClockSchedulesCoalescedBoundaryAligned1HzTickAndCancelsCleanly() {
        final AtomicLong nowMs = new AtomicLong(1_781_526_600_300L); // 300ms past second boundary -> delay 700ms
        final NvDateTextAndroidComponent comp = NvDateTextAndroidComponent.withLiveMillisClockForTest(nowMs::get);
        final TestResourceHost host = new TestResourceHost();
        final List<Integer> invalidated = new ArrayList<>();

        // Frame 1: two live TIMER nodes + one static DATE node.
        final TestScene s1 = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 120f, 24f)
                .node(3, 1, 0f, 28f, 120f, 24f)
                .node(4, 1, 0f, 56f, 120f, 24f);
        final PackedTable dt1 = s1.table(NvDateTextTables.DateText.KEY, NvDateTextTables.DateText.WORDS, false);
        dt1.set(2, NvDateTextTables.DateText.TARGET_EPOCH_S, 1_781_526_700L)
                .set(2, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.TIMER);
        dt1.set(3, NvDateTextTables.DateText.TARGET_EPOCH_S, 1_781_526_800L)
                .set(3, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.RELATIVE);
        dt1.set(4, NvDateTextTables.DateText.TARGET_EPOCH_S, 1_781_526_600L)
                .set(4, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.DATE);
        final var r1 = s1.reader();
        comp.prepareBatch(r1, r1.findTable(NvDateTextTables.DateText.KEY), host, 1f, true, invalidated::add);
        assertTrue(comp.isTickScheduledForTest());
        assertEquals(2, comp.liveNodeCountForTest());
        invalidated.clear();

        // Advance 699ms: must NOT fire before wall-second boundary.
        nowMs.addAndGet(699L);
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(699));
        assertTrue("tick must wait until wall-second boundary", invalidated.isEmpty());

        // Advance 1ms (total 700ms): fires once for BOTH live nodes (not static node 4) and reschedules.
        nowMs.addAndGet(1L);
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1));
        assertEquals(2, invalidated.size());
        assertTrue(invalidated.contains(s1.id(2)));
        assertTrue(invalidated.contains(s1.id(3)));
        assertFalse(invalidated.contains(s1.id(4)));
        assertTrue(comp.isTickScheduledForTest());

        // Frame 2: detach node 2 and switch node 3 to static DATE -> live count hits 0 and tick cancels!
        final TestScene s2 = new TestScene(8, 2L, 1)
                .node(2, 1, 0f, 0f, 120f, 24f)
                .node(3, 1, 0f, 28f, 120f, 24f)
                .node(4, 1, 0f, 56f, 120f, 24f);
        final PackedTable dt2 = s2.table(NvDateTextTables.DateText.KEY, NvDateTextTables.DateText.WORDS, false);
        dt2.set(3, NvDateTextTables.DateText.TARGET_EPOCH_S, 1_781_526_800L)
                .set(3, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.DATE);
        dt2.set(4, NvDateTextTables.DateText.TARGET_EPOCH_S, 1_781_526_600L)
                .set(4, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.DATE);
        dt2.detachedOwners(s2.id(2));
        dt2.dirtyOwners(s2.id(3));
        s2.setDirty(new int[0]);
        final var r2 = s2.reader();
        comp.prepareBatch(r2, r2.findTable(NvDateTextTables.DateText.KEY), host, 1f, false, invalidated::add);
        assertEquals(0, comp.liveNodeCountForTest());
        assertFalse("tick cancelled when live count reaches 0", comp.isTickScheduledForTest());

        invalidated.clear();
        nowMs.addAndGet(2000L);
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(2000));
        assertTrue("no ticks fire after cancellation", invalidated.isEmpty());

        // Re-activate live node and verify clear() cancels tick cleanly.
        comp.prepareBatch(r1, r1.findTable(NvDateTextTables.DateText.KEY), host, 1f, true, invalidated::add);
        assertTrue(comp.isTickScheduledForTest());
        comp.clear();
        assertFalse(comp.isTickScheduledForTest());
        assertEquals(0, comp.liveNodeCountForTest());
        invalidated.clear();
        nowMs.addAndGet(2000L);
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(2000));
        assertTrue(invalidated.isEmpty());
    }
}
