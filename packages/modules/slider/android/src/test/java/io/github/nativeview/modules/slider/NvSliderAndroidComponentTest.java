package io.github.nativeview.modules.slider;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.content.pm.ApplicationInfo;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.MotionEvent;
import android.view.View;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.FrameLayout;
import android.widget.SeekBar;
import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.EventRingReader;
import io.github.nativeview.host.EventRingWriter;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.slider.generated.NvSliderTables;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowSeekBar;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
public final class NvSliderAndroidComponentTest {
    private static final class SliderEv {
        final Key64 tableKey;
        final int eventId;
        final int nodeId;
        final float value;

        SliderEv(Key64 tableKey, int eventId, int nodeId, float value) {
            this.tableKey = tableKey;
            this.eventId = eventId;
            this.nodeId = nodeId;
            this.value = value;
        }
    }

    private static final class RecordingHost implements FrameHost {
        final List<SliderEv> events = new ArrayList<>();

        @Override
        public int send(EventWriter write) {
            final EventRingWriter w = new EventRingWriter(ByteBuffer.allocate(1024), 1);
            write.write(w);
            final byte[] raw = new byte[w.length()];
            System.arraycopy(w.buffer().array(), 0, raw, 0, raw.length);
            final EventRingReader r = new EventRingReader().attach(raw);
            for (int i = 0; i < r.count(); i++) {
                events.add(new SliderEv(
                        r.table(i),
                        r.event(i),
                        r.node(i),
                        r.payloadF32(i, 0)));
            }
            return 0;
        }

        @Override
        public boolean dispatchesSynchronously() {
            return true;
        }

        @Override
        public int scrollBy(int nodeId, float dx, float dy) {
            return 0;
        }

        @Override
        public long pressHit(float x, float y) {
            return 0L;
        }

        @Override
        public ByteBuffer resource(int id) {
            return null;
        }

        @Override
        public Key64 resourceKind() {
            return Key64.ZERO;
        }
    }

    private static int packRgba(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
    }

    private static NvSceneRenderer renderer(Context ctx) {
        final NvAndroidComponentRegistry reg = new NvAndroidComponentRegistry()
                .register(new NvSliderAndroidComponent());
        return new NvSceneRenderer(ctx, new FrameLayout(ctx), 1f, reg);
    }

    @Test
    public void mountsSeekBarDispatchesQuantizedChangeAndCommitAndGuardsProgrammaticSync() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(ctx);
        final int blue = packRgba(37, 99, 235, 255);
        final int track = packRgba(203, 213, 225, 255);

        final TestScene s = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 160f, 28f)
                .node(3, 1, 0f, 40f, 28f, 160f);
        final PackedTable tbl = s.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS, false);
        tbl.set(2, NvSliderTables.Slider.VALUE, 25f)
                .set(2, NvSliderTables.Slider.MIN, 0f)
                .set(2, NvSliderTables.Slider.MAX, 100f)
                .set(2, NvSliderTables.Slider.STEP, 5f)
                .set(2, NvSliderTables.Slider.LABEL, "Volume")
                .set(2, NvSliderTables.Slider.TINT, blue);
        tbl.set(3, NvSliderTables.Slider.VALUE, 50f)
                .set(3, NvSliderTables.Slider.MIN, 0f)
                .set(3, NvSliderTables.Slider.MAX, 100f)
                .set(3, NvSliderTables.Slider.VERTICAL, true);
        s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false)
                .set(2, NvTables.Visual.BACKGROUND, track);
        s.primary(2, 0).primary(3, 0);

        r.apply(s.reader(), host);

        final SeekBar sb = (SeekBar) r.viewOf(s.id(2));
        final SliderHostView vertHost = (SliderHostView) r.viewOf(s.id(3));
        final SeekBar vertSb = vertHost.seekBar();
        assertEquals(SliderModel.PROGRESS_MAX, sb.getMax());
        assertEquals(2500, sb.getProgress());
        assertEquals(500, sb.getKeyProgressIncrement());
        assertEquals("Volume", sb.getContentDescription());
        assertEquals(Rgba.toArgb(blue), sb.getProgressTintList().getDefaultColor());
        assertEquals(Rgba.toArgb(blue), sb.getThumbTintList().getDefaultColor());
        assertEquals(Rgba.toArgb(track), sb.getProgressBackgroundTintList().getDefaultColor());
        assertEquals(0f, sb.getRotation(), 0.001f);
        assertEquals(5000, vertSb.getProgress());
        assertEquals(1000, vertSb.getKeyProgressIncrement());
        assertTrue("programmatic sync fires 0 events", host.events.isEmpty());

        final ShadowSeekBar shadow = Shadows.shadowOf(sb);
        final SeekBar.OnSeekBarChangeListener listener = shadow.getOnSeekBarChangeListener();
        assertNotNull(listener);

        listener.onProgressChanged(sb, 6200, false);
        assertTrue(host.events.isEmpty());

        listener.onStartTrackingTouch(sb);
        sb.setProgress(6300);
        listener.onProgressChanged(sb, 6300, true);
        listener.onStopTrackingTouch(sb);

        assertEquals("controlled slider snaps back when sync does not advance", 2500, sb.getProgress());
        assertEquals(2, host.events.size());
        assertEquals(NvSliderTables.Slider.KEY, host.events.get(0).tableKey);
        assertEquals(NvSliderTables.Slider.Event.CHANGE, host.events.get(0).eventId);
        assertEquals(s.id(2), host.events.get(0).nodeId);
        assertEquals(65f, host.events.get(0).value, 0.001f);

        assertEquals(NvSliderTables.Slider.KEY, host.events.get(1).tableKey);
        assertEquals(NvSliderTables.Slider.Event.COMMIT, host.events.get(1).eventId);
        assertEquals(s.id(2), host.events.get(1).nodeId);
        assertEquals(65f, host.events.get(1).value, 0.001f);

        // Keyboard / TalkBack step (fromUser without onStartTrackingTouch) emits CHANGE + COMMIT
        // and snaps SeekBar back to controlled progress.
        host.events.clear();
        listener.onProgressChanged(sb, 7100, true);
        assertEquals(2500, sb.getProgress());
        assertEquals(2, host.events.size());
        assertEquals(NvSliderTables.Slider.Event.CHANGE, host.events.get(0).eventId);
        assertEquals(70f, host.events.get(0).value, 0.001f);
        assertEquals(NvSliderTables.Slider.Event.COMMIT, host.events.get(1).eventId);
        assertEquals(70f, host.events.get(1).value, 0.001f);
    }

    @Test
    public void disabledAncestorDisabledFallbackLabelAndNegativeOpacity() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(ctx);

        final TestScene s = new TestScene(10, 1L, 1)
                .node(2, 1, 0f, 0f, 160f, 28f)
                .node(3, 1, 0f, 36f, 180f, 40f)
                .node(4, 3, 4f, 40f, 160f, 28f)
                .node(5, 1, 0f, 84f, 160f, 28f);
        final PackedTable tbl = s.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS, false);
        tbl.set(2, NvSliderTables.Slider.VALUE, 30f)
                .set(2, NvSliderTables.Slider.MAX, 100f)
                .set(2, NvSliderTables.Slider.DISABLED, true)
                .set(2, NvSliderTables.Slider.LABEL, "Fallback");
        tbl.set(4, NvSliderTables.Slider.VALUE, 40f)
                .set(4, NvSliderTables.Slider.MAX, 100f);
        tbl.set(5, NvSliderTables.Slider.VALUE, 50f)
                .set(5, NvSliderTables.Slider.MAX, 100f)
                .set(5, NvSliderTables.Slider.LABEL, "ClearMe");
        s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS, false)
                .set(2, NvTables.Accessibility.LABEL, "Explicit A11y");
        s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS, false)
                .set(3, NvTables.Interaction.DISABLED, true);
        s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false)
                .set(5, NvTables.Visual.OPACITY, -0.25f);
        s.primary(2, 0).primary(4, 0).primary(5, 0);

        r.apply(s.reader(), host);

        final SeekBar sbDisabled = (SeekBar) r.viewOf(s.id(2));
        final SeekBar sbInherited = (SeekBar) r.viewOf(s.id(4));
        final SeekBar sbNeg = (SeekBar) r.viewOf(s.id(5));

        assertFalse(sbDisabled.isEnabled());
        assertEquals(SliderModel.DISABLED_OPACITY, sbDisabled.getAlpha(), 0.001f);
        assertEquals("Explicit A11y", sbDisabled.getContentDescription());

        final SeekBar.OnSeekBarChangeListener disabledListener =
                Shadows.shadowOf(sbDisabled).getOnSeekBarChangeListener();
        disabledListener.onProgressChanged(sbDisabled, 8000, true);
        disabledListener.onStopTrackingTouch(sbDisabled);
        assertEquals(3000, sbDisabled.getProgress());
        assertTrue(host.events.isEmpty());

        assertFalse(sbInherited.isEnabled());
        assertEquals(SliderModel.DISABLED_OPACITY, sbInherited.getAlpha(), 0.001f);

        assertEquals(0f, sbNeg.getAlpha(), 0.001f);
        assertEquals("ClearMe", sbNeg.getContentDescription());

        final TestScene s2 = new TestScene(10, 2L, 1)
                .node(5, 1, 0f, 84f, 160f, 28f);
        s2.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS, false)
                .set(5, NvSliderTables.Slider.VALUE, 50f)
                .set(5, NvSliderTables.Slider.MAX, 100f)
                .set(5, NvSliderTables.Slider.LABEL, "");
        s2.primary(5, 0);
        r.apply(s2.reader(), host);
        assertNull(sbNeg.getContentDescription());
    }

    @Test
    public void verticalHostMeasuresSwappedHandlesFullSpanTouchAndSwitchesBackToHorizontal() {
        final Context ctx = RuntimeEnvironment.getApplication();
        ctx.getApplicationInfo().flags |= ApplicationInfo.FLAG_SUPPORTS_RTL;
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(ctx);

        final TestScene s = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 28f, 160f)
                .layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL);
        s.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS, false)
                .set(2, NvSliderTables.Slider.VALUE, 50f)
                .set(2, NvSliderTables.Slider.MIN, 0f)
                .set(2, NvSliderTables.Slider.MAX, 100f)
                .set(2, NvSliderTables.Slider.VERTICAL, true);
        s.primary(2, 0);
        r.apply(s.reader(), host);

        final SliderHostView vertHost = (SliderHostView) r.viewOf(s.id(2));
        final SeekBar inner = vertHost.seekBar();
        vertHost.measure(
                View.MeasureSpec.makeMeasureSpec(28, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY));
        vertHost.layout(0, 0, 28, 160);

        assertEquals(160, inner.getMeasuredWidth());
        assertEquals(28, inner.getMeasuredHeight());
        assertEquals(160, inner.getWidth());
        assertEquals(28, inner.getHeight());
        assertEquals(-90f, inner.getRotation(), 0.001f);
        assertEquals(80f, inner.getPivotX(), 0.001f);
        assertEquals(14f, inner.getPivotY(), 0.001f);
        assertEquals(
                "vertical slider forces LTR even under RTL scene fact",
                View.LAYOUT_DIRECTION_LTR,
                inner.getLayoutDirection());

        // Real MotionEvent near top (y = 16 -> ~90%) and bottom (y = 144 -> ~10%) of 160px track.
        final long t0 = SystemClock.uptimeMillis();
        final MotionEvent downTop = MotionEvent.obtain(t0, t0, MotionEvent.ACTION_DOWN, 14f, 16f, 0);
        final MotionEvent upTop = MotionEvent.obtain(t0, t0 + 10, MotionEvent.ACTION_UP, 14f, 16f, 0);
        vertHost.dispatchTouchEvent(downTop);
        vertHost.dispatchTouchEvent(upTop);
        downTop.recycle();
        upTop.recycle();

        assertTrue("top touch dispatched CHANGE", host.events.stream()
                .anyMatch(e -> e.eventId == NvSliderTables.Slider.Event.CHANGE));
        assertTrue("top touch dispatched COMMIT", host.events.stream()
                .anyMatch(e -> e.eventId == NvSliderTables.Slider.Event.COMMIT));
        final float topCommit = host.events.get(host.events.size() - 1).value;
        assertTrue("top touch maps near max (" + topCommit + ")", topCommit >= 75f);

        host.events.clear();
        final long t1 = t0 + 50;
        final MotionEvent downBot = MotionEvent.obtain(t1, t1, MotionEvent.ACTION_DOWN, 14f, 144f, 0);
        final MotionEvent upBot = MotionEvent.obtain(t1, t1 + 10, MotionEvent.ACTION_UP, 14f, 144f, 0);
        vertHost.dispatchTouchEvent(downBot);
        vertHost.dispatchTouchEvent(upBot);
        downBot.recycle();
        upBot.recycle();

        final float botCommit = host.events.get(host.events.size() - 1).value;
        assertTrue("bottom touch maps near min (" + botCommit + ")", botCommit <= 25f);

        // Toggle vertical: true -> false switches back to direct horizontal SeekBar with RTL honored.
        final TestScene sHoriz = new TestScene(8, 2L, 1)
                .node(2, 1, 0f, 0f, 160f, 28f)
                .layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL);
        sHoriz.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS, false)
                .set(2, NvSliderTables.Slider.VALUE, 50f)
                .set(2, NvSliderTables.Slider.MIN, 0f)
                .set(2, NvSliderTables.Slider.MAX, 100f)
                .set(2, NvSliderTables.Slider.VERTICAL, false);
        sHoriz.primary(2, 0);
        r.apply(sHoriz.reader(), host);

        final SeekBar horizSb = (SeekBar) r.viewOf(sHoriz.id(2));
        horizSb.measure(
                View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(28, View.MeasureSpec.EXACTLY));
        horizSb.layout(0, 0, 160, 28);
        assertEquals(0f, horizSb.getRotation(), 0.001f);
        assertEquals(View.LAYOUT_DIRECTION_RTL, horizSb.getLayoutDirection());
    }

    @Test
    public void degenerateRangesDisableInteractionAndQuantizeMatchesRustHalfAwayFromZero() {
        // Near-max non-dividing step snap + half-away-from-zero tie breaking.
        assertEquals(10f, SliderModel.quantize(9.6f, 0f, 10f, 3f), 0.001f);
        assertEquals(10f, SliderModel.quantize(9.99f, 0f, 10f, 3f), 0.001f);
        assertEquals(9f, SliderModel.quantize(9.4f, 0f, 10f, 3f), 0.001f);
        assertEquals(1f, SliderModel.quantize(0.5f, 0f, 10f, 1f), 0.001f);
        assertEquals(2f, SliderModel.quantize(1.5f, 0f, 10f, 1f), 0.001f);
        assertEquals(3f, SliderModel.quantize(2.5f, 0f, 10f, 1f), 0.001f);
        assertEquals(500, SliderModel.keyProgressIncrement(0f, 100f, 5f));
        assertEquals(1000, SliderModel.keyProgressIncrement(0f, 100f, 0f));
        assertEquals(1, SliderModel.keyProgressIncrement(5f, 5f, 1f));

        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(ctx);

        final TestScene s = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 160f, 28f)
                .node(3, 1, 0f, 36f, 160f, 28f);
        final PackedTable tbl = s.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS, false);
        tbl.set(2, NvSliderTables.Slider.VALUE, 5f)
                .set(2, NvSliderTables.Slider.MIN, 5f)
                .set(2, NvSliderTables.Slider.MAX, 5f);
        tbl.set(3, NvSliderTables.Slider.VALUE, 5f)
                .set(3, NvSliderTables.Slider.MIN, Float.NaN)
                .set(3, NvSliderTables.Slider.MAX, Float.NaN);
        s.primary(2, 0).primary(3, 0);
        r.apply(s.reader(), host);

        final SeekBar eqSb = (SeekBar) r.viewOf(s.id(2));
        final SeekBar nanSb = (SeekBar) r.viewOf(s.id(3));
        assertFalse(eqSb.isEnabled());
        assertFalse(nanSb.isEnabled());
        final SeekBar.OnSeekBarChangeListener eqL = Shadows.shadowOf(eqSb).getOnSeekBarChangeListener();
        eqL.onProgressChanged(eqSb, 5000, true);
        eqL.onStopTrackingTouch(eqSb);
        assertTrue(host.events.isEmpty());
    }

    @Test
    public void defersToFrameLayoutOnVisualChildrenAndMathEdgeCases() {
        assertEquals(25f, SliderModel.quantize(23f, 0f, 100f, 5f), 0.001f);
        assertEquals(10f, SliderModel.quantize(10f, 0f, 10f, 3f), 0.001f);
        assertEquals(25f, SliderModel.quantize(23f, 100f, 0f, 5f), 0.001f);
        assertEquals(10f, SliderModel.quantize(Float.NaN, 10f, 50f, 5f), 0.001f);
        assertEquals(0.5f, SliderModel.fraction(50f, 0f, 100f), 1e-5f);
        assertEquals(0.5f, SliderModel.fraction(0f, -Float.MAX_VALUE, Float.MAX_VALUE), 1e-4f);

        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(ctx);

        final TestScene s1 = new TestScene(10, 1L, 1)
                .node(2, 1, 0f, 0f, 160f, 28f)
                .node(3, 2, 0f, 0f, 10f, 10f)
                .boxKind(3, NvRuntimeAbi.BOX_KIND_NONE);
        s1.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS, false)
                .set(2, NvSliderTables.Slider.VALUE, 20f)
                .set(2, NvSliderTables.Slider.MAX, 100f);
        s1.primary(2, 0);
        r.apply(s1.reader(), host);
        assertTrue(r.viewOf(s1.id(2)) instanceof SeekBar);

        final TestScene s2 = new TestScene(10, 2L, 1)
                .node(2, 1, 0f, 0f, 160f, 28f)
                .node(4, 2, 0f, 0f, 40f, 20f);
        s2.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS, false)
                .set(2, NvSliderTables.Slider.VALUE, 20f)
                .set(2, NvSliderTables.Slider.MAX, 100f);
        s2.table(NvTables.Text.KEY, NvTables.Text.WORDS, false)
                .set(4, NvTables.Text.TEXT, "CustomSlider");
        s2.primary(2, 0);
        r.apply(s2.reader(), host);
        assertTrue(r.viewOf(s2.id(2)) instanceof FrameLayout);
    }

    @Test
    public void fluidMathHelpersMatchRustSemantics() {
        assertEquals(0f, SliderModel.rubberBandStretch(0f, 17f), 1e-6f);
        assertEquals(0f, SliderModel.rubberBandStretch(Float.NaN, 17f), 1e-6f);
        assertEquals(0f, SliderModel.rubberBandStretch(10f, 0f), 1e-6f);
        final float pos = SliderModel.rubberBandStretch(20f, 17f);
        final float neg = SliderModel.rubberBandStretch(-20f, 17f);
        assertTrue("positive stretch in (0, 17)", pos > 0f && pos < 17f);
        assertEquals("symmetric stretch", 0f, pos + neg, 1e-5f);
        assertTrue("asymptotic bound", SliderModel.rubberBandStretch(10_000f, 17f) < 17f);

        assertEquals(7f, SliderModel.fluidTrackThickness(7f, 14f, 0f, 0f), 1e-5f);
        assertEquals(14f, SliderModel.fluidTrackThickness(7f, 14f, 1f, 0f), 1e-5f);
        assertTrue(
                "stretch thins cross-axis thickness",
                SliderModel.fluidTrackThickness(7f, 14f, 1f, 1f) < 14f);

        assertNull(SliderModel.neutralFraction(false, 0f, -1f, 1f));
        assertEquals(0.5f, SliderModel.neutralFraction(true, 0f, -1f, 1f), 1e-5f);
        final float[] spanBelow = SliderModel.fillSpan(0.25f, 0.5f);
        assertEquals(0.25f, spanBelow[0], 1e-5f);
        assertEquals(0.5f, spanBelow[1], 1e-5f);
        final float[] spanAbove = SliderModel.fillSpan(0.75f, 0.5f);
        assertEquals(0.5f, spanAbove[0], 1e-5f);
        assertEquals(0.75f, spanAbove[1], 1e-5f);
        final float[] spanNoNeutral = SliderModel.fillSpan(0.75f, null);
        assertEquals(0f, spanNoNeutral[0], 1e-5f);
        assertEquals(0.75f, spanNoNeutral[1], 1e-5f);

        assertEquals(0f, SliderModel.tickFraction(0, 5), 1e-6f);
        assertEquals(0.5f, SliderModel.tickFraction(2, 5), 1e-6f);
        assertEquals(1f, SliderModel.tickFraction(4, 5), 1e-6f);
        assertEquals(25f, SliderModel.quantizeTicks(37f, 0f, 100f, 1f, 5, true), 1e-5f);
        assertEquals(50f, SliderModel.quantizeTicks(38f, 0f, 100f, 1f, 5, true), 1e-5f);
        assertEquals(35f, SliderModel.quantizeTicks(37f, 0f, 100f, 5f, 5, false), 1e-5f);
    }

    @Test
    public void fluidSliderDispatchesStretchTicksNeutralDrawAndTalkBackSemantics() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(ctx);

        final TestScene s = new TestScene(12, 1L, 1)
                .node(2, 1, 0f, 0f, 160f, 28f)
                .node(3, 1, 0f, 40f, 28f, 160f)
                .node(4, 1, 0f, 210f, 160f, 28f)
                .layoutDirection(4, NvRuntimeAbi.LAYOUT_DIR_RTL);
        final PackedTable tbl = s.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS, false);
        tbl.set(2, NvSliderTables.Slider.VALUE, 50f)
                .set(2, NvSliderTables.Slider.MIN, 0f)
                .set(2, NvSliderTables.Slider.MAX, 100f)
                .set(2, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID)
                .set(2, NvSliderTables.Slider.NEUTRAL_VALUE, 50f)
                .set(2, NvSliderTables.Slider.TICK_COUNT, 5)
                .set(2, NvSliderTables.Slider.SNAP_TO_TICKS, true)
                .set(2, NvSliderTables.Slider.LABEL, "Balance");
        tbl.set(3, NvSliderTables.Slider.VALUE, 25f)
                .set(3, NvSliderTables.Slider.MIN, 0f)
                .set(3, NvSliderTables.Slider.MAX, 100f)
                .set(3, NvSliderTables.Slider.VERTICAL, true)
                .set(3, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID);
        tbl.set(4, NvSliderTables.Slider.VALUE, 20f)
                .set(4, NvSliderTables.Slider.MIN, 0f)
                .set(4, NvSliderTables.Slider.MAX, 100f)
                .set(4, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID);
        s.primary(2, 0).primary(3, 0).primary(4, 0);

        r.apply(s.reader(), host);

        final FluidSliderView horiz = (FluidSliderView) r.viewOf(s.id(2));
        final FluidSliderView vert = (FluidSliderView) r.viewOf(s.id(3));
        final FluidSliderView rtl = (FluidSliderView) r.viewOf(s.id(4));
        assertEquals("Balance", horiz.getContentDescription());
        assertEquals(5, horiz.tickCount());
        assertTrue(horiz.hasNeutralValue());
        assertEquals(50f, horiz.neutralValue(), 1e-5f);
        assertTrue(vert.isVertical());
        assertTrue(rtl.isRtl());

        horiz.measure(
                View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(28, View.MeasureSpec.EXACTLY));
        horiz.layout(0, 0, 160, 28);
        vert.measure(
                View.MeasureSpec.makeMeasureSpec(28, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY));
        vert.layout(0, 0, 28, 160);
        rtl.measure(
                View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(28, View.MeasureSpec.EXACTLY));
        rtl.layout(0, 0, 160, 28);

        // Drag past max edge (+30px overscroll) -> snapped value 100 + positive STRETCH, release -> STRETCH(0f) + COMMIT.
        final long t0 = SystemClock.uptimeMillis();
        final MotionEvent down = MotionEvent.obtain(t0, t0, MotionEvent.ACTION_DOWN, 60f, 14f, 0);
        final MotionEvent moveOver = MotionEvent.obtain(t0, t0 + 10, MotionEvent.ACTION_MOVE, 190f, 14f, 0);
        final MotionEvent up = MotionEvent.obtain(t0, t0 + 20, MotionEvent.ACTION_UP, 190f, 14f, 0);
        horiz.onTouchEvent(down);
        // 60/160 = 37.5 -> snaps to tick 50 or 25 (37.5% * 4 = 1.5 -> 2 -> 50f).
        assertEquals(50f, horiz.displayValue(), 1e-4f);
        horiz.onTouchEvent(moveOver);
        assertTrue("overscroll past max sets positive stretch", horiz.stretchDp() > 0f);
        // Exercise draw while stretched + ticks + neutral fill.
        final Bitmap bmp = Bitmap.createBitmap(160, 28, Bitmap.Config.ARGB_8888);
        horiz.draw(new Canvas(bmp));
        horiz.onTouchEvent(up);
        assertEquals(0f, horiz.stretchDp(), 1e-5f);
        down.recycle();
        moveOver.recycle();
        up.recycle();

        final List<SliderEv> stretchEvents = new ArrayList<>();
        for (SliderEv ev : host.events) {
            if (ev.nodeId == s.id(2) && ev.eventId == NvSliderTables.Slider.Event.STRETCH) {
                stretchEvents.add(ev);
            }
        }
        assertTrue("expected >= 2 STRETCH events (overscroll + settle)", stretchEvents.size() >= 2);
        assertTrue("overscroll STRETCH > 0", stretchEvents.get(0).value > 0f);
        assertEquals("release STRETCH == 0", 0f, stretchEvents.get(stretchEvents.size() - 1).value, 1e-5f);

        // Drag past min edge and cancel -> negative STRETCH then 0f on ACTION_CANCEL, no COMMIT.
        host.events.clear();
        final long t1 = t0 + 100;
        final MotionEvent down2 = MotionEvent.obtain(t1, t1, MotionEvent.ACTION_DOWN, 20f, 14f, 0);
        final MotionEvent moveUnder = MotionEvent.obtain(t1, t1 + 10, MotionEvent.ACTION_MOVE, -30f, 14f, 0);
        final MotionEvent cancel = MotionEvent.obtain(t1, t1 + 20, MotionEvent.ACTION_CANCEL, -30f, 14f, 0);
        horiz.onTouchEvent(down2);
        horiz.onTouchEvent(moveUnder);
        assertTrue("overscroll past min sets negative stretch", horiz.stretchDp() < 0f);
        horiz.onTouchEvent(cancel);
        assertEquals(0f, horiz.stretchDp(), 1e-5f);
        down2.recycle();
        moveUnder.recycle();
        cancel.recycle();

        assertTrue(
                "negative STRETCH dispatched",
                host.events.stream().anyMatch(e -> e.eventId == NvSliderTables.Slider.Event.STRETCH && e.value < 0f));
        assertEquals(
                "last STRETCH on cancel is 0f",
                0f,
                host.events.stream()
                        .filter(e -> e.eventId == NvSliderTables.Slider.Event.STRETCH)
                        .reduce((a, b) -> b)
                        .get()
                        .value,
                1e-5f);
        assertFalse(
                "ACTION_CANCEL emits no COMMIT",
                host.events.stream().anyMatch(e -> e.eventId == NvSliderTables.Slider.Event.COMMIT));

        // Vertical overscroll past top (y = -25 -> positive stretch) & draw.
        host.events.clear();
        final MotionEvent vDown = MotionEvent.obtain(t1, t1, MotionEvent.ACTION_DOWN, 14f, 80f, 0);
        final MotionEvent vMove = MotionEvent.obtain(t1, t1 + 10, MotionEvent.ACTION_MOVE, 14f, -25f, 0);
        final MotionEvent vUp = MotionEvent.obtain(t1, t1 + 20, MotionEvent.ACTION_UP, 14f, -25f, 0);
        vert.onTouchEvent(vDown);
        vert.onTouchEvent(vMove);
        vert.draw(new Canvas(Bitmap.createBitmap(28, 160, Bitmap.Config.ARGB_8888)));
        vert.onTouchEvent(vUp);
        vDown.recycle();
        vMove.recycle();
        vUp.recycle();
        assertTrue(
                "vertical top overscroll emits positive STRETCH",
                host.events.stream()
                        .anyMatch(e -> e.nodeId == s.id(3)
                                && e.eventId == NvSliderTables.Slider.Event.STRETCH
                                && e.value > 0f));

        // RTL overscroll past left edge (x = -25 -> positive stretch toward max) & draw.
        host.events.clear();
        final MotionEvent rDown = MotionEvent.obtain(t1, t1, MotionEvent.ACTION_DOWN, 80f, 14f, 0);
        final MotionEvent rMove = MotionEvent.obtain(t1, t1 + 10, MotionEvent.ACTION_MOVE, -25f, 14f, 0);
        final MotionEvent rUp = MotionEvent.obtain(t1, t1 + 20, MotionEvent.ACTION_UP, -25f, 14f, 0);
        rtl.onTouchEvent(rDown);
        rtl.onTouchEvent(rMove);
        rtl.draw(new Canvas(Bitmap.createBitmap(160, 28, Bitmap.Config.ARGB_8888)));
        rtl.onTouchEvent(rUp);
        rDown.recycle();
        rMove.recycle();
        rUp.recycle();
        assertTrue(
                "RTL left overscroll emits positive STRETCH",
                host.events.stream()
                        .anyMatch(e -> e.nodeId == s.id(4)
                                && e.eventId == NvSliderTables.Slider.Event.STRETCH
                                && e.value > 0f));

        // TalkBack RangeInfo + ACTION_SCROLL_FORWARD + ACTION_SET_PROGRESS.
        final AccessibilityNodeInfo info = new AccessibilityNodeInfo();
        horiz.onInitializeAccessibilityNodeInfo(info);
        assertNotNull(info.getRangeInfo());
        assertEquals(0f, info.getRangeInfo().getMin(), 1e-4f);
        assertEquals(100f, info.getRangeInfo().getMax(), 1e-4f);
        assertEquals(50f, info.getRangeInfo().getCurrent(), 1e-4f);

        host.events.clear();
        assertTrue(horiz.performAccessibilityAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD, null));
        assertTrue(
                "scroll forward snaps to next tick 75",
                host.events.stream().anyMatch(e -> e.eventId == NvSliderTables.Slider.Event.COMMIT && e.value == 75f));

        host.events.clear();
        final Bundle args = new Bundle();
        args.putFloat(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE, 12f);
        assertTrue(horiz.performAccessibilityAction(
                AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS.getId(), args));
        assertTrue(
                "setProgress snaps 12 -> tick 0",
                host.events.stream().anyMatch(e -> e.eventId == NvSliderTables.Slider.Event.COMMIT && e.value == 0f));
    }
}
