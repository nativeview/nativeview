package io.github.nativeview.modules.progress;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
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
import io.github.nativeview.modules.progress.generated.NvProgressTables;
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
public final class NvProgressAndroidComponentTest {
    private static int packRgba(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
    }

    private static Bitmap drawBitmap(View v, int w, int h) {
        v.measure(
                View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY));
        v.layout(0, 0, w, h);
        final Bitmap bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        v.draw(new Canvas(bmp));
        return bmp;
    }

    @Test
    public void paintsDeterminateCountsDownIndeterminateTimerIntervalAndTypographyDelta() {
        final Context context = RuntimeEnvironment.getApplication();
        final AtomicLong clock = new AtomicLong(1050L);
        final NvProgressAndroidComponent comp = new NvProgressAndroidComponent(clock::get);
        final NvAndroidComponentRegistry registry = new NvAndroidComponentRegistry().register(comp);
        final NvSceneRenderer renderer = new NvSceneRenderer(context, new FrameLayout(context), 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        final int teal = packRgba(20, 184, 166, 255);
        final int purple = packRgba(168, 85, 247, 255);
        final int orange = packRgba(249, 115, 22, 255);

        final TestScene s = new TestScene(16, 1L, 1)
                .node(2, 1, 0f, 0f, 100f, 12f) // determinate 50% with tint
                .node(3, 1, 0f, 20f, 100f, 12f) // countsDown 25% -> 75% filled
                .node(4, 1, 0f, 40f, 100f, 12f) // indeterminate centered capsule
                .node(5, 1, 0f, 60f, 100f, 12f); // timer interval [1000, 1100] with inherited typography color
        s.table(NvTables.Typography.KEY, NvTables.Typography.WORDS, false)
                .set(1, NvTables.Typography.COLOR, purple);
        final PackedTable p = s.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS, false);
        p.set(2, NvProgressTables.Progress.VALUE, 50f)
                .set(2, NvProgressTables.Progress.TOTAL, 100f)
                .set(2, NvProgressTables.Progress.TINT, teal);
        p.set(3, NvProgressTables.Progress.VALUE, 25f)
                .set(3, NvProgressTables.Progress.TOTAL, 100f)
                .set(3, NvProgressTables.Progress.COUNTS_DOWN, true)
                .set(3, NvProgressTables.Progress.TINT, teal);
        p.set(4, NvProgressTables.Progress.INDETERMINATE, true)
                .set(4, NvProgressTables.Progress.TINT, teal);
        p.set(5, NvProgressTables.Progress.TIMER_START_S, 1000L)
                .set(5, NvProgressTables.Progress.TIMER_END_S, 1100L);
        s.primary(2, 1).primary(3, 1).primary(4, 1).primary(5, 1);

        renderer.apply(s.reader(), host);
        assertFalse("deterministic clock never schedules 1Hz tick", comp.isTickScheduledForTest());

        final View v2 = renderer.viewOf(s.id(2));
        assertTrue(v2 instanceof NvAndroidPaintView);
        final Bitmap b2 = drawBitmap(v2, 100, 12);
        assertEquals(Color.argb(255, 20, 184, 166), b2.getPixel(25, 6));
        assertEquals(51, Color.alpha(b2.getPixel(75, 6)));

        final Bitmap b3 = drawBitmap(renderer.viewOf(s.id(3)), 100, 12);
        assertEquals(Color.argb(255, 20, 184, 166), b3.getPixel(65, 6));
        assertEquals(51, Color.alpha(b3.getPixel(90, 6)));

        final Bitmap b4 = drawBitmap(renderer.viewOf(s.id(4)), 100, 12);
        assertEquals(51, Color.alpha(b4.getPixel(10, 6)));
        assertEquals(Color.argb(255, 20, 184, 166), b4.getPixel(50, 6));
        assertEquals(51, Color.alpha(b4.getPixel(90, 6)));

        final View v5 = renderer.viewOf(s.id(5));
        final Bitmap b5Mid = drawBitmap(v5, 100, 12);
        assertEquals(Color.argb(255, 168, 85, 247), b5Mid.getPixel(25, 6));
        assertEquals(51, Color.alpha(b5Mid.getPixel(75, 6)));

        clock.set(1090L);
        final Bitmap b5Late = drawBitmap(v5, 100, 12);
        assertEquals(Color.argb(255, 168, 85, 247), b5Late.getPixel(75, 6));

        // Ancestor-only Typography delta updates inherited color of clean node 5.
        final TestScene s2 = new TestScene(16, 2L, 1).node(5, 1, 0f, 60f, 100f, 12f);
        s2.table(NvTables.Typography.KEY, NvTables.Typography.WORDS, false)
                .set(1, NvTables.Typography.COLOR, orange)
                .dirtyOwners(s2.id(1));
        s2.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS, false)
                .set(5, NvProgressTables.Progress.TIMER_START_S, 1000L)
                .set(5, NvProgressTables.Progress.TIMER_END_S, 1100L);
        s2.primary(5, 1);
        s2.setDirty(new int[0]);
        renderer.apply(s2.reader(), host);
        assertEquals(Color.argb(255, 249, 115, 22), drawBitmap(renderer.viewOf(s2.id(5)), 100, 12).getPixel(75, 6));
    }

    @Test
    public void liveClockSchedulesCoalescedBoundaryAligned1HzTickAndCancelsCleanly() {
        final AtomicLong nowMs = new AtomicLong(1_050_250L); // 750ms to next second boundary
        final NvProgressAndroidComponent comp = NvProgressAndroidComponent.withLiveMillisClockForTest(nowMs::get);
        final TestResourceHost host = new TestResourceHost();
        final List<Integer> invalidated = new ArrayList<>();

        // Frame 1: one live timer-interval bar (node 2) + one static determinate bar (node 3).
        final TestScene s1 = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 100f, 12f)
                .node(3, 1, 0f, 20f, 100f, 12f);
        final PackedTable p1 = s1.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS, false);
        p1.set(2, NvProgressTables.Progress.TIMER_START_S, 1000L)
                .set(2, NvProgressTables.Progress.TIMER_END_S, 1100L);
        p1.set(3, NvProgressTables.Progress.VALUE, 40f)
                .set(3, NvProgressTables.Progress.TOTAL, 100f);
        final var r1 = s1.reader();
        comp.prepareBatch(r1, r1.findTable(NvProgressTables.Progress.KEY), host, 1f, true, invalidated::add);
        assertTrue(comp.isTickScheduledForTest());
        assertEquals(1, comp.liveNodeCountForTest());
        invalidated.clear();

        nowMs.addAndGet(749L);
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(749));
        assertTrue(invalidated.isEmpty());

        nowMs.addAndGet(1L);
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1));
        assertEquals(List.of(s1.id(2)), invalidated);
        assertTrue(comp.isTickScheduledForTest());

        // Detach node 2 -> live count reaches 0 -> tick cancels cleanly.
        final TestScene s2 = new TestScene(8, 2L, 1)
                .node(2, 1, 0f, 0f, 100f, 12f)
                .node(3, 1, 0f, 20f, 100f, 12f);
        final PackedTable p2 = s2.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS, false);
        p2.set(3, NvProgressTables.Progress.VALUE, 40f)
                .set(3, NvProgressTables.Progress.TOTAL, 100f);
        p2.detachedOwners(s2.id(2));
        s2.setDirty(new int[0]);
        final var r2 = s2.reader();
        comp.prepareBatch(r2, r2.findTable(NvProgressTables.Progress.KEY), host, 1f, false, invalidated::add);
        assertEquals(0, comp.liveNodeCountForTest());
        assertFalse(comp.isTickScheduledForTest());

        invalidated.clear();
        nowMs.addAndGet(2000L);
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(2000));
        assertTrue(invalidated.isEmpty());

        // Re-activate and verify clear() cancels tick cleanly.
        comp.prepareBatch(r1, r1.findTable(NvProgressTables.Progress.KEY), host, 1f, true, invalidated::add);
        assertTrue(comp.isTickScheduledForTest());
        comp.clear();
        assertFalse(comp.isTickScheduledForTest());
        assertEquals(0, comp.liveNodeCountForTest());
    }
}
