package io.github.nativeview.modules.slider;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.os.SystemClock;
import android.view.MotionEvent;
import android.view.View;
import android.widget.FrameLayout;
import io.github.nativeview.android.ControlAppearance;
import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.EventRingReader;
import io.github.nativeview.host.EventRingWriter;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.slider.generated.NvSliderPolicy;
import io.github.nativeview.modules.slider.generated.NvSliderTables;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
public final class FluidSliderRegressionsTest {
    private static final class SliderEv {
        final int eventId;
        final int nodeId;
        final float value;

        SliderEv(int eventId, int nodeId, float value) {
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
                events.add(new SliderEv(r.event(i), r.node(i), r.payloadF32(i, 0)));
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

    private static NvSceneRenderer renderer(Context ctx) {
        final NvAndroidComponentRegistry reg = new NvAndroidComponentRegistry()
                .register(new NvSliderAndroidComponent());
        return new NvSceneRenderer(ctx, new FrameLayout(ctx), 1f, reg);
    }

    @Test
    public void tinyBoxAndMaxU16TicksDrawSafelyAndQuantizeExactly() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(ctx);

        final TestScene s = new TestScene(8, 1L, 1).node(2, 1, 0f, 0f, 1f, 1f);
        final PackedTable tbl = s.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS, false);
        tbl.set(2, NvSliderTables.Slider.VALUE, 50f)
                .set(2, NvSliderTables.Slider.MIN, 0f)
                .set(2, NvSliderTables.Slider.MAX, 65534f)
                .set(2, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID)
                .set(2, NvSliderTables.Slider.TICK_COUNT, 65535)
                .set(2, NvSliderTables.Slider.SNAP_TO_TICKS, true);
        s.primary(2, 0);
        r.apply(s.reader(), host);

        final FluidSliderView view = (FluidSliderView) r.viewOf(s.id(2));
        view.measure(
                View.MeasureSpec.makeMeasureSpec(1, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(1, View.MeasureSpec.EXACTLY));
        view.layout(0, 0, 1, 1);
        view.draw(new Canvas(Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888)));

        // Also draw at normal size with 65535 ticks (capped visually to SLIDER_MAX_RENDERED_TICKS).
        view.measure(
                View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(28, View.MeasureSpec.EXACTLY));
        view.layout(0, 0, 160, 28);
        view.draw(new Canvas(Bitmap.createBitmap(160, 28, Bitmap.Config.ARGB_8888)));

        // Quantization stays exact for full u16 ticks, and thinning uses policy constant.
        assertEquals(50f, SliderModel.quantizeTicks(50f, 0f, 65534f, 0f, 65535, true), 1e-3f);
        final float expectedThinned = 14f * (1f - NvSliderPolicy.SLIDER_FLUID_THINNING_MILLE / 1000f);
        assertEquals(expectedThinned, SliderModel.fluidTrackThickness(7f, 14f, 1f, 1f), 1e-5f);
        assertEquals(128, NvSliderPolicy.SLIDER_MAX_RENDERED_TICKS);
    }

    @Test
    public void disablingMidDragAndDetachingSettleStretchToZero() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(ctx);

        final TestScene s1 = new TestScene(8, 1L, 1).node(2, 1, 0f, 0f, 160f, 28f);
        s1.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS, false)
                .set(2, NvSliderTables.Slider.VALUE, 50f)
                .set(2, NvSliderTables.Slider.MIN, 0f)
                .set(2, NvSliderTables.Slider.MAX, 100f)
                .set(2, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID);
        s1.primary(2, 0);
        r.apply(s1.reader(), host);

        final FluidSliderView view = (FluidSliderView) r.viewOf(s1.id(2));
        view.measure(
                View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(28, View.MeasureSpec.EXACTLY));
        view.layout(0, 0, 160, 28);

        final long t0 = SystemClock.uptimeMillis();
        final MotionEvent down = MotionEvent.obtain(t0, t0, MotionEvent.ACTION_DOWN, 80f, 14f, 0);
        final MotionEvent moveOver = MotionEvent.obtain(t0, t0 + 10, MotionEvent.ACTION_MOVE, 200f, 14f, 0);
        view.onTouchEvent(down);
        view.onTouchEvent(moveOver);
        down.recycle();
        moveOver.recycle();
        assertTrue("stretched > 0", view.stretchDp() > 0f);

        // Disable slider mid-drag during reconcile -> must settle STRETCH to 0f and cancel tracking.
        final TestScene s2 = new TestScene(8, 2L, 1).node(2, 1, 0f, 0f, 160f, 28f);
        s2.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS, false)
                .set(2, NvSliderTables.Slider.VALUE, 50f)
                .set(2, NvSliderTables.Slider.MIN, 0f)
                .set(2, NvSliderTables.Slider.MAX, 100f)
                .set(2, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID)
                .set(2, NvSliderTables.Slider.DISABLED, true);
        s2.primary(2, 0);
        r.apply(s2.reader(), host);

        assertEquals(0f, view.stretchDp(), 1e-5f);
        assertEquals(0f, view.activeFraction(), 1e-5f);
        assertFalse(host.events.isEmpty());
        final SliderEv lastStretch = host.events.stream()
                .filter(e -> e.eventId == NvSliderTables.Slider.Event.STRETCH)
                .reduce((a, b) -> b)
                .orElseThrow();
        assertEquals("mid-drag disable settles STRETCH to 0f", 0f, lastStretch.value, 1e-5f);

        // Re-enable, stretch again, then detach from window -> must also settle STRETCH to 0f.
        host.events.clear();
        final TestScene s3 = new TestScene(8, 3L, 1).node(2, 1, 0f, 0f, 160f, 28f);
        s3.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS, false)
                .set(2, NvSliderTables.Slider.VALUE, 50f)
                .set(2, NvSliderTables.Slider.MIN, 0f)
                .set(2, NvSliderTables.Slider.MAX, 100f)
                .set(2, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID);
        s3.primary(2, 0);
        r.apply(s3.reader(), host);

        final MotionEvent down2 = MotionEvent.obtain(t0 + 50, t0 + 50, MotionEvent.ACTION_DOWN, 80f, 14f, 0);
        final MotionEvent moveOver2 = MotionEvent.obtain(t0 + 50, t0 + 60, MotionEvent.ACTION_MOVE, 200f, 14f, 0);
        view.onTouchEvent(down2);
        view.onTouchEvent(moveOver2);
        down2.recycle();
        moveOver2.recycle();
        assertTrue(view.stretchDp() > 0f);

        view.onDetachedFromWindow();
        assertEquals(0f, view.stretchDp(), 1e-5f);
        final SliderEv lastDetachStretch = host.events.stream()
                .filter(e -> e.eventId == NvSliderTables.Slider.Event.STRETCH)
                .reduce((a, b) -> b)
                .orElseThrow();
        assertEquals("onDetachedFromWindow settles STRETCH to 0f", 0f, lastDetachStretch.value, 1e-5f);
    }

    private static TestScene fluidSlider() {
        TestScene scene = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 200f, 48f)
                .node(3, 2, 0f, 0f, 160f, 28f);
        scene.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS, false)
                .set(3, NvSliderTables.Slider.VALUE, 50f)
                .set(3, NvSliderTables.Slider.MAX, 100f)
                .set(3, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID);
        return scene.primary(3, 0);
    }

    @Test
    public void fluidSliderFollowsNightModeWithoutANewScene() {
        ControlAppearance.assertFollowsNightMode(new NvSliderAndroidComponent(), fluidSlider(), 3,
                view -> ((FluidSliderView) view).trackArgb());
    }

    @Test
    public void fluidSliderFollowsInheritedSchemeWhenOnlyItsParentChanged() {
        final NvSceneRenderer renderer = renderer(RuntimeEnvironment.getApplication());
        final RecordingHost host = new RecordingHost();
        final TestScene scene = fluidSlider();
        final PackedTable visual = scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false);
        visual.set(2, NvTables.Visual.COLOR_SCHEME, NvTables.Values.ColorSchemeHint.LIGHT);
        renderer.apply(scene.colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT).reader(), host);
        final FluidSliderView slider = (FluidSliderView) renderer.viewOf(scene.id(3));
        final int light = slider.trackArgb();
        scene.setDirty(new int[] {2});
        scene.setFrameId(2L);
        visual.set(2, NvTables.Visual.COLOR_SCHEME, NvTables.Values.ColorSchemeHint.DARK);
        renderer.apply(scene.colorScheme(NvRuntimeAbi.COLOR_SCHEME_DARK).reader(), host);
        assertEquals(android.graphics.Color.argb(0x38, 0xFF, 0xFF, 0xFF), slider.trackArgb());
        scene.setFrameId(3L);
        visual.set(2, NvTables.Visual.COLOR_SCHEME, NvTables.Values.ColorSchemeHint.LIGHT);
        renderer.apply(scene.colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT).reader(), host);
        assertEquals(light, slider.trackArgb());
    }

    @Test
    public void fluidSliderUsesDarkTrackInDarkColorSchemeUnlessExplicitBackgroundSet() {
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(RuntimeEnvironment.getApplication());

        final TestScene s = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 160f, 28f)
                .node(3, 1, 0f, 32f, 160f, 28f)
                .node(4, 1, 0f, 64f, 160f, 28f);
        s.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS, false)
                .set(2, NvSliderTables.Slider.VALUE, 50f)
                .set(2, NvSliderTables.Slider.MIN, 0f)
                .set(2, NvSliderTables.Slider.MAX, 100f)
                .set(2, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID)
                .set(3, NvSliderTables.Slider.VALUE, 50f)
                .set(3, NvSliderTables.Slider.MIN, 0f)
                .set(3, NvSliderTables.Slider.MAX, 100f)
                .set(3, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID)
                .set(4, NvSliderTables.Slider.VALUE, 50f)
                .set(4, NvSliderTables.Slider.MIN, 0f)
                .set(4, NvSliderTables.Slider.MAX, 100f)
                .set(4, NvSliderTables.Slider.STYLE, NvSliderTables.Values.SliderStyle.FLUID);
        s.table(io.github.nativeview.host.generated.NvTables.Visual.KEY,
                        io.github.nativeview.host.generated.NvTables.Visual.WORDS, false)
                .set(2, io.github.nativeview.host.generated.NvTables.Visual.COLOR_SCHEME,
                        io.github.nativeview.host.generated.NvTables.Values.ColorSchemeHint.DARK)
                .set(3, io.github.nativeview.host.generated.NvTables.Visual.COLOR_SCHEME,
                        io.github.nativeview.host.generated.NvTables.Values.ColorSchemeHint.LIGHT)
                .set(4, io.github.nativeview.host.generated.NvTables.Visual.COLOR_SCHEME,
                        io.github.nativeview.host.generated.NvTables.Values.ColorSchemeHint.DARK)
                .set(4, io.github.nativeview.host.generated.NvTables.Visual.BACKGROUND,
                        io.github.nativeview.host.Rgba.pack(0x11, 0x22, 0x33, 0xFF));
        s.primary(2, 0);
        s.primary(3, 0);
        s.primary(4, 0);
        r.apply(s.reader(), host);

        final FluidSliderView darkView = (FluidSliderView) r.viewOf(s.id(2));
        final FluidSliderView lightView = (FluidSliderView) r.viewOf(s.id(3));
        final FluidSliderView explicitBgView = (FluidSliderView) r.viewOf(s.id(4));

        assertEquals(android.graphics.Color.argb(0x38, 0xFF, 0xFF, 0xFF), darkView.trackArgb());
        assertEquals(
                io.github.nativeview.host.Rgba.toArgb(
                        (int) io.github.nativeview.modules.slider.generated.NvSliderPolicy.SLIDER_TRACK_RGBA),
                lightView.trackArgb());
        assertEquals(android.graphics.Color.argb(0xFF, 0x11, 0x22, 0x33), explicitBgView.trackArgb());
    }
}
