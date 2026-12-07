package io.github.nativeview.modules.progress;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.os.Looper;
import android.view.View;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.ProgressBar;
import android.widget.TextView;
import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestResourceHost;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.progress.generated.NvProgressTables;
import java.time.Duration;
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

    @Test
    public void canvasPainterFallbackDrawsDeterminateAndIndeterminate() {
        final ProgressCanvasPainter painter = new ProgressCanvasPainter();
        final int teal = packRgba(20, 184, 166, 255);

        final Bitmap detBmp = Bitmap.createBitmap(100, 12, Bitmap.Config.ARGB_8888);
        assertTrue(painter.draw(new Canvas(detBmp), 100f, 12f, 1f, 0.5f, true, teal, teal));
        assertEquals(Color.argb(255, 20, 184, 166), detBmp.getPixel(25, 6));
        assertEquals(51, Color.alpha(detBmp.getPixel(75, 6)));

        final Bitmap indBmp = Bitmap.createBitmap(100, 12, Bitmap.Config.ARGB_8888);
        assertTrue(painter.draw(new Canvas(indBmp), 100f, 12f, 1f, Float.NaN, true, teal, teal));
        assertEquals(51, Color.alpha(indBmp.getPixel(10, 6)));
        assertEquals(Color.argb(255, 20, 184, 166), indBmp.getPixel(50, 6));
        assertEquals(51, Color.alpha(indBmp.getPixel(90, 6)));
    }

    @Test
    public void mountsRealHorizontalProgressBarForDeterminateCountsDownIndeterminateTimerAndTypographyDelta() {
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
                .node(4, 1, 0f, 40f, 100f, 12f) // indeterminate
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
        assertTrue("must mount real android.widget.ProgressBar", v2 instanceof ProgressBar);
        final ProgressBar b2 = (ProgressBar) v2;
        assertEquals(1000, b2.getMax());
        assertFalse(b2.isIndeterminate());
        assertEquals(500, b2.getProgress());
        assertNotNull(b2.getProgressTintList());
        assertEquals(Rgba.toArgb(teal), b2.getProgressTintList().getDefaultColor());

        final ProgressBar b3 = (ProgressBar) renderer.viewOf(s.id(3));
        assertFalse(b3.isIndeterminate());
        assertEquals(750, b3.getProgress());

        final ProgressBar b4 = (ProgressBar) renderer.viewOf(s.id(4));
        assertTrue(b4.isIndeterminate());
        assertNotNull(b4.getIndeterminateTintList());
        assertEquals(Rgba.toArgb(teal), b4.getIndeterminateTintList().getDefaultColor());

        final ProgressBar b5 = (ProgressBar) renderer.viewOf(s.id(5));
        assertFalse(b5.isIndeterminate());
        assertEquals(500, b5.getProgress());
        assertNotNull(b5.getProgressTintList());
        assertEquals(Rgba.toArgb(purple), b5.getProgressTintList().getDefaultColor());

        // Ancestor-only Typography delta updates inherited tint of clean node 5.
        clock.set(1090L);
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

        assertSame(b5, renderer.viewOf(s2.id(5)));
        assertEquals(900, b5.getProgress());
        assertEquals(Rgba.toArgb(orange), b5.getProgressTintList().getDefaultColor());
    }

    @Test
    public void liveClockAdvancesProgressBarAt1HzAndCancelsOnUnmountAndClear() {
        final Context context = RuntimeEnvironment.getApplication();
        final AtomicLong nowMs = new AtomicLong(1_050_250L); // 750ms to next second boundary
        final NvProgressAndroidComponent comp = NvProgressAndroidComponent.withLiveMillisClockForTest(nowMs::get);
        final NvAndroidComponentRegistry registry = new NvAndroidComponentRegistry().register(comp);
        final NvSceneRenderer renderer = new NvSceneRenderer(context, new FrameLayout(context), 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        // Frame 1: one live timer-interval bar (node 2) + one static determinate bar (node 3).
        final TestScene s1 = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 100f, 12f)
                .node(3, 1, 0f, 20f, 100f, 12f);
        final PackedTable p1 = s1.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS, false);
        p1.set(2, NvProgressTables.Progress.TIMER_START_S, 1000L)
                .set(2, NvProgressTables.Progress.TIMER_END_S, 1100L);
        p1.set(3, NvProgressTables.Progress.VALUE, 40f)
                .set(3, NvProgressTables.Progress.TOTAL, 100f);
        s1.primary(2, 0).primary(3, 0);
        renderer.apply(s1.reader(), host);

        final ProgressBar liveBar = (ProgressBar) renderer.viewOf(s1.id(2));
        final ProgressBar staticBar = (ProgressBar) renderer.viewOf(s1.id(3));
        assertEquals(500, liveBar.getProgress());
        assertEquals(400, staticBar.getProgress());
        assertTrue(comp.isTickScheduledForTest());
        assertEquals(1, comp.liveNodeCountForTest());

        nowMs.addAndGet(749L);
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(749));
        assertEquals(500, liveBar.getProgress());

        nowMs.addAndGet(1L);
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1));
        assertEquals("live ProgressBar advances at exact 1Hz boundary", 510, liveBar.getProgress());
        assertTrue(comp.isTickScheduledForTest());

        // Removing node 2 unmounts it -> live count reaches 0 -> tick cancels cleanly.
        final TestScene s2 = new TestScene(8, 2L, 1)
                .node(3, 1, 0f, 20f, 100f, 12f);
        final PackedTable p2 = s2.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS, false);
        p2.set(3, NvProgressTables.Progress.VALUE, 40f)
                .set(3, NvProgressTables.Progress.TOTAL, 100f);
        s2.primary(3, 0);
        s2.getRemoved().add(s1.id(2));
        s2.setDirty(new int[0]);
        renderer.apply(s2.reader(), host);
        assertEquals(0, comp.liveNodeCountForTest());
        assertFalse(comp.isTickScheduledForTest());

        // Re-mount on a new epoch and verify clear() cancels tick cleanly.
        final TestScene s3 = new TestScene(8, 1L, 2)
                .node(2, 1, 0f, 0f, 100f, 12f)
                .node(3, 1, 0f, 20f, 100f, 12f);
        final PackedTable p3 = s3.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS, false);
        p3.set(2, NvProgressTables.Progress.TIMER_START_S, 1000L)
                .set(2, NvProgressTables.Progress.TIMER_END_S, 1100L);
        p3.set(3, NvProgressTables.Progress.VALUE, 40f)
                .set(3, NvProgressTables.Progress.TOTAL, 100f);
        s3.primary(2, 0).primary(3, 0);
        renderer.apply(s3.reader(), host);
        assertTrue(comp.isTickScheduledForTest());
        comp.clear();
        assertFalse(comp.isTickScheduledForTest());
        assertEquals(0, comp.liveNodeCountForTest());
    }

    @Test
    public void liveClockStopsOnTimerCompletionAndWindowDetachAndClampsNegativeOpacity() {
        final Context context = RuntimeEnvironment.getApplication();
        final WindowManager wm = context.getSystemService(WindowManager.class);
        final FrameLayout hostRoot = new FrameLayout(context);
        wm.addView(hostRoot, new WindowManager.LayoutParams());

        final AtomicLong nowMs = new AtomicLong(1_099_500L); // 500ms before timerEndS=1100
        final NvProgressAndroidComponent comp = NvProgressAndroidComponent.withLiveMillisClockForTest(nowMs::get);
        final NvAndroidComponentRegistry registry = new NvAndroidComponentRegistry().register(comp);
        final NvSceneRenderer renderer = new NvSceneRenderer(context, hostRoot, 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        final TestScene s1 = new TestScene(8, 1L, 1).node(2, 1, 0f, 0f, 100f, 12f);
        s1.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS, false)
                .set(2, NvProgressTables.Progress.TIMER_START_S, 1000L)
                .set(2, NvProgressTables.Progress.TIMER_END_S, 1100L);
        s1.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false)
                .set(2, NvTables.Visual.OPACITY, -0.5f);
        s1.primary(2, 0);
        renderer.apply(s1.reader(), host);

        final ProgressBar bar = (ProgressBar) renderer.viewOf(s1.id(2));
        assertEquals("negative opacity clamped to 0", 0f, bar.getAlpha(), 0.001f);
        assertEquals(990, bar.getProgress());
        assertTrue(comp.isTickScheduledForTest());

        // Reaching timerEndS applies final 1000 progress and stops rescheduling.
        nowMs.set(1_100_000L);
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(500));
        assertEquals(1000, bar.getProgress());
        assertFalse("completed timer cancels scheduled ticks", comp.isTickScheduledForTest());
        assertEquals(0, comp.liveNodeCountForTest());

        // Re-start an active timer and detach hostRoot from Window -> immediately cancels tick!
        nowMs.set(1_050_500L);
        final TestScene s2 = new TestScene(8, 2L, 1).node(2, 1, 0f, 0f, 100f, 12f);
        s2.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS, false)
                .set(2, NvProgressTables.Progress.TIMER_START_S, 1000L)
                .set(2, NvProgressTables.Progress.TIMER_END_S, 1100L);
        s2.primary(2, 0);
        s2.setDirty(new int[] {2});
        renderer.apply(s2.reader(), host);
        assertTrue(comp.isTickScheduledForTest());
        assertEquals(1, comp.liveNodeCountForTest());

        wm.removeViewImmediate(hostRoot);
        assertFalse("onViewDetachedFromWindow immediately cancels tick", comp.isTickScheduledForTest());
        assertEquals(0, comp.liveNodeCountForTest());
    }

    @Test
    public void defersToChildHostingFrameLayoutWhenVisualChildrenExistAndResyncsOnDisplayNone() {
        final Context context = RuntimeEnvironment.getApplication();
        final NvAndroidComponentRegistry registry =
                new NvAndroidComponentRegistry().register(NvProgressAndroidComponent.withFixedNow(1050L));
        final NvSceneRenderer renderer = new NvSceneRenderer(context, new FrameLayout(context), 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        final TestScene s1 = new TestScene(12, 1L, 1)
                .node(2, 1, 0f, 0f, 140f, 24f)
                .node(3, 2, 0f, 0f, 100f, 20f);
        s1.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS, false)
                .set(2, NvProgressTables.Progress.VALUE, 50f)
                .set(2, NvProgressTables.Progress.TOTAL, 100f);
        s1.table(NvTables.Text.KEY, NvTables.Text.WORDS, false)
                .set(3, NvTables.Text.TEXT, "50%");
        s1.primary(2, 0);
        renderer.apply(s1.reader(), host);

        final View container = renderer.viewOf(s1.id(2));
        assertTrue("visual child switches parent to FrameLayout", container instanceof FrameLayout);
        final FrameLayout frame = (FrameLayout) container;
        assertEquals(1, frame.getChildCount());
        assertEquals("50%", ((TextView) frame.getChildAt(0)).getText().toString());

        // Hiding child via display:none delta switches parent back to native ProgressBar.
        final TestScene s2 = new TestScene(12, 2L, 1)
                .node(2, 1, 0f, 0f, 140f, 24f)
                .node(3, 2, 0f, 0f, 100f, 20f)
                .boxKind(3, NvRuntimeAbi.BOX_KIND_NONE);
        s2.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS, false)
                .set(2, NvProgressTables.Progress.VALUE, 50f)
                .set(2, NvProgressTables.Progress.TOTAL, 100f);
        s2.primary(2, 0);
        s2.setDirty(new int[] {3});
        renderer.apply(s2.reader(), host);

        final View rebuilt = renderer.viewOf(s2.id(2));
        assertTrue("hiding child switches parent back to ProgressBar", rebuilt instanceof ProgressBar);
        assertEquals(500, ((ProgressBar) rebuilt).getProgress());
    }
}
