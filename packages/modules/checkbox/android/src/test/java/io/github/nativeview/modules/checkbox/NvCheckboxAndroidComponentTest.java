package io.github.nativeview.modules.checkbox;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.content.res.ColorStateList;
import android.view.View;
import android.widget.CheckBox;
import android.widget.FrameLayout;
import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.EventRingReader;
import io.github.nativeview.host.EventRingWriter;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.checkbox.generated.NvCheckboxPolicy;
import io.github.nativeview.modules.checkbox.generated.NvCheckboxTables;
import io.github.nativeview.modules.checkbox.generated.NvCheckboxValues.CheckboxState;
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
public final class NvCheckboxAndroidComponentTest {
    private static final class RecordingHost implements FrameHost {
        final List<int[]> events = new ArrayList<>();

        @Override
        public int send(EventWriter write) {
            final EventRingWriter w = new EventRingWriter(ByteBuffer.allocate(1024), 1);
            write.write(w);
            final byte[] raw = new byte[w.length()];
            System.arraycopy(w.buffer().array(), 0, raw, 0, raw.length);
            final EventRingReader r = new EventRingReader().attach(raw);
            for (int i = 0; i < r.count(); i++) {
                if (!r.isRawPointer(i)) {
                    events.add(new int[] {r.event(i), r.node(i)});
                }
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
                .register(new NvCheckboxAndroidComponent());
        return new NvSceneRenderer(ctx, new FrameLayout(ctx), 1f, reg);
    }

    @Test
    public void mountsTriStateCheckBoxAppliesTintAndFallbackLabel() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(ctx);
        final int green = packRgba(16, 185, 129, 255);

        final TestScene s = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 24f, 24f)
                .node(3, 1, 32f, 0f, 24f, 24f)
                .node(4, 1, 64f, 0f, 24f, 24f);
        final PackedTable tbl = s.table(NvCheckboxTables.Checkbox.KEY, NvCheckboxTables.Checkbox.WORDS, false);
        tbl.set(2, NvCheckboxTables.Checkbox.STATE, CheckboxState.UNCHECKED)
                .set(2, NvCheckboxTables.Checkbox.LABEL, "Accept terms");
        tbl.set(3, NvCheckboxTables.Checkbox.STATE, CheckboxState.CHECKED)
                .set(3, NvCheckboxTables.Checkbox.TINT, green)
                .set(3, NvCheckboxTables.Checkbox.LABEL, "Fallback");
        tbl.set(4, NvCheckboxTables.Checkbox.STATE, CheckboxState.INDETERMINATE)
                .set(4, NvCheckboxTables.Checkbox.TINT, green);
        s.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS, false)
                .set(3, NvTables.Accessibility.LABEL, "Explicit A11y");
        s.primary(2, 0).primary(3, 0).primary(4, 0);

        r.apply(s.reader(), host);

        final CheckBox cbUnchecked = (CheckBox) r.viewOf(s.id(2));
        final CheckBox cbChecked = (CheckBox) r.viewOf(s.id(3));
        final CheckBox cbIndet = (CheckBox) r.viewOf(s.id(4));

        assertFalse(cbUnchecked.isChecked());
        assertEquals("", cbUnchecked.getText().toString());
        assertEquals("Accept terms", cbUnchecked.getContentDescription());

        assertTrue(cbChecked.isChecked());
        assertEquals("Explicit A11y", cbChecked.getContentDescription());
        final ColorStateList tint = cbChecked.getButtonTintList();
        assertNotNull(tint);
        assertEquals(
                Rgba.toArgb(green),
                tint.getColorForState(new int[] {android.R.attr.state_checked}, 0));

        assertFalse(cbIndet.isChecked());
        assertTrue(cbIndet.getButtonDrawable() instanceof NvCheckboxAndroidComponent.IndeterminateDrawable);
        assertEquals(
                Rgba.toArgb(green),
                ((NvCheckboxAndroidComponent.IndeterminateDrawable) cbIndet.getButtonDrawable()).accentArgb());
        assertTrue("programmatic sync fires 0 events", host.events.isEmpty());

        final TestScene s2 = new TestScene(8, 2L, 1)
                .node(2, 1, 0f, 0f, 24f, 24f)
                .node(4, 1, 64f, 0f, 24f, 24f);
        final PackedTable tbl2 = s2.table(NvCheckboxTables.Checkbox.KEY, NvCheckboxTables.Checkbox.WORDS, false);
        tbl2.set(2, NvCheckboxTables.Checkbox.STATE, CheckboxState.UNCHECKED)
                .set(2, NvCheckboxTables.Checkbox.LABEL, "");
        tbl2.set(4, NvCheckboxTables.Checkbox.STATE, CheckboxState.CHECKED);
        s2.primary(2, 0).primary(4, 0);

        r.apply(s2.reader(), host);
        assertNull(cbUnchecked.getContentDescription());
        assertTrue(cbIndet.isChecked());
        assertFalse(cbIndet.getButtonDrawable() instanceof NvCheckboxAndroidComponent.IndeterminateDrawable);
        assertNotNull(cbIndet.getButtonTintList());
        assertEquals(
                Rgba.toArgb((int) NvCheckboxPolicy.CHECKBOX_ACCENT_RGBA),
                cbIndet.getButtonTintList().getColorForState(new int[] {android.R.attr.state_checked}, 0));
        assertTrue(host.events.isEmpty());
    }

    @Test
    public void controlledSnapbackDispatchesSinglePressOnClickAndDirectToggle() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(ctx);

        final TestScene s = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 32f, 32f);
        s.table(NvCheckboxTables.Checkbox.KEY, NvCheckboxTables.Checkbox.WORDS, false)
                .set(2, NvCheckboxTables.Checkbox.STATE, CheckboxState.UNCHECKED);
        s.primary(2, 0);

        r.apply(s.reader(), host);
        final CheckBox cb = (CheckBox) r.viewOf(s.id(2));
        assertFalse(cb.isChecked());

        cb.performClick();
        assertFalse("controlled checkbox snaps back until Rust commits next frame", cb.isChecked());
        assertEquals(1, host.events.size());
        assertEquals(NvAbi.INTERACTION_EVENT_PRESS, host.events.get(0)[0]);
        assertEquals(s.id(2), host.events.get(0)[1]);

        cb.setChecked(true);
        assertFalse("direct setChecked snaps back", cb.isChecked());
        assertEquals(2, host.events.size());
        assertEquals(NvAbi.INTERACTION_EVENT_PRESS, host.events.get(1)[0]);
    }

    @Test
    public void disabledAncestorDisabledAndNegativeOpacityClamping() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(ctx);

        final TestScene s = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 24f, 24f)
                .node(3, 1, 0f, 32f, 40f, 40f)
                .node(4, 3, 4f, 36f, 24f, 24f)
                .node(5, 1, 48f, 0f, 24f, 24f);
        final PackedTable tbl = s.table(NvCheckboxTables.Checkbox.KEY, NvCheckboxTables.Checkbox.WORDS, false);
        tbl.set(2, NvCheckboxTables.Checkbox.STATE, CheckboxState.CHECKED)
                .set(2, NvCheckboxTables.Checkbox.DISABLED, true);
        tbl.set(4, NvCheckboxTables.Checkbox.STATE, CheckboxState.UNCHECKED);
        tbl.set(5, NvCheckboxTables.Checkbox.STATE, CheckboxState.CHECKED);
        s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS, false)
                .set(3, NvTables.Interaction.DISABLED, true);
        s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false)
                .set(5, NvTables.Visual.OPACITY, -0.5f);
        s.primary(2, 0).primary(4, 0).primary(5, 0);

        r.apply(s.reader(), host);
        final CheckBox cbDisabled = (CheckBox) r.viewOf(s.id(2));
        final CheckBox cbInherited = (CheckBox) r.viewOf(s.id(4));
        final CheckBox cbNegOpacity = (CheckBox) r.viewOf(s.id(5));

        assertFalse(cbDisabled.isEnabled());
        assertEquals(CheckboxModel.DISABLED_OPACITY, cbDisabled.getAlpha(), 0.001f);
        cbDisabled.setChecked(false);
        assertTrue(cbDisabled.isChecked());

        assertFalse(cbInherited.isEnabled());
        assertEquals(CheckboxModel.DISABLED_OPACITY, cbInherited.getAlpha(), 0.001f);

        assertEquals(0f, cbNegOpacity.getAlpha(), 0.001f);
        assertTrue(host.events.isEmpty());
    }

    @Test
    public void defersToFrameLayoutWhenVisualChildrenExistAndIgnoresNonVisualChildren() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(ctx);

        final TestScene s1 = new TestScene(10, 1L, 1)
                .node(2, 1, 0f, 0f, 24f, 24f)
                .node(3, 2, 0f, 0f, 8f, 8f)
                .node(4, 2, 0f, 0f, 8f, 8f)
                .node(5, 2, 0f, 0f, 8f, 8f)
                .boxKind(3, NvRuntimeAbi.BOX_KIND_NONE)
                .inline(4)
                .overlay(5, 0f, 0f, 8f, 8f, 0, 0, 0);
        s1.table(NvCheckboxTables.Checkbox.KEY, NvCheckboxTables.Checkbox.WORDS, false)
                .set(2, NvCheckboxTables.Checkbox.STATE, CheckboxState.CHECKED);
        s1.primary(2, 0);
        r.apply(s1.reader(), host);
        assertTrue(r.viewOf(s1.id(2)) instanceof CheckBox);

        final TestScene s2 = new TestScene(10, 2L, 1)
                .node(2, 1, 0f, 0f, 80f, 32f)
                .node(6, 2, 4f, 4f, 60f, 24f);
        s2.table(NvCheckboxTables.Checkbox.KEY, NvCheckboxTables.Checkbox.WORDS, false)
                .set(2, NvCheckboxTables.Checkbox.STATE, CheckboxState.CHECKED);
        s2.table(NvTables.Text.KEY, NvTables.Text.WORDS, false)
                .set(6, NvTables.Text.TEXT, "Custom");
        s2.primary(2, 0);
        r.apply(s2.reader(), host);
        assertTrue(r.viewOf(s2.id(2)) instanceof FrameLayout);
        final View childView = r.viewOf(s2.id(6));
        assertNotNull(childView);
    }

    @Test
    public void indeterminateDrawableScalesDashStrokeWithDensityAndCapsTinyBoxes() {
        final NvCheckboxAndroidComponent.IndeterminateDrawable d1 =
                new NvCheckboxAndroidComponent.IndeterminateDrawable();
        d1.configure(0xFF2563EB, 0xFFFFFFFF, 4f, 1f);
        assertEquals(2.16f, d1.dashStrokeWidthPx(18f), 0.01f);
        assertEquals(3.0f, d1.dashStrokeWidthPx(40f), 0.01f);
        assertEquals(1.0f, d1.dashStrokeWidthPx(4f), 0.01f);

        final NvCheckboxAndroidComponent.IndeterminateDrawable d3 =
                new NvCheckboxAndroidComponent.IndeterminateDrawable();
        d3.configure(0xFF2563EB, 0xFFFFFFFF, 4f, 3f);
        // At 3x density (54px box = 18dp), stroke scales to 3x (6.48px) instead of capping at 3px.
        assertEquals(6.48f, d3.dashStrokeWidthPx(54f), 0.02f);
        assertEquals(9.0f, d3.dashStrokeWidthPx(120f), 0.02f);
        // Tiny box still caps stroke to boxSize * 0.25.
        assertEquals(2.0f, d3.dashStrokeWidthPx(8f), 0.01f);
    }
}
