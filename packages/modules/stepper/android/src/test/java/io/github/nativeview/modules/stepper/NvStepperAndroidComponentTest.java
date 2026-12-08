package io.github.nativeview.modules.stepper;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.content.pm.ApplicationInfo;
import android.view.View;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.EventRingReader;
import io.github.nativeview.host.EventRingWriter;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.stepper.generated.NvStepperPolicy;
import io.github.nativeview.modules.stepper.generated.NvStepperTables;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
public final class NvStepperAndroidComponentTest {
    private static final class StepEv {
        final Key64 tableKey;
        final int eventId;
        final int nodeId;
        final int bits;

        StepEv(Key64 tableKey, int eventId, int nodeId, int bits) {
            this.tableKey = tableKey;
            this.eventId = eventId;
            this.nodeId = nodeId;
            this.bits = bits;
        }
    }

    private static final class RecordingHost implements FrameHost {
        final List<StepEv> events = new ArrayList<>();

        @Override
        public int send(EventWriter write) {
            final EventRingWriter w = new EventRingWriter(ByteBuffer.allocate(1024), 1);
            write.write(w);
            final byte[] raw = new byte[w.length()];
            System.arraycopy(w.buffer().array(), 0, raw, 0, raw.length);
            final EventRingReader r = new EventRingReader().attach(raw);
            for (int i = 0; i < r.count(); i++) {
                events.add(new StepEv(r.table(i), r.event(i), r.node(i), r.payloadU32(i, 0)));
            }
            return 0;
        }

        @Override public boolean dispatchesSynchronously() { return true; }
        @Override public int scrollBy(int nodeId, float dx, float dy) { return 0; }
        @Override public long pressHit(float x, float y) { return 0L; }
        @Override public ByteBuffer resource(int id) { return null; }
        @Override public Key64 resourceKind() { return Key64.ZERO; }
    }

    private static NvSceneRenderer renderer(Activity activity, NvStepperAndroidComponent comp) {
        final FrameLayout root = new FrameLayout(activity);
        activity.setContentView(root);
        final NvAndroidComponentRegistry reg = new NvAndroidComponentRegistry().register(comp);
        return new NvSceneRenderer(activity, root, 1f, reg);
    }

    @Test
    public void gridAlignedDecimalSteppingWrappingAndMeasureLeaf() {
        // 0.0..=1.0, step=0.1, wraps=true hits exact 1.0f then wraps to 0.0f without float drift.
        float v = 0.0f;
        for (int i = 0; i < 10; i++) {
            final Float next = StepperModel.stepValue(v, 0.0f, 1.0f, 0.1f, true, 1);
            assertNotNull(next);
            v = next;
        }
        assertEquals(1.0f, v, 0.0f);
        assertEquals(Float.valueOf(0.0f), StepperModel.stepValue(v, 0.0f, 1.0f, 0.1f, true, 1));

        float vDown = 1.0f;
        for (int i = 0; i < 10; i++) {
            final Float next = StepperModel.stepValue(vDown, 0.0f, 1.0f, 0.1f, true, -1);
            assertNotNull(next);
            vDown = next;
        }
        assertEquals(0.0f, vDown, 0.0f);
        assertEquals(Float.valueOf(1.0f), StepperModel.stepValue(vDown, 0.0f, 1.0f, 0.1f, true, -1));

        // 0.1..=0.7, step=0.1, wraps=true from 0.6 hits exact 0.7 then wraps to 0.1.
        assertEquals(Float.valueOf(0.7f), StepperModel.stepValue(0.6f, 0.1f, 0.7f, 0.1f, true, 1));
        assertEquals(Float.valueOf(0.1f), StepperModel.stepValue(0.7f, 0.1f, 0.7f, 0.1f, true, 1));

        // step > max - min (0..=10, step=20, wraps=true): boundary stepping & wrapping agree.
        assertTrue(StepperModel.canIncrement(0.0f, 0.0f, 10.0f, true, false));
        assertTrue(StepperModel.canDecrement(0.0f, 0.0f, 10.0f, true, false));
        assertEquals(Float.valueOf(10.0f), StepperModel.stepValue(0.0f, 0.0f, 10.0f, 20.0f, true, 1));
        assertEquals(Float.valueOf(0.0f), StepperModel.stepValue(10.0f, 0.0f, 10.0f, 20.0f, true, 1));
        assertEquals(Float.valueOf(10.0f), StepperModel.stepValue(0.0f, 0.0f, 10.0f, 20.0f, true, -1));
        assertEquals(Float.valueOf(0.0f), StepperModel.stepValue(10.0f, 0.0f, 10.0f, 20.0f, true, -1));

        // NaN / +-inf bounds & steps fall back cleanly.
        assertEquals(0.0f, StepperModel.normalizeMin(Float.NaN, 10.0f), 0.0f);
        assertEquals(0.0f, StepperModel.normalizeMax(Float.NEGATIVE_INFINITY, Float.POSITIVE_INFINITY), 0.0f);
        assertEquals(1.0f, StepperModel.normalizeStep(Float.NaN), 0.0f);
        assertEquals(1.0f, StepperModel.normalizeStep(Float.POSITIVE_INFINITY), 0.0f);
        assertEquals(1.0f, StepperModel.normalizeStep(0.0f), 0.0f);
        assertNull(StepperModel.stepValue(5.0f, Float.NaN, 10.0f, 1.0f, true, 1));

        // Non-wrapping boundaries return null.
        assertNull(StepperModel.stepValue(0.0f, 0.0f, 10.0f, 1.0f, false, -1));
        assertNull(StepperModel.stepValue(10.0f, 0.0f, 10.0f, 1.0f, false, 1));

        // Payload codec canonicalizes -0.0f and rejects NaN.
        assertEquals(Float.floatToRawIntBits(0.0f), StepperModel.encodeStepperValue(-0.0f));
        assertNull(StepperModel.decodeStepperValue(Float.floatToRawIntBits(Float.NaN)));

        // Leaf measurement & visual-children deferral.
        final float[] out = new float[2];
        final LeafMeasure.Input bare = new LeafMeasure.Input();
        bare.knownWidth = Float.NaN;
        bare.knownHeight = Float.NaN;
        bare.availWidthKind = NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT;
        bare.availHeightKind = NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT;
        assertTrue(StepperModel.measureLeaf(bare, out));
        assertEquals((float) NvStepperPolicy.STEPPER_DEFAULT_WIDTH_PX, out[0], 0.01f);
        assertEquals((float) NvStepperPolicy.STEPPER_DEFAULT_HEIGHT_PX, out[1], 0.01f);

        final LeafMeasure.Input withKids = new LeafMeasure.Input();
        withKids.flags = NvRuntimeAbi.LEAF_MEASURE_HAS_VISUAL_CHILDREN;
        assertFalse(StepperModel.measureLeaf(withKids, out));
    }

    @Test
    public void mountsSplitPillHonorsBoundariesRtlDisabledAndDispatchesChangeAndCommit() {
        final Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
        activity.getApplicationInfo().flags |= ApplicationInfo.FLAG_SUPPORTS_RTL;
        final RecordingHost host = new RecordingHost();
        final NvStepperAndroidComponent comp = new NvStepperAndroidComponent();
        final NvSceneRenderer r = renderer(activity, comp);

        final TestScene s = new TestScene(10, 1L, 1)
                .node(2, 1, 0f, 0f, 94f, 32f)
                .node(3, 1, 0f, 40f, 94f, 32f)
                .node(4, 1, 0f, 80f, 94f, 32f)
                .node(5, 4, 0f, 0f, 40f, 20f)
                .layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL);
        s.table(NvStepperTables.Stepper.KEY, NvStepperTables.Stepper.WORDS, false)
                .set(2, NvStepperTables.Stepper.VALUE, 0.0f)
                .set(2, NvStepperTables.Stepper.MIN, 0.0f)
                .set(2, NvStepperTables.Stepper.MAX, 10.0f)
                .set(2, NvStepperTables.Stepper.STEP, 2.5f)
                .set(2, NvStepperTables.Stepper.LABEL, "Quantity")
                .set(3, NvStepperTables.Stepper.VALUE, 5.0f)
                .set(3, NvStepperTables.Stepper.MIN, 0.0f)
                .set(3, NvStepperTables.Stepper.MAX, 10.0f)
                .set(3, NvStepperTables.Stepper.STEP, 1.0f)
                .set(3, NvStepperTables.Stepper.DISABLED, true)
                .set(4, NvStepperTables.Stepper.VALUE, 5.0f)
                .set(4, NvStepperTables.Stepper.MIN, 0.0f)
                .set(4, NvStepperTables.Stepper.MAX, 10.0f)
                .set(4, NvStepperTables.Stepper.STEP, 1.0f);
        s.table(NvTables.Text.KEY, NvTables.Text.WORDS, false)
                .set(5, NvTables.Text.TEXT, "Child");
        s.primary(2, 0).primary(3, 0).primary(4, 0);

        r.apply(s.reader(), host);

        final LinearLayout pill = (LinearLayout) r.viewOf(s.id(2));
        assertNotNull(pill);
        assertEquals(View.LAYOUT_DIRECTION_RTL, pill.getLayoutDirection());
        assertEquals("Quantity", pill.getContentDescription());
        assertFalse(pill.isFocusableInTouchMode());
        assertTrue(comp.ownsNativePointer(pill, NvStepperAndroidComponent.SUBTAG_CONTROL));

        final Button decBtn = (Button) pill.getChildAt(0);
        final Button incBtn = (Button) pill.getChildAt(2);
        // At min (0.0) without wrap: decrement disabled, increment enabled.
        assertFalse(decBtn.isEnabled());
        assertTrue(incBtn.isEnabled());
        assertFalse(decBtn.isFocusableInTouchMode());
        assertFalse(incBtn.isFocusableInTouchMode());

        // Clicking increment dispatches both CHANGE and COMMIT with 2.5f bits.
        incBtn.performClick();
        assertEquals(2, host.events.size());
        assertEquals(NvStepperTables.Stepper.Event.CHANGE, host.events.get(0).eventId);
        assertEquals(NvStepperTables.Stepper.Event.COMMIT, host.events.get(1).eventId);
        assertEquals(Float.floatToRawIntBits(2.5f), host.events.get(0).bits);
        assertEquals(Float.floatToRawIntBits(2.5f), host.events.get(1).bits);

        // Disabled stepper does not own native pointer and dims container without double-dimming buttons.
        final LinearLayout disabledPill = (LinearLayout) r.viewOf(s.id(3));
        assertNotNull(disabledPill);
        assertFalse(disabledPill.isEnabled());
        assertFalse(comp.ownsNativePointer(disabledPill, NvStepperAndroidComponent.SUBTAG_CONTROL));
        assertEquals(StepperModel.DISABLED_OPACITY, disabledPill.getAlpha(), 0.01f);
        final Button disDec = (Button) disabledPill.getChildAt(0);
        assertEquals(255, (disDec.getCurrentTextColor() >>> 24) & 0xFF);

        // Visual children defer to FrameLayout.
        assertTrue(r.viewOf(s.id(4)) instanceof FrameLayout);

        // Hidden / subtree-disabled / degenerate (min == max) stepper does NOT own native pointer.
        pill.setVisibility(View.INVISIBLE);
        assertFalse(comp.ownsNativePointer(pill, NvStepperAndroidComponent.SUBTAG_CONTROL));
        pill.setVisibility(View.VISIBLE);
        assertTrue(comp.ownsNativePointer(pill, NvStepperAndroidComponent.SUBTAG_CONTROL));
        ((View) pill.getParent()).setEnabled(false);
        assertFalse(comp.ownsNativePointer(pill, NvStepperAndroidComponent.SUBTAG_CONTROL));
        ((View) pill.getParent()).setEnabled(true);

        final TestScene deg = new TestScene(6, 2L, 1).node(2, 1, 0f, 0f, 94f, 32f);
        deg.table(NvStepperTables.Stepper.KEY, NvStepperTables.Stepper.WORDS, false)
                .set(2, NvStepperTables.Stepper.VALUE, 5.0f)
                .set(2, NvStepperTables.Stepper.MIN, 5.0f)
                .set(2, NvStepperTables.Stepper.MAX, 5.0f)
                .set(2, NvStepperTables.Stepper.STEP, 1.0f)
                .set(2, NvStepperTables.Stepper.WRAPS, true);
        deg.primary(2, 0);
        r.apply(deg.reader(), host);
        final LinearLayout degPill = (LinearLayout) r.viewOf(deg.id(2));
        assertNotNull(degPill);
        assertFalse(comp.ownsNativePointer(degPill, NvStepperAndroidComponent.SUBTAG_CONTROL));
    }
}
