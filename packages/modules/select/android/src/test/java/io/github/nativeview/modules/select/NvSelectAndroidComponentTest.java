package io.github.nativeview.modules.select;

import io.github.nativeview.host.OptionList;
import io.github.nativeview.host.SceneSemantics;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.content.pm.ApplicationInfo;
import android.graphics.drawable.LayerDrawable;
import android.view.View;
import android.widget.AdapterView;
import android.widget.FrameLayout;
import android.widget.Spinner;
import android.widget.SpinnerAdapter;
import android.widget.TextView;
import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.EventRingReader;
import io.github.nativeview.host.EventRingWriter;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.select.generated.NvSelectTables;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
public final class NvSelectAndroidComponentTest {
    private static final class SelectEv {
        final Key64 tableKey;
        final int eventId;
        final int nodeId;
        final int index;

        SelectEv(Key64 tableKey, int eventId, int nodeId, int index) {
            this.tableKey = tableKey;
            this.eventId = eventId;
            this.nodeId = nodeId;
            this.index = index;
        }
    }

    private static final class RecordingHost implements FrameHost {
        final List<SelectEv> events = new ArrayList<>();
        final Map<Integer, byte[]> resources = new HashMap<>();
        final Map<Integer, Key64> resourceKinds = new HashMap<>();
        private Key64 lastKind = Key64.ZERO;

        void putResource(int id, Key64 kind, byte[] bytes) {
            resources.put(id, bytes);
            resourceKinds.put(id, kind);
        }

        @Override
        public int send(EventWriter write) {
            final EventRingWriter w = new EventRingWriter(ByteBuffer.allocate(1024), 1);
            write.write(w);
            final byte[] raw = new byte[w.length()];
            System.arraycopy(w.buffer().array(), 0, raw, 0, raw.length);
            final EventRingReader r = new EventRingReader().attach(raw);
            for (int i = 0; i < r.count(); i++) {
                events.add(new SelectEv(r.table(i), r.event(i), r.node(i), r.payloadU32(i, 0)));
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
            final byte[] bytes = resources.get(id);
            if (bytes == null) {
                lastKind = Key64.ZERO;
                return null;
            }
            lastKind = resourceKinds.getOrDefault(id, Key64.ZERO);
            return ByteBuffer.wrap(bytes);
        }

        @Override
        public Key64 resourceKind() {
            return lastKind;
        }
    }

    private static NvSceneRenderer renderer(Context ctx) {
        final NvAndroidComponentRegistry reg = new NvAndroidComponentRegistry()
                .register(new NvSelectAndroidComponent());
        return new NvSceneRenderer(ctx, new FrameLayout(ctx), 1f, reg);
    }

    /** A `nv.select` row with `labels` (one per line), `placeholder`, and `selected`, its text in one slab. */
    private static LeafMeasure.Input selectLeaf(String labels, String placeholder, int selected, float fontSize) {
        final byte[] l = labels.getBytes(StandardCharsets.UTF_8);
        final byte[] p = placeholder.getBytes(StandardCharsets.UTF_8);
        final byte[] slab = new byte[l.length + p.length];
        System.arraycopy(l, 0, slab, 0, l.length);
        System.arraycopy(p, 0, slab, l.length, p.length);
        final int[] row = new int[NvSelectTables.Select.WORDS];
        row[NvSelectTables.Select.SIZING_LABELS.word] = 0;
        row[NvSelectTables.Select.SIZING_LABELS.word + 1] = l.length;
        row[NvSelectTables.Select.PLACEHOLDER.word] = l.length;
        row[NvSelectTables.Select.PLACEHOLDER.word + 1] = p.length;
        row[NvSelectTables.Select.SELECTED_INDEX.word] = selected;
        final LeafMeasure.Input in = new LeafMeasure.Input();
        in.set(2, fontSize > 0f ? NvRuntimeAbi.LEAF_MEASURE_FONT_SIZE_EXPLICIT : 0, Float.NaN, Float.NaN,
                Float.NaN, Float.NaN, NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT, NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT,
                0f, 0f, 0f, Float.NaN, fontSize, 400, row, ByteBuffer.wrap(slab));
        return in;
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    public void measuresTheRealSpinnerTriggerOnTheUiThreadAndFallsBackAtItsHeightElsewhere() throws Exception {
        final Context ctx = RuntimeEnvironment.getApplication();
        final NvSelectAndroidComponent comp = new NvSelectAndroidComponent();
        final float[] wh = new float[2];

        // UI thread + Context: the probe Spinner sizes the leaf, never below the policy box.
        final LeafMeasure.Input shortLabels = selectLeaf("A\nB", "", 0, 0f);
        assertTrue(comp.measureLeaf(ctx, 1f, 1f, null, shortLabels, wh));
        assertTrue(wh[1] >= SelectModel.defaultHeightDp());
        assertTrue(wh[0] >= SelectModel.minWidthDp());
        final float shortH = wh[1];

        // A longer label widens the trigger: the widest row the adapter shows, not the selected one.
        final LeafMeasure.Input longLabels = selectLeaf("A\nA much longer option label than the minimum width", "", 0, 0f);
        assertTrue(comp.measureLeaf(ctx, 1f, 1f, null, longLabels, wh));
        final float longW = wh[0];
        assertTrue(longW > SelectModel.minWidthDp());
        // The placeholder only sizes an unselected trigger.
        final String longPlaceholder = "Choose one of the many available options please";
        assertTrue(comp.measureLeaf(ctx, 1f, 1f, null, selectLeaf("A\nB", longPlaceholder, -1, 0f), wh));
        final float placeholderW = wh[0];
        assertTrue(placeholderW > SelectModel.minWidthDp());
        assertTrue(comp.measureLeaf(ctx, 1f, 1f, null, selectLeaf("A\nB", longPlaceholder, 1, 0f), wh));
        assertTrue(wh[0] < placeholderW);

        // MinContent shrinks to the policy minimum width.
        longLabels.availWidthKind = NvRuntimeAbi.AVAIL_SPACE_MIN_CONTENT;
        assertTrue(comp.measureLeaf(ctx, 1f, 1f, null, longLabels, wh));
        assertEquals(SelectModel.minWidthDp(), wh[0], 0.01f);

        // A large authored font grows the real control past the policy height.
        assertTrue(comp.measureLeaf(ctx, 1f, 1f, null, selectLeaf("A\nB", "", 0, 60f), wh));
        final float tallH = wh[1];
        assertTrue(tallH > shortH);
        assertTrue(tallH > SelectModel.defaultHeightDp());

        // Off the UI thread (and without a Context) the shared content measure runs at the last
        // native height a probe reported (the large-font one).
        final float[] off = new float[2];
        final boolean[] measured = new boolean[1];
        final Thread worker = new Thread(() -> measured[0] =
                comp.measureLeaf(ctx, 2f, 1f, null, selectLeaf("A\nB", "", 0, 0f), off));
        worker.start();
        worker.join();
        assertTrue(measured[0]);
        assertEquals(tallH, off[1], 0.01f);
        assertTrue(comp.measureLeaf(null, 1f, 1f, null, selectLeaf("A\nB", "", 0, 0f), off));
        assertEquals(tallH, off[1], 0.01f);
        // A fresh component without any probe falls back to the policy height.
        assertTrue(new NvSelectAndroidComponent().measureLeaf(null, 1f, 1f, null, shortLabels, off));
        assertEquals(SelectModel.defaultHeightDp(), off[1], 0.01f);

        // Visual children defer on every path.
        shortLabels.flags = NvRuntimeAbi.LEAF_MEASURE_HAS_VISUAL_CHILDREN;
        assertFalse(comp.measureLeaf(ctx, 1f, 1f, null, shortLabels, wh));
        assertFalse(comp.measureLeaf(null, 1f, 1f, null, shortLabels, wh));
    }

    @Test
    public void optionsCodecRoundTripAndStrictRejectionOfMalformedWords() {
        final List<OptionList.Option> opts = Arrays.asList(
                new OptionList.Option("a", "Alpha", false),
                new OptionList.Option("b", "Beta", true),
                new OptionList.Option("c", "\u0393\u03AC\u03BC\u03BC\u03B1", false));
        final byte[] encoded = SelectModel.encodeOptions(opts);
        assertNotNull(encoded);
        final List<OptionList.Option> decoded = SelectModel.decodeOptions(encoded);
        assertEquals(opts, decoded);

        // Empty list encodes to 1 word [0].
        final byte[] empty = SelectModel.encodeOptions(new ArrayList<>());
        assertEquals(4, empty.length);
        assertTrue(SelectModel.decodeOptions(empty).isEmpty());

        // Reject null / empty / non-4-byte-aligned / trailing words / bad flags / bad pad / bad UTF-8.
        assertNull(SelectModel.decodeOptions((byte[]) null));
        assertNull(SelectModel.decodeOptions(new byte[0]));
        assertNull(SelectModel.decodeOptions(new byte[3]));

        final byte[] badFlags = encoded.clone();
        ByteBuffer.wrap(badFlags).order(ByteOrder.LITTLE_ENDIAN).putInt(4, 0b10);
        assertNull(SelectModel.decodeOptions(badFlags));

        final byte[] badPad = encoded.clone();
        // word 0 = count, word 1 = flags, word 2 = value_len(1), word 3 = 'a' + 3 zero pad bytes
        badPad[13] = 0x55;
        assertNull(SelectModel.decodeOptions(badPad));

        final byte[] badUtf8 = encoded.clone();
        badUtf8[12] = (byte) 0xFF;
        assertNull(SelectModel.decodeOptions(badUtf8));

        final byte[] extraWord = Arrays.copyOf(encoded, encoded.length + 4);
        assertNull(SelectModel.decodeOptions(extraWord));

        final byte[] truncated = Arrays.copyOf(encoded, encoded.length - 4);
        assertNull(SelectModel.decodeOptions(truncated));
    }

    @Test
    public void mountsSpinnerHandlesPlaceholderDisabledOptionsAndControlledSnapback() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(ctx);

        final byte[] optBytes = SelectModel.encodeOptions(Arrays.asList(
                new OptionList.Option("us", "United States", false),
                new OptionList.Option("ca", "Canada", true),
                new OptionList.Option("de", "Germany", false)));
        host.putResource(10, NvSelectTables.Select.OPTIONS_RESOURCE_KIND, optBytes);

        final TestScene s = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 180f, 36f);
        s.table(NvSelectTables.Select.KEY, NvSelectTables.Select.WORDS, false)
                .set(2, NvSelectTables.Select.OPTIONS, 10)
                .set(2, NvSelectTables.Select.SELECTED_INDEX, -1)
                .set(2, NvSelectTables.Select.PLACEHOLDER, "Choose country")
                .set(2, NvSelectTables.Select.LABEL, "Country");
        s.primary(2, 0);

        r.apply(s.reader(), host);

        final Spinner sp = (Spinner) r.viewOf(s.id(2));
        assertNotNull(sp);
        assertEquals("Country", sp.getContentDescription());
        assertTrue("programmatic sync emits zero events", host.events.isEmpty());

        final SpinnerAdapter rawAdapter = sp.getAdapter();
        assertTrue(rawAdapter instanceof SelectAdapter);
        final SelectAdapter adapter = (SelectAdapter) rawAdapter;
        // Placeholder at 0 + 3 options = 4 rows.
        assertEquals(4, adapter.getCount());
        assertEquals(0, sp.getSelectedItemPosition());
        assertFalse(adapter.areAllItemsEnabled());
        assertFalse("placeholder disabled", adapter.isEnabled(0));
        assertTrue("option 0 enabled", adapter.isEnabled(1));
        assertFalse("option 1 disabled", adapter.isEnabled(2));
        assertTrue("option 2 enabled", adapter.isEnabled(3));

        final TextView triggerView = (TextView) adapter.getView(0, null, sp);
        assertEquals("Choose country", triggerView.getText().toString());

        final AdapterView.OnItemSelectedListener listener = sp.getOnItemSelectedListener();
        assertNotNull(listener);

        // Selecting disabled option (adapter pos 2 -> option 1) emits 0 events and snaps back to 0.
        sp.setSelection(2, false);
        listener.onItemSelected(sp, null, 2, 2L);
        assertTrue("disabled option emits no event", host.events.isEmpty());
        assertEquals("snapped back to placeholder pos 0", 0, sp.getSelectedItemPosition());

        // Selecting enabled option (adapter pos 3 -> option 2) emits CHANGE(2) and snaps back when uncontrolled.
        sp.setSelection(3, false);
        listener.onItemSelected(sp, null, 3, 3L);
        assertEquals(1, host.events.size());
        assertEquals(NvSelectTables.Select.KEY, host.events.get(0).tableKey);
        assertEquals(NvSelectTables.Select.Event.CHANGE, host.events.get(0).eventId);
        assertEquals(s.id(2), host.events.get(0).nodeId);
        assertEquals(2, host.events.get(0).index);
        assertEquals("controlled snapback restores pos 0", 0, sp.getSelectedItemPosition());

        // Sync frame advancing selected_index = 2 drops placeholder row -> count = 3, selected pos = 2.
        host.events.clear();
        final TestScene s2 = new TestScene(8, 2L, 1)
                .node(2, 1, 0f, 0f, 180f, 36f);
        s2.table(NvSelectTables.Select.KEY, NvSelectTables.Select.WORDS, false)
                .set(2, NvSelectTables.Select.OPTIONS, 10)
                .set(2, NvSelectTables.Select.SELECTED_INDEX, 2)
                .set(2, NvSelectTables.Select.PLACEHOLDER, "Choose country");
        s2.primary(2, 0);
        r.apply(s2.reader(), host);

        assertEquals(3, adapter.getCount());
        assertEquals(2, sp.getSelectedItemPosition());
        assertEquals("Germany", ((TextView) adapter.getView(2, null, sp)).getText().toString());
        assertTrue(host.events.isEmpty());
    }

    @Test
    public void honorsRtlDisabledOpacityAndDefersVisualChildrenToFrameLayout() {
        final Context ctx = RuntimeEnvironment.getApplication();
        ctx.getApplicationInfo().flags |= ApplicationInfo.FLAG_SUPPORTS_RTL;
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(ctx);

        final byte[] optBytes = SelectModel.encodeOptions(Arrays.asList(
                new OptionList.Option("x", "One", false)));
        host.putResource(11, NvSelectTables.Select.OPTIONS_RESOURCE_KIND, optBytes);

        final TestScene s = new TestScene(10, 1L, 1)
                .node(2, 1, 0f, 0f, 180f, 36f)
                .node(3, 1, 0f, 44f, 180f, 36f)
                .node(4, 1, 0f, 88f, 180f, 36f)
                .node(5, 4, 0f, 0f, 80f, 24f)
                .layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL);
        final PackedTable tbl = s.table(NvSelectTables.Select.KEY, NvSelectTables.Select.WORDS, false);
        tbl.set(2, NvSelectTables.Select.OPTIONS, 11)
                .set(2, NvSelectTables.Select.SELECTED_INDEX, 0);
        tbl.set(3, NvSelectTables.Select.OPTIONS, 11)
                .set(3, NvSelectTables.Select.SELECTED_INDEX, 0)
                .set(3, NvSelectTables.Select.DISABLED, true);
        tbl.set(4, NvSelectTables.Select.OPTIONS, 11)
                .set(4, NvSelectTables.Select.SELECTED_INDEX, 0);
        s.table(NvTables.Text.KEY, NvTables.Text.WORDS, false)
                .set(5, NvTables.Text.TEXT, "CustomSelectChild");
        s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false)
                .set(2, NvTables.Visual.OPACITY, -0.5f);
        s.primary(2, 0).primary(3, 0).primary(4, 0);

        r.apply(s.reader(), host);

        final Spinner rtlSp = (Spinner) r.viewOf(s.id(2));
        final Spinner disabledSp = (Spinner) r.viewOf(s.id(3));
        final View deferred = r.viewOf(s.id(4));

        assertEquals(View.LAYOUT_DIRECTION_RTL, rtlSp.getLayoutDirection());
        assertEquals("negative Visual.opacity clamped to 0", 0f, rtlSp.getAlpha(), 0.001f);
        assertFalse(disabledSp.isEnabled());
        assertEquals(SelectModel.DISABLED_OPACITY, disabledSp.getAlpha(), 0.001f);
        assertTrue("visual child defers to FrameLayout", deferred instanceof FrameLayout);
    }

    @Test
    public void handlesPressCoexistenceDirtyResourceMutationEmptyOptionsOobAndAncestorDisabled() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(ctx);

        final byte[] v1 = SelectModel.encodeOptions(Arrays.asList(
                new OptionList.Option("a", "Alpha", false),
                new OptionList.Option("b", "Beta", false)));
        host.putResource(20, NvSelectTables.Select.OPTIONS_RESOURCE_KIND, v1);

        final TestScene s1 = new TestScene(12, 1L, 1)
                .node(2, 1, 0f, 0f, 180f, 36f)
                .node(3, 1, 0f, 44f, 180f, 36f)
                .node(4, 1, 0f, 88f, 200f, 44f)
                .node(5, 4, 4f, 92f, 180f, 36f);
        final PackedTable selTbl = s1.table(NvSelectTables.Select.KEY, NvSelectTables.Select.WORDS, false);
        selTbl.set(2, NvSelectTables.Select.OPTIONS, 20)
                .set(2, NvSelectTables.Select.SELECTED_INDEX, 99) // OOB -> placeholder
                .set(2, NvSelectTables.Select.PLACEHOLDER, "Fallback");
        selTbl.set(3, NvSelectTables.Select.OPTIONS, 0) // empty options
                .set(3, NvSelectTables.Select.SELECTED_INDEX, 0)
                .set(3, NvSelectTables.Select.PLACEHOLDER, "Empty");
        selTbl.set(5, NvSelectTables.Select.OPTIONS, 20)
                .set(5, NvSelectTables.Select.SELECTED_INDEX, 0);
        // Attach PRESS listener on Spinner (must NOT crash with AdapterView.setOnClickListener).
        final PackedTable interTbl = s1.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS, false);
        s1.setEvents(interTbl, 2, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS);
        interTbl.set(4, NvTables.Interaction.DISABLED, true);
        // Verify BACKGROUND_FILL suppresses isExplicitZeroRadius.
        s1.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false)
                .set(2, NvTables.Visual.BORDER_RADIUS, 0f)
                .set(2, NvTables.Visual.BACKGROUND_FILL, 77);
        s1.primary(2, 0).primary(3, 0).primary(5, 0);

        r.apply(s1.reader(), host);

        final Spinner spPress = (Spinner) r.viewOf(s1.id(2));
        final Spinner spEmpty = (Spinner) r.viewOf(s1.id(3));
        final Spinner spAncDis = (Spinner) r.viewOf(s1.id(5));
        assertNotNull(spPress);
        assertTrue("layered background carries chevron drawable", spPress.getBackground() instanceof LayerDrawable);
        assertEquals("OOB selected_index falls back to placeholder row", 0, spPress.getSelectedItemPosition());
        assertEquals("Fallback", spPress.getAdapter().getItem(0));
        assertEquals("empty options shows single placeholder row", 1, spEmpty.getAdapter().getCount());
        assertFalse("ancestor Interaction.disabled disables child Spinner", spAncDis.isEnabled());

        final io.github.nativeview.host.TableReader visReader = s1.reader().findTable(NvTables.Visual.KEY);
        final int vr2 = s1.reader().rowOf(visReader, 2);
        assertFalse(
                "BACKGROUND_FILL != 0 must not be treated as explicit zero radius",
                SceneSemantics.isExplicitZeroRadius(visReader, vr2, false, false, false));

        // Delta frame mutates resource 20 in-place via dirtyResources without dirtying node 2.
        final byte[] v2 = SelectModel.encodeOptions(Arrays.asList(
                new OptionList.Option("x", "UpdatedOne", false),
                new OptionList.Option("y", "UpdatedTwo", false),
                new OptionList.Option("z", "UpdatedThree", false)));
        host.putResource(20, NvSelectTables.Select.OPTIONS_RESOURCE_KIND, v2);
        final TestScene s2 = new TestScene(12, 2L, 1)
                .node(2, 1, 0f, 0f, 180f, 36f)
                .node(3, 1, 0f, 44f, 180f, 36f)
                .node(4, 1, 0f, 88f, 200f, 44f)
                .node(5, 4, 4f, 92f, 180f, 36f);
        final PackedTable selTbl2 = s2.table(NvSelectTables.Select.KEY, NvSelectTables.Select.WORDS, false);
        selTbl2.set(2, NvSelectTables.Select.OPTIONS, 20)
                .set(2, NvSelectTables.Select.SELECTED_INDEX, 1)
                .set(2, NvSelectTables.Select.PLACEHOLDER, "Fallback");
        selTbl2.set(3, NvSelectTables.Select.OPTIONS, 0)
                .set(3, NvSelectTables.Select.SELECTED_INDEX, 0)
                .set(3, NvSelectTables.Select.PLACEHOLDER, "Empty");
        selTbl2.set(5, NvSelectTables.Select.OPTIONS, 20)
                .set(5, NvSelectTables.Select.SELECTED_INDEX, 0);
        s2.primary(2, 0).primary(3, 0).primary(5, 0);
        s2.getDirtyResources().add(20);
        r.apply(s2.reader(), host);

        assertEquals(3, spPress.getAdapter().getCount());
        assertEquals("UpdatedTwo", spPress.getAdapter().getItem(1));
    }
}
