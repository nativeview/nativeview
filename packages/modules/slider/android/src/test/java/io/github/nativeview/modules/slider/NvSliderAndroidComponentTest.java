package io.github.nativeview.modules.slider;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.content.Context;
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
        final SeekBar vertSb = (SeekBar) r.viewOf(s.id(3));
        assertEquals(SliderModel.PROGRESS_MAX, sb.getMax());
        assertEquals(2500, sb.getProgress());
        assertEquals("Volume", sb.getContentDescription());
        assertEquals(Rgba.toArgb(blue), sb.getProgressTintList().getDefaultColor());
        assertEquals(Rgba.toArgb(blue), sb.getThumbTintList().getDefaultColor());
        assertEquals(Rgba.toArgb(track), sb.getProgressBackgroundTintList().getDefaultColor());
        assertEquals(0f, sb.getRotation(), 0.001f);
        assertEquals(-90f, vertSb.getRotation(), 0.001f);
        assertEquals(5000, vertSb.getProgress());
        assertTrue("programmatic sync fires 0 events", host.events.isEmpty());

        final ShadowSeekBar shadow = Shadows.shadowOf(sb);
        final SeekBar.OnSeekBarChangeListener listener = shadow.getOnSeekBarChangeListener();
        assertNotNull(listener);

        listener.onProgressChanged(sb, 6200, false);
        assertTrue(host.events.isEmpty());

        listener.onStartTrackingTouch(sb);
        listener.onProgressChanged(sb, 6300, true);
        listener.onStopTrackingTouch(sb);

        assertEquals(2, host.events.size());
        assertEquals(NvSliderTables.Slider.KEY, host.events.get(0).tableKey);
        assertEquals(NvSliderTables.Slider.Event.CHANGE, host.events.get(0).eventId);
        assertEquals(s.id(2), host.events.get(0).nodeId);
        assertEquals(65f, host.events.get(0).value, 0.001f);

        assertEquals(NvSliderTables.Slider.KEY, host.events.get(1).tableKey);
        assertEquals(NvSliderTables.Slider.Event.COMMIT, host.events.get(1).eventId);
        assertEquals(s.id(2), host.events.get(1).nodeId);
        assertEquals(65f, host.events.get(1).value, 0.001f);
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
}
