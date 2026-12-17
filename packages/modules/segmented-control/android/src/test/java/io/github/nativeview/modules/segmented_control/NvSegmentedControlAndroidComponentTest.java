package io.github.nativeview.modules.segmented_control;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.content.pm.ApplicationInfo;
import android.os.Looper;
import android.view.View;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.RadioButton;

import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.EventRingReader;
import io.github.nativeview.host.EventRingWriter;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.segmented_control.generated.NvSegmentedControlTables;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.Shadows;
import org.robolectric.annotation.Config;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
public final class NvSegmentedControlAndroidComponentTest {
    private static final class SegEv {
        final Key64 tableKey;
        final int eventId;
        final int nodeId;
        final int index;

        SegEv(Key64 tableKey, int eventId, int nodeId, int index) {
            this.tableKey = tableKey;
            this.eventId = eventId;
            this.nodeId = nodeId;
            this.index = index;
        }
    }

    private static final class RecordingHost implements FrameHost {
        final List<SegEv> events = new ArrayList<>();
        final Map<Integer, byte[]> resources = new HashMap<>();
        Key64 lastKind = Key64.ZERO;

        void putOptions(int id, byte[] bytes) {
            resources.put(id, bytes);
        }

        @Override
        public int send(EventWriter write) {
            final EventRingWriter w = new EventRingWriter(ByteBuffer.allocate(1024), 1);
            write.write(w);
            final byte[] raw = new byte[w.length()];
            System.arraycopy(w.buffer().array(), 0, raw, 0, raw.length);
            final EventRingReader r = new EventRingReader().attach(raw);
            for (int i = 0; i < r.count(); i++) {
                events.add(new SegEv(r.table(i), r.event(i), r.node(i), r.payloadU32(i, 0)));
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
            final byte[] b = resources.get(id);
            if (b == null) {
                lastKind = Key64.ZERO;
                return null;
            }
            lastKind = NvSegmentedControlTables.SegmentedControl.OPTIONS_RESOURCE_KIND;
            return ByteBuffer.wrap(b);
        }

        @Override
        public Key64 resourceKind() {
            return lastKind;
        }
    }

    private static NvSceneRenderer renderer(Activity activity, NvSegmentedControlAndroidComponent comp) {
        final FrameLayout root = new FrameLayout(activity);
        activity.setContentView(root);
        final NvAndroidComponentRegistry reg = new NvAndroidComponentRegistry().register(comp);
        return new NvSceneRenderer(activity, root, 1f, reg);
    }

    @Test
    public void optionsCodecAndMeasureLeafEnforceValidationAndPolicyGeometry() {
        final List<SegmentedControlModel.Option> items = Arrays.asList(
                new SegmentedControlModel.Option("day", "Day", false),
                new SegmentedControlModel.Option("week", "Week", true),
                new SegmentedControlModel.Option("month", "Month", false));
        final byte[] encoded = SegmentedControlModel.encodeOptions(items);
        assertNotNull(encoded);
        assertEquals(items, SegmentedControlModel.decodeOptions(encoded));
        assertTrue(SegmentedControlModel.decodeOptions(SegmentedControlModel.encodeOptions(Collections.emptyList())).isEmpty());
        assertNull(SegmentedControlModel.decodeOptions(new byte[0]));
        assertNull(SegmentedControlModel.decodeOptions(new byte[3]));
        assertNull(SegmentedControlModel.decodeOptions(new byte[8]));

        // Malformed option buffers: count > 32, unknown flags, non-zero padding, invalid UTF-8, truncated.
        final byte[] tooMany = ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(33).array();
        assertNull(SegmentedControlModel.decodeOptions(tooMany));
        final byte[] badFlags = encoded.clone();
        badFlags[4] = 0x02;
        assertNull(SegmentedControlModel.decodeOptions(badFlags));
        final byte[] badPad = SegmentedControlModel.encodeOptions(
                Collections.singletonList(new SegmentedControlModel.Option("a", "A", false)));
        badPad[13] = 0x7F; // non-zero trailing pad byte after 1-byte value "a"
        assertNull(SegmentedControlModel.decodeOptions(badPad));
        final byte[] badUtf8 = SegmentedControlModel.encodeOptions(
                Collections.singletonList(new SegmentedControlModel.Option("a", "A", false)));
        badUtf8[12] = (byte) 0xFF; // invalid UTF-8 lead byte
        assertNull(SegmentedControlModel.decodeOptions(badUtf8));
        assertNull(SegmentedControlModel.decodeOptions(Arrays.copyOf(encoded, encoded.length - 4)));

        final LeafMeasure.Input in = new LeafMeasure.Input();
        in.set(2, 0, Float.NaN, Float.NaN, Float.NaN, Float.NaN,
                NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT, NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT,
                0f, 0f, 0f, Float.NaN, 13f, 500, null, null);
        final float[] wh = new float[2];
        assertTrue(SegmentedControlModel.measureLeaf(in, 3, 40f, wh));
        assertEquals(3f * 64f + 4f, wh[0], 0.01f);
        assertEquals(32f, wh[1], 0.01f);

        // Visual children must defer cleanly in both model and component measureLeaf.
        in.flags = NvRuntimeAbi.LEAF_MEASURE_HAS_VISUAL_CHILDREN;
        assertFalse(SegmentedControlModel.measureLeaf(in, 3, 40f, wh));
        assertFalse(SegmentedControlModel.measureLeaf(null, in, wh));
    }

    @SuppressWarnings("deprecation")
    @Test
    public void mountsSegmentsEmitsChangeSkipsNoOpAndDisabledSetsA11yAndFocusFlags() {
        final Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
        activity.getApplicationInfo().flags |= ApplicationInfo.FLAG_SUPPORTS_RTL;
        final RecordingHost host = new RecordingHost();
        final byte[] optBytes = SegmentedControlModel.encodeOptions(Arrays.asList(
                new SegmentedControlModel.Option("day", "Day", false),
                new SegmentedControlModel.Option("week", "Week", true),
                new SegmentedControlModel.Option("month", "Month", false)));
        host.putOptions(10, optBytes);

        final NvSegmentedControlAndroidComponent comp = new NvSegmentedControlAndroidComponent();
        final NvSceneRenderer r = renderer(activity, comp);

        final TestScene s = new TestScene(14, 1L, 1)
                .node(2, 1, 0f, 0f, 240f, 36f)
                .node(3, 1, 0f, 44f, 240f, 36f)
                .node(4, 3, 4f, 4f, 60f, 24f)
                .node(5, 1, 0f, 88f, 240f, 36f)
                .layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL);
        s.table(NvSegmentedControlTables.SegmentedControl.KEY, NvSegmentedControlTables.SegmentedControl.WORDS, false)
                .set(2, NvSegmentedControlTables.SegmentedControl.OPTIONS, 10)
                .set(2, NvSegmentedControlTables.SegmentedControl.SELECTED_INDEX, 0)
                .set(2, NvSegmentedControlTables.SegmentedControl.LABEL, "Time range")
                .set(2, NvSegmentedControlTables.SegmentedControl.TINT, 0xFFEB6325)
                .set(3, NvSegmentedControlTables.SegmentedControl.OPTIONS, 10)
                .set(3, NvSegmentedControlTables.SegmentedControl.SELECTED_INDEX, 0)
                .set(5, NvSegmentedControlTables.SegmentedControl.OPTIONS, 10)
                .set(5, NvSegmentedControlTables.SegmentedControl.SELECTED_INDEX, -1);
        s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false)
                .set(2, NvTables.Visual.COLOR_SCHEME, NvTables.Values.ColorSchemeHint.DARK);
        s.primary(2, 0).primary(3, 0).primary(5, 0);

        r.apply(s.reader(), host);

        final LinearLayout row = (LinearLayout) r.viewOf(s.id(2));
        assertNotNull(row);
        assertEquals(3, row.getChildCount());
        assertEquals(View.LAYOUT_DIRECTION_RTL, row.getLayoutDirection());
        assertEquals("Time range", row.getContentDescription());
        assertFalse(row.isFocusableInTouchMode());

        final Button b0 = (Button) row.getChildAt(0);
        final Button b1 = (Button) row.getChildAt(1);
        final Button b2 = (Button) row.getChildAt(2);
        assertEquals("Day", b0.getText().toString());
        assertEquals("Week", b1.getText().toString());
        assertEquals("Month", b2.getText().toString());
        assertTrue(b0.isSelected());
        assertFalse(b1.isEnabled());
        assertFalse(b0.isFocusableInTouchMode());
        assertFalse(b2.isFocusableInTouchMode());

        // Accessibility radio / checked metadata.
        final AccessibilityNodeInfo info0 = AccessibilityNodeInfo.obtain();
        b0.onInitializeAccessibilityNodeInfo(info0);
        assertEquals(RadioButton.class.getName(), info0.getClassName());
        assertTrue(info0.isCheckable());
        assertTrue(info0.isChecked());

        final AccessibilityNodeInfo info2 = AccessibilityNodeInfo.obtain();
        b2.onInitializeAccessibilityNodeInfo(info2);
        assertTrue(info2.isCheckable());
        assertFalse(info2.isChecked());

        // Clicking already-selected segment 0 -> no-op.
        b0.performClick();
        assertTrue(host.events.isEmpty());

        // Clicking disabled segment 1 -> rejected.
        b1.performClick();
        assertTrue(host.events.isEmpty());

        // Clicking enabled unselected segment 2 -> emits CHANGE(2).
        b2.performClick();
        assertEquals(1, host.events.size());
        assertEquals(NvSegmentedControlTables.SegmentedControl.KEY, host.events.get(0).tableKey);
        assertEquals(NvSegmentedControlTables.SegmentedControl.Event.CHANGE, host.events.get(0).eventId);
        assertEquals(s.id(2), host.events.get(0).nodeId);
        assertEquals(2, SegmentedControlModel.decodeSegmentIndex(host.events.get(0).index));

        // Node 5 with selectedIndex == -1 renders non-empty options with none selected.
        final LinearLayout unselRow = (LinearLayout) r.viewOf(s.id(5));
        assertEquals(3, unselRow.getChildCount());
        assertFalse(unselRow.getChildAt(0).isSelected());
        assertFalse(unselRow.getChildAt(2).isSelected());

        // Focus transitions across child segment buttons emit focus once, zero sibling churn, and blur once.
        host.events.clear();
        assertTrue(b0.requestFocus());
        Shadows.shadowOf(Looper.getMainLooper()).idle();
        assertEquals(1, host.events.size());
        assertEquals(NvAbi.INTERACTION_EVENT_FOCUS, host.events.get(0).eventId);
        assertEquals(s.id(2), host.events.get(0).nodeId);
        assertTrue(b2.requestFocus());
        Shadows.shadowOf(Looper.getMainLooper()).idle();
        assertEquals("sibling segment focus must not emit redundant blur/focus", 1, host.events.size());
        assertTrue(unselRow.getChildAt(0).requestFocus());
        Shadows.shadowOf(Looper.getMainLooper()).idle();
        assertEquals(3, host.events.size());
        assertEquals(NvAbi.INTERACTION_EVENT_FOCUS, host.events.get(1).eventId);
        assertEquals(s.id(5), host.events.get(1).nodeId);
        assertEquals(NvAbi.INTERACTION_EVENT_BLUR, host.events.get(2).eventId);
        assertEquals(s.id(2), host.events.get(2).nodeId);

        // Node 3 with visual child defers to FrameLayout and does not own native pointer.
        final View deferred = r.viewOf(s.id(3));
        assertTrue(deferred instanceof FrameLayout);
        assertTrue(comp.ownsNativePointer(row, NvSegmentedControlAndroidComponent.SUBTAG_CONTROL));
        row.setEnabled(false);
        assertFalse(comp.ownsNativePointer(row, NvSegmentedControlAndroidComponent.SUBTAG_CONTROL));
        row.setEnabled(true);
        assertFalse(comp.ownsNativePointer(deferred, NvSegmentedControlAndroidComponent.SUBTAG_CONTAINER));

        // measureLeaf sizes from the row's `sizing_labels` (3 segments at the minimum width without a
        // text measurer); visual children defer.
        final byte[] labelSlab = "Day\nWeek\nMonth".getBytes(java.nio.charset.StandardCharsets.UTF_8);
        final int[] rowWords = new int[NvSegmentedControlTables.SegmentedControl.WORDS];
        rowWords[NvSegmentedControlTables.SegmentedControl.SIZING_LABELS.word] = 0;
        rowWords[NvSegmentedControlTables.SegmentedControl.SIZING_LABELS.word + 1] = labelSlab.length;
        final LeafMeasure.Input in = new LeafMeasure.Input();
        in.set(s.id(2), 0, Float.NaN, Float.NaN, Float.NaN, Float.NaN,
                NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT, NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT,
                0f, 0f, 0f, Float.NaN, 13f, 500, rowWords, java.nio.ByteBuffer.wrap(labelSlab));
        final float[] outWh = new float[2];
        assertTrue(comp.measureLeaf(activity, 1f, 1f, null, in, outWh));
        assertEquals(3f * 64f + 4f, outWh[0], 0.01f);
        assertEquals(32f, outWh[1], 0.01f);
        // A text measurer widens each segment to the widest label plus padding.
        assertTrue(comp.measureLeaf(activity, 1f, 1f,
                (text, size, weight, maxWidth, out) -> { out[0] = text.length() * 20f; out[1] = 16f; }, in, outWh));
        assertEquals(3f * (100f + 24f) + 4f, outWh[0], 0.01f);
        in.flags = NvRuntimeAbi.LEAF_MEASURE_HAS_VISUAL_CHILDREN;
        assertFalse(comp.measureLeaf(activity, 1f, 1f, null, in, outWh));
    }
}
