package io.github.nativeview.modules.date_picker;

import io.github.nativeview.host.SceneSemantics;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.app.DatePickerDialog;
import android.content.pm.ApplicationInfo;
import android.view.View;
import android.widget.Button;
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
        final FrameLayout root = new FrameLayout(activity);
        activity.setContentView(root);
        final NvAndroidComponentRegistry reg = new NvAndroidComponentRegistry()
                .register(new NvDatePickerAndroidComponent());
        return new NvSceneRenderer(activity, root, 1f, reg);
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
    public void dialogFollowsInheritedSchemeAndKeepsTheUnconfirmedDateAcrossChanges() {
        Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
        activity.setTheme(io.github.nativeview.modules.date_picker.test.R.style.HostLight);
        RecordingHost host = new RecordingHost();
        NvSceneRenderer renderer = renderer(activity);
        TestScene scene = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 200f, 48f)
                .node(3, 2, 0f, 0f, 160f, 36f);
        scene.table(NvDatePickerTables.DatePicker.KEY, NvDatePickerTables.DatePicker.WORDS, false)
                .set(3, NvDatePickerTables.DatePicker.VALUE, 20260615);
        scene.primary(3, 0);
        PackedTable visual = scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false);
        visual.set(2, NvTables.Visual.COLOR_SCHEME, NvTables.Values.ColorSchemeHint.DARK);
        renderer.apply(scene.colorScheme(NvRuntimeAbi.COLOR_SCHEME_DARK).reader(), host);
        assertTrue(renderer.viewOf(scene.id(3)).performClick());
        DatePickerDialog dark = (DatePickerDialog) ShadowDialog.getLatestDialog();
        ControlAppearance.assertTheme(dark.getContext(), true);
        int accent = ControlAppearance.accent(activity);
        assertEquals(0xFF495D92, accent);
        assertNotEquals(accent, ControlAppearance.accent(dark.getContext()));
        dark.updateDate(2026, 5, 23);
        scene.setFrameId(2L);
        scene.setDirty(new int[] {2});
        visual.set(2, NvTables.Visual.COLOR_SCHEME, NvTables.Values.ColorSchemeHint.LIGHT);
        renderer.apply(scene.colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT).reader(), host);
        DatePickerDialog light = (DatePickerDialog) ShadowDialog.getLatestDialog();
        assertFalse(dark.isShowing());
        assertTrue(light.isShowing());
        ControlAppearance.assertTheme(light.getContext(), false);
        assertEquals(accent, ControlAppearance.accent(light.getContext()));
        assertEquals(23, light.getDatePicker().getDayOfMonth());
        assertTrue(host.events.isEmpty());
        light.dismiss();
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
                DatePickerModel.toLocalStartOfDayMillis(20260601),
                dialog.getDatePicker().getMinDate());
        assertEquals(
                DatePickerModel.toLocalEndOfDayMillis(20260630),
                dialog.getDatePicker().getMaxDate());
        assertNotNull("calendar glyph attached as trailing compound drawable", btn.getCompoundDrawablesRelative()[2]);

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

    @Test
    public void pressCoexistenceNonUtcTimezonesOpenDialogBoundShiftsValueZeroAndLifecycleSafety() {
        final TimeZone orig = TimeZone.getDefault();
        try {
            for (String tzId : new String[] {"America/Los_Angeles", "Asia/Tokyo"}) {
                TimeZone.setDefault(TimeZone.getTimeZone(tzId));
                final Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
                final RecordingHost host = new RecordingHost();
                final NvSceneRenderer r = renderer(activity);

                final TestScene s = new TestScene(12, 1L, 1)
                        .node(2, 1, 0f, 0f, 160f, 36f)
                        .node(3, 1, 0f, 44f, 200f, 44f)
                        .node(4, 3, 4f, 48f, 160f, 36f);
                final PackedTable dpTbl =
                        s.table(NvDatePickerTables.DatePicker.KEY, NvDatePickerTables.DatePicker.WORDS, false);
                // value == 0 + inverted min > max -> normalized [20260601, 20260630] and clamped initial date.
                dpTbl.set(2, NvDatePickerTables.DatePicker.VALUE, DatePickerModel.DATE_NONE)
                        .set(2, NvDatePickerTables.DatePicker.MIN, 20260630)
                        .set(2, NvDatePickerTables.DatePicker.MAX, 20260601);
                dpTbl.set(4, NvDatePickerTables.DatePicker.VALUE, 20260615);
                // PRESS attached on DatePicker button must NOT overwrite its dialog click listener.
                final PackedTable interTbl =
                        s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS, false);
                s.setEvents(interTbl, 2, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS);
                interTbl.set(3, NvTables.Interaction.DISABLED, true);
                s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false)
                        .set(2, NvTables.Visual.BORDER_RADIUS, 0f)
                        .set(2, NvTables.Visual.BACKGROUND_FILL, 88);
                s.primary(2, 0).primary(4, 0);

                r.apply(s.reader(), host);

                final io.github.nativeview.host.TableReader visReader = s.reader().findTable(NvTables.Visual.KEY);
                final int vr2 = s.reader().rowOf(visReader, 2);
                assertFalse(
                        "BACKGROUND_FILL != 0 must not be treated as explicit zero radius",
                        SceneSemantics.isExplicitZeroRadius(visReader, vr2, false, false, false));

                final Button ancDisBtn = (Button) r.viewOf(s.id(4));
                assertFalse("ancestor Interaction.disabled disables child DatePicker", ancDisBtn.isEnabled());

                final Button btn = (Button) r.viewOf(s.id(2));
                assertTrue("PRESS listener did not overwrite dialog click listener", btn.performClick());
                final DatePickerDialog dialog = (DatePickerDialog) ShadowDialog.getLatestDialog();
                assertNotNull("dialog opened in " + tzId, dialog);
                assertTrue(dialog.isShowing());
                assertEquals(
                        "local start-of-day min in " + tzId,
                        DatePickerModel.toLocalStartOfDayMillis(20260601),
                        dialog.getDatePicker().getMinDate());
                assertEquals(
                        "local end-of-day max in " + tzId,
                        DatePickerModel.toLocalEndOfDayMillis(20260630),
                        dialog.getDatePicker().getMaxDate());
                // Initial date clamped inside [20260601, 20260630].
                final int initPacked = DatePickerModel.packDate(
                        dialog.getDatePicker().getYear(),
                        dialog.getDatePicker().getMonth() + 1,
                        dialog.getDatePicker().getDayOfMonth());
                assertTrue("value==0 clamped >= min", initPacked >= 20260601);
                assertTrue("value==0 clamped <= max", initPacked <= 20260630);

                // Shift open dialog bounds forward (newMin 20260801 > oldMax 20260630): expand-before-shrink.
                final TestScene sShift = new TestScene(12, 2L, 1)
                        .node(2, 1, 0f, 0f, 160f, 36f);
                sShift.table(NvDatePickerTables.DatePicker.KEY, NvDatePickerTables.DatePicker.WORDS, false)
                        .set(2, NvDatePickerTables.DatePicker.VALUE, DatePickerModel.DATE_NONE)
                        .set(2, NvDatePickerTables.DatePicker.MIN, 20260801)
                        .set(2, NvDatePickerTables.DatePicker.MAX, 20260831);
                sShift.primary(2, 0);
                r.apply(sShift.reader(), host);
                assertEquals(
                        DatePickerModel.toLocalStartOfDayMillis(20260801),
                        dialog.getDatePicker().getMinDate());
                assertEquals(
                        DatePickerModel.toLocalEndOfDayMillis(20260831),
                        dialog.getDatePicker().getMaxDate());

                // Clear bounds back to DATE_NONE while open -> expands back to [19000101, 21001231].
                final TestScene sClear = new TestScene(12, 3L, 1)
                        .node(2, 1, 0f, 0f, 160f, 36f);
                sClear.table(NvDatePickerTables.DatePicker.KEY, NvDatePickerTables.DatePicker.WORDS, false)
                        .set(2, NvDatePickerTables.DatePicker.VALUE, DatePickerModel.DATE_NONE)
                        .set(2, NvDatePickerTables.DatePicker.MIN, DatePickerModel.DATE_NONE)
                        .set(2, NvDatePickerTables.DatePicker.MAX, DatePickerModel.DATE_NONE);
                sClear.primary(2, 0);
                r.apply(sClear.reader(), host);
                assertEquals(
                        DatePickerModel.toLocalStartOfDayMillis(19000101),
                        dialog.getDatePicker().getMinDate());
                assertEquals(
                        DatePickerModel.toLocalEndOfDayMillis(21001231),
                        dialog.getDatePicker().getMaxDate());
                dialog.dismiss();
            }

            // Unattached view does not crash or open a dialog.
            final Activity detachedAct = Robolectric.buildActivity(Activity.class).setup().get();
            final NvSceneRenderer unattached = new NvSceneRenderer(
                    detachedAct,
                    new FrameLayout(detachedAct),
                    1f,
                    new NvAndroidComponentRegistry().register(new NvDatePickerAndroidComponent()));
            final TestScene sDet = new TestScene(8, 1L, 1).node(2, 1, 0f, 0f, 160f, 36f);
            sDet.table(NvDatePickerTables.DatePicker.KEY, NvDatePickerTables.DatePicker.WORDS, false)
                    .set(2, NvDatePickerTables.DatePicker.VALUE, 20260615);
            sDet.primary(2, 0);
            unattached.apply(sDet.reader(), new RecordingHost());
            final Button unattachedBtn = (Button) unattached.viewOf(sDet.id(2));
            assertFalse(unattachedBtn.isAttachedToWindow());
            unattachedBtn.performClick();
            final android.app.Dialog latest = ShadowDialog.getLatestDialog();
            assertTrue("unattached button must not show dialog", latest == null || !latest.isShowing());
        } finally {
            TimeZone.setDefault(orig);
        }
    }
}
