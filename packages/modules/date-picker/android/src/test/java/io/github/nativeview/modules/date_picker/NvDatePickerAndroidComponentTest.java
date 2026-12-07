package io.github.nativeview.modules.date_picker;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.app.DatePickerDialog;
import android.content.pm.ApplicationInfo;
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
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.date_picker.generated.NvDatePickerTables;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.TimeZone;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowDialog;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
public final class NvDatePickerAndroidComponentTest {
    private static final class DateEv {
        final Key64 tableKey;
        final int eventId;
        final int nodeId;
        final int packed;

        DateEv(Key64 tableKey, int eventId, int nodeId, int packed) {
            this.tableKey = tableKey;
            this.eventId = eventId;
            this.nodeId = nodeId;
            this.packed = packed;
        }
    }

    private static final class RecordingHost implements FrameHost {
        final List<DateEv> events = new ArrayList<>();

        @Override
        public int send(EventWriter write) {
            final EventRingWriter w = new EventRingWriter(ByteBuffer.allocate(1024), 1);
            write.write(w);
            final byte[] raw = new byte[w.length()];
            System.arraycopy(w.buffer().array(), 0, raw, 0, raw.length);
            final EventRingReader r = new EventRingReader().attach(raw);
            for (int i = 0; i < r.count(); i++) {
                events.add(new DateEv(r.table(i), r.event(i), r.node(i), r.payloadU32(i, 0)));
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

    private static NvSceneRenderer renderer(Activity activity) {
        final NvAndroidComponentRegistry reg = new NvAndroidComponentRegistry()
                .register(new NvDatePickerAndroidComponent());
        return new NvSceneRenderer(activity, new FrameLayout(activity), 1f, reg);
    }

    @Test
    public void calendarHelpersBoundsIsoAndUtcEpochSurviveNonUtcTimezones() {
        assertTrue(DatePickerModel.isLeapYear(2024));
        assertFalse(DatePickerModel.isLeapYear(1900));
        assertTrue(DatePickerModel.isLeapYear(2000));
        assertEquals(29, DatePickerModel.daysInMonth(2024, 2));
        assertEquals(28, DatePickerModel.daysInMonth(2026, 2));
        assertEquals(20240229, DatePickerModel.packDate(2024, 2, 29));
        assertEquals(DatePickerModel.DATE_NONE, DatePickerModel.packDate(2026, 2, 29));
        assertEquals("2026-12-07", DatePickerModel.formatIsoDate(20261207));
        assertNull(DatePickerModel.formatIsoDate(DatePickerModel.DATE_NONE));
        assertEquals(20261207, DatePickerModel.parseIsoDate("2026-12-07"));
        assertEquals(DatePickerModel.DATE_NONE, DatePickerModel.parseIsoDate("2026-02-29"));

        final int[] swapped = DatePickerModel.normalizeBounds(20261231, 20260101);
        assertEquals(20260101, swapped[0]);
        assertEquals(20261231, swapped[1]);
        assertEquals(20260101, DatePickerModel.clampDate(20250601, 20260101, 20261231));
        assertEquals(20261231, DatePickerModel.clampDate(20270601, 20260101, 20261231));

        // Verify UTC epoch conversion does not shift under negative/positive offset timezones.
        final TimeZone orig = TimeZone.getDefault();
        try {
            TimeZone.setDefault(TimeZone.getTimeZone("America/Los_Angeles"));
            final long msWest = DatePickerModel.toUtcEpochMillis(20260308);
            assertEquals(20260308, DatePickerModel.fromUtcEpochMillis(msWest));
            TimeZone.setDefault(TimeZone.getTimeZone("Pacific/Kiritimati"));
            final long msEast = DatePickerModel.toUtcEpochMillis(20260308);
            assertEquals(msWest, msEast);
            assertEquals(20260308, DatePickerModel.fromUtcEpochMillis(msEast));
        } finally {
            TimeZone.setDefault(orig);
        }
    }

    @Test
    public void mountsButtonOpensDatePickerDialogClampsBoundsAndDispatchesChange() {
        final Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(activity);

        final TestScene s = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 160f, 36f);
        s.table(NvDatePickerTables.DatePicker.KEY, NvDatePickerTables.DatePicker.WORDS, false)
                .set(2, NvDatePickerTables.DatePicker.VALUE, 20260615)
                .set(2, NvDatePickerTables.DatePicker.MIN, 20260601)
                .set(2, NvDatePickerTables.DatePicker.MAX, 20260630)
                .set(2, NvDatePickerTables.DatePicker.PLACEHOLDER, "Select date")
                .set(2, NvDatePickerTables.DatePicker.LABEL, "Appointment");
        s.primary(2, 0);

        r.apply(s.reader(), host);

        final Button btn = (Button) r.viewOf(s.id(2));
        assertNotNull(btn);
        assertEquals("2026-06-15", btn.getText().toString());
        assertEquals("Appointment", btn.getContentDescription());

        // Clicking opens real android.app.DatePickerDialog with synced bounds.
        assertTrue(btn.performClick());
        final DatePickerDialog dialog = (DatePickerDialog) ShadowDialog.getLatestDialog();
        assertNotNull("DatePickerDialog opened", dialog);
        assertTrue(dialog.isShowing());
        assertEquals(2026, dialog.getDatePicker().getYear());
        assertEquals(5, dialog.getDatePicker().getMonth()); // 0-based June
        assertEquals(15, dialog.getDatePicker().getDayOfMonth());
        assertEquals(
                DatePickerModel.toUtcEpochMillis(20260601),
                dialog.getDatePicker().getMinDate());
        assertEquals(
                DatePickerModel.toUtcEpochMillis(20260630),
                dialog.getDatePicker().getMaxDate());

        // Selecting a date outside max clamps to 20260630 and dispatches CHANGE.
        dialog.updateDate(2026, 6, 10); // July 10 -> clamped to June 30
        dialog.onClick(dialog, DatePickerDialog.BUTTON_POSITIVE);
        assertEquals(1, host.events.size());
        assertEquals(NvDatePickerTables.DatePicker.KEY, host.events.get(0).tableKey);
        assertEquals(NvDatePickerTables.DatePicker.Event.CHANGE, host.events.get(0).eventId);
        assertEquals(s.id(2), host.events.get(0).nodeId);
        assertEquals(20260630, host.events.get(0).packed);

        // Detach/unmount dismisses an open dialog cleanly.
        assertTrue(btn.performClick());
        final DatePickerDialog open2 = (DatePickerDialog) ShadowDialog.getLatestDialog();
        assertTrue(open2.isShowing());
        final TestScene emptyScene = new TestScene(8, 2L, 1);
        r.apply(emptyScene.reader(), host);
        assertFalse("unmount dismisses open DatePickerDialog", open2.isShowing());
    }

    @Test
    public void honorsPlaceholderRtlDisabledAndChildDeferral() {
        final Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
        activity.getApplicationInfo().flags |= ApplicationInfo.FLAG_SUPPORTS_RTL;
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(activity);

        final TestScene s = new TestScene(10, 1L, 1)
                .node(2, 1, 0f, 0f, 160f, 36f)
                .node(3, 1, 0f, 44f, 160f, 36f)
                .node(4, 1, 0f, 88f, 160f, 36f)
                .node(5, 4, 0f, 0f, 80f, 24f)
                .layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL);
        final PackedTable tbl =
                s.table(NvDatePickerTables.DatePicker.KEY, NvDatePickerTables.DatePicker.WORDS, false);
        tbl.set(2, NvDatePickerTables.DatePicker.VALUE, DatePickerModel.DATE_NONE)
                .set(2, NvDatePickerTables.DatePicker.PLACEHOLDER, "Pick a date");
        tbl.set(3, NvDatePickerTables.DatePicker.VALUE, 20261207)
                .set(3, NvDatePickerTables.DatePicker.DISABLED, true);
        tbl.set(4, NvDatePickerTables.DatePicker.VALUE, 20261207);
        s.table(NvTables.Text.KEY, NvTables.Text.WORDS, false)
                .set(5, NvTables.Text.TEXT, "CustomDateChild");
        s.primary(2, 0).primary(3, 0).primary(4, 0);

        r.apply(s.reader(), host);

        final Button rtlBtn = (Button) r.viewOf(s.id(2));
        final Button disabledBtn = (Button) r.viewOf(s.id(3));
        final View deferred = r.viewOf(s.id(4));

        assertEquals("Pick a date", rtlBtn.getText().toString());
        assertEquals(View.LAYOUT_DIRECTION_RTL, rtlBtn.getLayoutDirection());
        assertFalse(disabledBtn.isEnabled());
        assertEquals(DatePickerModel.DISABLED_OPACITY, disabledBtn.getAlpha(), 0.001f);
        assertTrue("visual child defers to FrameLayout", deferred instanceof FrameLayout);
    }
}
