package io.github.nativeview.modules.time_picker;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.app.TimePickerDialog;
import android.view.View;
import android.widget.Button;
import android.widget.FrameLayout;
import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.EventRingReader;
import io.github.nativeview.host.EventRingWriter;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.time_picker.generated.NvTimePickerPolicy;
import io.github.nativeview.modules.time_picker.generated.NvTimePickerTables;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowDialog;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
public final class NvTimePickerAndroidComponentTest {
    private static final class TimeEv {
        final Key64 tableKey;
        final int eventId;
        final int nodeId;
        final int payload;

        TimeEv(Key64 tableKey, int eventId, int nodeId, int payload) {
            this.tableKey = tableKey;
            this.eventId = eventId;
            this.nodeId = nodeId;
            this.payload = payload;
        }
    }

    private static final class RecordingHost implements FrameHost {
        final List<TimeEv> events = new ArrayList<>();

        @Override
        public int send(EventWriter write) {
            final EventRingWriter w = new EventRingWriter(ByteBuffer.allocate(1024), 1);
            write.write(w);
            final byte[] raw = new byte[w.length()];
            System.arraycopy(w.buffer().array(), 0, raw, 0, raw.length);
            final EventRingReader r = new EventRingReader().attach(raw);
            for (int i = 0; i < r.count(); i++) {
                events.add(new TimeEv(r.table(i), r.event(i), r.node(i), r.payloadU32(i, 0)));
            }
            return 0;
        }

        @Override public boolean dispatchesSynchronously() { return true; }
        @Override public int scrollBy(int nodeId, float dx, float dy) { return 0; }
        @Override public long pressHit(float x, float y) { return 0L; }
        @Override public ByteBuffer resource(int id) { return null; }
        @Override public Key64 resourceKind() { return Key64.ZERO; }
    }

    private static NvSceneRenderer renderer(Activity activity, NvTimePickerAndroidComponent comp) {
        final FrameLayout root = new FrameLayout(activity);
        activity.setContentView(root);
        final NvAndroidComponentRegistry reg = new NvAndroidComponentRegistry().register(comp);
        return new NvSceneRenderer(activity, root, 1f, reg);
    }

    @Test
    public void timeMathFormattingParsingCodecAndMeasureLeaf() {
        assertEquals(0, TimePickerModel.packTime(0, 0, 0));
        assertEquals(TimePickerModel.MAX_TIME_SECONDS, TimePickerModel.packTime(23, 59, 59));
        assertEquals(TimePickerModel.TIME_NONE, TimePickerModel.packTime(24, 0, 0));
        assertEquals(TimePickerModel.TIME_NONE, TimePickerModel.packTime(12, 60, 0));
        assertNull(TimePickerModel.unpackTime(TimePickerModel.TIME_NONE));
        assertNull(TimePickerModel.unpackTime(86_400));

        assertEquals(60L, TimePickerModel.normalizeStepSeconds(0));
        assertFalse(TimePickerModel.showsSeconds(0));
        assertFalse(TimePickerModel.showsSeconds(60));
        assertTrue(TimePickerModel.showsSeconds(15));
        assertTrue(TimePickerModel.showsSeconds(90));

        final int[] swapped = TimePickerModel.normalizeBounds(61_200, 32_400);
        assertEquals(32_400, swapped[0]);
        assertEquals(61_200, swapped[1]);
        assertEquals(32_400, TimePickerModel.clampTime(0, 32_400, 61_200));
        assertEquals(61_200, TimePickerModel.clampTime(80_000, 32_400, 61_200));
        assertEquals(TimePickerModel.TIME_NONE, TimePickerModel.clampTime(TimePickerModel.TIME_NONE, 32_400, 61_200));

        assertEquals("00:00", TimePickerModel.formatDisplayTime(0, true, false));
        assertEquals("12:00 AM", TimePickerModel.formatDisplayTime(0, false, false));
        assertEquals("1:05:05 AM", TimePickerModel.formatDisplayTime(3_905, false, true));
        assertEquals("12:00 PM", TimePickerModel.formatDisplayTime(43_200, false, false));
        assertEquals("2:30:45 PM", TimePickerModel.formatDisplayTime(52_245, false, true));
        assertEquals("23:59:59", TimePickerModel.formatDisplayTime(TimePickerModel.MAX_TIME_SECONDS, true, true));
        assertNull(TimePickerModel.formatDisplayTime(TimePickerModel.TIME_NONE, true, false));

        assertEquals("14:30", TimePickerModel.formatIsoTime(52_200, false));
        assertEquals("14:30:45", TimePickerModel.formatIsoTime(52_245, true));
        assertEquals(52_200, TimePickerModel.parseIsoTime("14:30"));
        assertEquals(52_245, TimePickerModel.parseIsoTime("14:30:45"));
        assertEquals(TimePickerModel.TIME_NONE, TimePickerModel.parseIsoTime("24:00"));

        assertEquals(0, TimePickerModel.encodeTimePayload(0));
        assertEquals(TimePickerModel.TIME_PAYLOAD_NONE, TimePickerModel.encodeTimePayload(TimePickerModel.TIME_NONE));
        assertEquals(Integer.valueOf(TimePickerModel.TIME_NONE), TimePickerModel.decodeTimePayload(TimePickerModel.TIME_PAYLOAD_NONE));
        assertEquals(Integer.valueOf(52_200), TimePickerModel.decodeTimePayload(52_200));
        assertNull(TimePickerModel.decodeTimePayload(90_000));

        // Saturating stepTimeSeconds parity (overflow-proof for extreme deltaSteps and unsigned step).
        assertEquals(Integer.valueOf(TimePickerModel.MAX_TIME_SECONDS),
                TimePickerModel.stepTimeSeconds(0, TimePickerModel.TIME_NONE, TimePickerModel.TIME_NONE, -1, Integer.MAX_VALUE));
        assertEquals(Integer.valueOf(0),
                TimePickerModel.stepTimeSeconds(TimePickerModel.MAX_TIME_SECONDS, TimePickerModel.TIME_NONE, TimePickerModel.TIME_NONE, -1, Integer.MIN_VALUE));
        assertEquals(Integer.valueOf(61_200),
                TimePickerModel.stepTimeSeconds(32_400, 32_400, 61_200, 60, Integer.MAX_VALUE));
        assertEquals(Integer.valueOf(32_400),
                TimePickerModel.stepTimeSeconds(61_200, 32_400, 61_200, 60, Integer.MIN_VALUE));

        // Leaf measurement & visual-children deferral.
        final float[] out = new float[2];
        final LeafMeasure.Input bare = new LeafMeasure.Input();
        bare.knownWidth = Float.NaN;
        bare.knownHeight = Float.NaN;
        bare.availWidthKind = NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT;
        bare.availHeightKind = NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT;
        assertTrue(TimePickerModel.measureLeaf(bare, out));
        assertEquals((float) NvTimePickerPolicy.TIME_PICKER_DEFAULT_WIDTH_PX, out[0], 0.01f);
        assertEquals((float) NvTimePickerPolicy.TIME_PICKER_DEFAULT_HEIGHT_PX, out[1], 0.01f);

        final LeafMeasure.Input minIn = new LeafMeasure.Input();
        minIn.knownWidth = Float.NaN;
        minIn.knownHeight = Float.NaN;
        minIn.availWidthKind = NvRuntimeAbi.AVAIL_SPACE_MIN_CONTENT;
        minIn.availHeightKind = NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT;
        assertTrue(TimePickerModel.measureLeaf(minIn, out));
        assertEquals((float) NvTimePickerPolicy.TIME_PICKER_MIN_WIDTH_PX, out[0], 0.01f);

        final LeafMeasure.Input withKids = new LeafMeasure.Input();
        withKids.flags = NvRuntimeAbi.LEAF_MEASURE_HAS_VISUAL_CHILDREN;
        assertFalse(TimePickerModel.measureLeaf(withKids, out));

        // HiDPI clock glyph stroke scales with density instead of clamping to 2 raw px.
        assertEquals(1.52f, ClockGlyphDrawable.strokeWidthPx(16f, 1f), 0.01f);
        assertEquals(3.04f, ClockGlyphDrawable.strokeWidthPx(32f, 2f), 0.01f);
        assertEquals(4.56f, ClockGlyphDrawable.strokeWidthPx(48f, 3f), 0.01f);
        assertEquals(3f, ClockGlyphDrawable.strokeWidthPx(12f, 3f), 0.01f);
        assertEquals(6f, ClockGlyphDrawable.strokeWidthPx(96f, 3f), 0.01f);
    }

    @Test
    public void mountsTriggerOpensTimePickerDialogClampsBoundsAndDispatchesChange() {
        final Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
        final RecordingHost host = new RecordingHost();
        final NvTimePickerAndroidComponent comp = new NvTimePickerAndroidComponent();
        final NvSceneRenderer r = renderer(activity, comp);

        final TestScene s = new TestScene(10, 1L, 1)
                .node(2, 1, 0f, 0f, 156f, 36f)
                .node(3, 1, 0f, 44f, 156f, 36f)
                .node(4, 1, 0f, 88f, 156f, 36f)
                .node(5, 4, 0f, 0f, 60f, 20f);
        s.table(NvTimePickerTables.TimePicker.KEY, NvTimePickerTables.TimePicker.WORDS, false)
                .set(2, NvTimePickerTables.TimePicker.VALUE, 52_200)
                .set(2, NvTimePickerTables.TimePicker.MIN, 32_400)
                .set(2, NvTimePickerTables.TimePicker.MAX, 61_200)
                .set(2, NvTimePickerTables.TimePicker.STEP_SECONDS, 60)
                .set(2, NvTimePickerTables.TimePicker.USE_24H, true)
                .set(2, NvTimePickerTables.TimePicker.LABEL, "Alarm")
                .set(3, NvTimePickerTables.TimePicker.VALUE, TimePickerModel.TIME_NONE)
                .set(3, NvTimePickerTables.TimePicker.STEP_SECONDS, 60)
                .set(3, NvTimePickerTables.TimePicker.PLACEHOLDER, "Pick time")
                .set(3, NvTimePickerTables.TimePicker.DISABLED, true)
                .set(4, NvTimePickerTables.TimePicker.VALUE, 36_000)
                .set(4, NvTimePickerTables.TimePicker.STEP_SECONDS, 60);
        s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false)
                .set(2, NvTables.Visual.COLOR_SCHEME, NvTables.Values.ColorSchemeHint.DARK);
        s.table(NvTables.Text.KEY, NvTables.Text.WORDS, false)
                .set(5, NvTables.Text.TEXT, "Child");
        s.primary(2, 0).primary(3, 0).primary(4, 0);

        r.apply(s.reader(), host);

        final Button btn = (Button) r.viewOf(s.id(2));
        assertNotNull(btn);
        assertEquals("14:30", btn.getText().toString());
        assertEquals("Alarm", btn.getContentDescription());
        assertFalse(btn.isFocusableInTouchMode());
        assertTrue(comp.ownsNativePointer(btn, NvTimePickerAndroidComponent.SUBTAG_BUTTON));
        assertEquals(Rgba.toArgb(TimePickerModel.textRgba(true)), btn.getCurrentTextColor());

        final Button disabledBtn = (Button) r.viewOf(s.id(3));
        assertNotNull(disabledBtn);
        assertEquals("Pick time", disabledBtn.getText().toString());
        assertFalse(disabledBtn.isEnabled());
        assertFalse(comp.ownsNativePointer(disabledBtn, NvTimePickerAndroidComponent.SUBTAG_BUTTON));

        assertTrue(r.viewOf(s.id(4)) instanceof FrameLayout);

        // Open native TimePickerDialog: rapid double-tap keeps same dialog instance (no teardown/recreate).
        btn.performClick();
        final TimePickerDialog dlg = (TimePickerDialog) ShadowDialog.getLatestDialog();
        assertNotNull(dlg);
        assertTrue(dlg.isShowing());
        btn.performClick();
        assertTrue(ShadowDialog.getLatestDialog() == dlg);

        // Selecting unchanged current time (14:30 == 52_200) suppresses redundant CHANGE.
        dlg.updateTime(14, 30);
        dlg.onClick(dlg, TimePickerDialog.BUTTON_POSITIVE);
        assertEquals(0, host.events.size());

        // Pick 20:00 (72_000) -> clamped to max 17:00 (61_200) -> emits CHANGE(61_200).
        btn.performClick();
        final TimePickerDialog dlg2 = (TimePickerDialog) ShadowDialog.getLatestDialog();
        assertNotNull(dlg2);
        dlg2.updateTime(20, 0);
        dlg2.onClick(dlg2, TimePickerDialog.BUTTON_POSITIVE);

        assertEquals(1, host.events.size());
        assertEquals(NvTimePickerTables.TimePicker.KEY, host.events.get(0).tableKey);
        assertEquals(NvTimePickerTables.TimePicker.Event.CHANGE, host.events.get(0).eventId);
        assertEquals(s.id(2), host.events.get(0).nodeId);
        assertEquals(61_200, host.events.get(0).payload);

        // Selecting 00:00 (0) from TIME_NONE (-1) still emits CHANGE(0).
        final TestScene unsetScene = new TestScene(6, 2L, 1)
                .node(2, 1, 0f, 0f, 156f, 36f);
        unsetScene.table(NvTimePickerTables.TimePicker.KEY, NvTimePickerTables.TimePicker.WORDS, false)
                .set(2, NvTimePickerTables.TimePicker.VALUE, TimePickerModel.TIME_NONE)
                .set(2, NvTimePickerTables.TimePicker.MIN, TimePickerModel.TIME_NONE)
                .set(2, NvTimePickerTables.TimePicker.MAX, TimePickerModel.TIME_NONE)
                .set(2, NvTimePickerTables.TimePicker.STEP_SECONDS, 60)
                .set(2, NvTimePickerTables.TimePicker.USE_24H, true);
        unsetScene.primary(2, 0);
        host.events.clear();
        r.apply(unsetScene.reader(), host);
        final Button unsetBtn = (Button) r.viewOf(unsetScene.id(2));
        unsetBtn.performClick();
        final TimePickerDialog unsetDlg = (TimePickerDialog) ShadowDialog.getLatestDialog();
        assertNotNull(unsetDlg);
        unsetDlg.updateTime(0, 0);
        unsetDlg.onClick(unsetDlg, TimePickerDialog.BUTTON_POSITIVE);
        assertEquals(1, host.events.size());
        assertEquals(0, host.events.get(0).payload);

        // Hidden / detached / subtree-disabled views must NOT own native pointer.
        unsetBtn.setVisibility(View.INVISIBLE);
        assertFalse(comp.ownsNativePointer(unsetBtn, NvTimePickerAndroidComponent.SUBTAG_BUTTON));
        unsetBtn.setVisibility(View.VISIBLE);
        assertTrue(comp.ownsNativePointer(unsetBtn, NvTimePickerAndroidComponent.SUBTAG_BUTTON));
        ((View) unsetBtn.getParent()).setEnabled(false);
        assertFalse(comp.ownsNativePointer(unsetBtn, NvTimePickerAndroidComponent.SUBTAG_BUTTON));
        ((View) unsetBtn.getParent()).setEnabled(true);

        // Stale dialog callback fired after unmount/detach emits zero events.
        host.events.clear();
        unsetBtn.performClick();
        final TimePickerDialog staleDlg = (TimePickerDialog) ShadowDialog.getLatestDialog();
        assertNotNull(staleDlg);
        comp.unmount(unsetBtn, unsetScene.id(2));
        assertFalse(comp.ownsNativePointer(unsetBtn, NvTimePickerAndroidComponent.SUBTAG_BUTTON));
        staleDlg.updateTime(10, 15);
        staleDlg.onClick(staleDlg, TimePickerDialog.BUTTON_POSITIVE);
        assertEquals(0, host.events.size());
    }
}
