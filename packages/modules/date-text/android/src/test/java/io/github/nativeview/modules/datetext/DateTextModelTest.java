package io.github.nativeview.modules.datetext;

import static org.junit.jupiter.api.Assertions.*;

import io.github.nativeview.host.PackedSceneBuilder;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.modules.datetext.generated.NvDateTextTables;
import org.junit.jupiter.api.Test;

final class DateTextModelTest {

    private static String fmt(long start, long target, DateTextModel.Mode mode, String fb, long now) {
        return new DateTextModel(start, target, mode, fb).formatAt(now);
    }

    @Test
    void formatMatchesRustDateTextParityAcrossAllSixModes() {
        // Bounded countdown clamps at start and 0:00.
        assertEquals("1:35", fmt(1000, 1095, DateTextModel.Mode.BOUNDED_COUNTDOWN, "--", 900));
        assertEquals("1:05", fmt(1000, 1095, DateTextModel.Mode.BOUNDED_COUNTDOWN, "--", 1030));
        assertEquals("0:00", fmt(1000, 1095, DateTextModel.Mode.BOUNDED_COUNTDOWN, "--", 1095));
        assertEquals("0:00", fmt(1000, 1095, DateTextModel.Mode.BOUNDED_COUNTDOWN, "--", 2000));
        assertEquals("Done", fmt(0, 0, DateTextModel.Mode.BOUNDED_COUNTDOWN, "Done", 2000));

        // Timer counts up from start or to/past target.
        assertEquals("1:01:05", fmt(1000, 0, DateTextModel.Mode.TIMER, "--", 4665));
        assertEquals("1:00", fmt(0, 1060, DateTextModel.Mode.TIMER, "--", 1000));
        assertEquals("0:15", fmt(0, 1060, DateTextModel.Mode.TIMER, "--", 1075));
        assertEquals("Idle", fmt(0, 0, DateTextModel.Mode.TIMER, "Idle", 1000));

        // Relative and signed offset.
        assertEquals("45s", fmt(0, 1045, DateTextModel.Mode.RELATIVE, "", 1000));
        assertEquals("5m", fmt(0, 1300, DateTextModel.Mode.RELATIVE, "", 1000));
        assertEquals("2h 15m", fmt(0, 9100, DateTextModel.Mode.RELATIVE, "", 1000));
        assertEquals("3d", fmt(0, 1000 + 3 * 86_400, DateTextModel.Mode.RELATIVE, "", 1000));
        assertEquals("now", fmt(0, 1000, DateTextModel.Mode.OFFSET, "", 1000));
        assertEquals("+5m", fmt(0, 1300, DateTextModel.Mode.OFFSET, "", 1000));
        assertEquals("-5m", fmt(0, 700, DateTextModel.Mode.OFFSET, "", 1000));

        // UTC Time & Date (including leap day 2024-02-29T14:05:09Z = 1709215509 and negative years).
        assertEquals("14:05", fmt(0, 1_709_215_509L, DateTextModel.Mode.TIME, "", 0));
        assertEquals("2024-02-29", fmt(0, 1_709_215_509L, DateTextModel.Mode.DATE, "", 0));
        assertEquals("0000-01-01", fmt(0, -62_167_219_200L, DateTextModel.Mode.DATE, "", 0));
        assertEquals("-0001-12-31", fmt(0, -62_167_219_201L, DateTextModel.Mode.DATE, "", 0));

        // Extreme i64 values never overflow or throw, matching u64 unsigned distance exactly.
        assertEquals("5124095576030431:00:15", fmt(Long.MIN_VALUE, Long.MAX_VALUE, DateTextModel.Mode.TIMER, "", Long.MIN_VALUE));
        assertEquals("5124095576030431:00:15", fmt(Long.MIN_VALUE, Long.MAX_VALUE, DateTextModel.Mode.BOUNDED_COUNTDOWN, "", Long.MIN_VALUE));
        assertEquals("0:00", fmt(Long.MIN_VALUE, Long.MAX_VALUE, DateTextModel.Mode.BOUNDED_COUNTDOWN, "", Long.MAX_VALUE));
        assertEquals("+213503982334601d 7h", fmt(0, Long.MAX_VALUE, DateTextModel.Mode.OFFSET, "", Long.MIN_VALUE));
        assertEquals("-213503982334601d 7h", fmt(0, Long.MIN_VALUE, DateTextModel.Mode.OFFSET, "", Long.MAX_VALUE));
        assertEquals("213503982334601d 7h", fmt(0, Long.MAX_VALUE, DateTextModel.Mode.RELATIVE, "", Long.MIN_VALUE));
        assertEquals("23:59", fmt(0, -1L, DateTextModel.Mode.TIME, "", 0));
        assertEquals("1969-12-31", fmt(0, -1L, DateTextModel.Mode.DATE, "", 0));
        assertTrue(fmt(0, Long.MIN_VALUE, DateTextModel.Mode.DATE, "", 0).startsWith("-"));
        assertEquals(5, fmt(0, Long.MIN_VALUE, DateTextModel.Mode.TIME, "", 0).length());

        // isTimeVarying parity across all 6 modes + fallbacks.
        assertTrue(DateTextModel.isTimeVarying(0, 100, DateTextModel.Mode.TIMER, ""));
        assertTrue(DateTextModel.isTimeVarying(100, 0, DateTextModel.Mode.TIMER, ""));
        assertFalse(DateTextModel.isTimeVarying(0, 0, DateTextModel.Mode.TIMER, "Idle"));
        assertTrue(DateTextModel.isTimeVarying(0, 100, DateTextModel.Mode.BOUNDED_COUNTDOWN, ""));
        assertFalse(DateTextModel.isTimeVarying(0, 0, DateTextModel.Mode.BOUNDED_COUNTDOWN, "Done"));
        assertTrue(DateTextModel.isTimeVarying(0, 100, DateTextModel.Mode.RELATIVE, ""));
        assertTrue(DateTextModel.isTimeVarying(0, 0, DateTextModel.Mode.RELATIVE, ""));
        assertFalse(DateTextModel.isTimeVarying(0, 0, DateTextModel.Mode.RELATIVE, "N/A"));
        assertTrue(DateTextModel.isTimeVarying(0, 0, DateTextModel.Mode.OFFSET, ""));
        assertFalse(DateTextModel.isTimeVarying(0, 0, DateTextModel.Mode.OFFSET, "N/A"));
        assertFalse(DateTextModel.isTimeVarying(0, 100, DateTextModel.Mode.TIME, ""));
        assertFalse(DateTextModel.isTimeVarying(0, 100, DateTextModel.Mode.DATE, ""));
    }

    @Test
    void epochToElapsedRealtimeClampsWithoutOverflow() {
        // target = 1_700_000_060s (60s in future), nowWallMs = 1_700_000_000_000, nowElapsedMs = 50_000
        final long base = DateTextModel.epochToElapsedRealtime(1_700_000_060L, 1_700_000_000_000L, 50_000L);
        assertEquals(110_000L, base);

        // Overflow clamping on extreme epochs.
        assertEquals(Long.MAX_VALUE, DateTextModel.epochToElapsedRealtime(Long.MAX_VALUE, 0L, 1000L));
        assertEquals(Long.MIN_VALUE, DateTextModel.epochToElapsedRealtime(Long.MIN_VALUE, 0L, 1000L));
    }

    @Test
    void presentationSelectsChronometerOrStaticTextCorrectly() {
        final long nowWallMs = 1_700_000_000_000L;
        final long nowElapsedMs = 10_000L;

        // Live bounded countdown -> Chronometer countDown=true.
        final DateTextModel liveCountdown = new DateTextModel(
                1_699_999_900L, 1_700_000_090L, DateTextModel.Mode.BOUNDED_COUNTDOWN, "Done");
        final DateTextModel.Presentation p1 = liveCountdown.resolvePresentation(nowWallMs, nowElapsedMs);
        assertTrue(p1.isChronometer());
        assertTrue(p1.countDown());
        assertTrue(p1.started());
        assertEquals(100_000L, p1.baseElapsedMs());

        // Expired bounded countdown -> static "0:00" (never counts negative).
        final DateTextModel expired = new DateTextModel(
                1_699_999_000L, 1_699_999_900L, DateTextModel.Mode.BOUNDED_COUNTDOWN, "Done");
        final DateTextModel.Presentation p2 = expired.resolvePresentation(nowWallMs, nowElapsedMs);
        assertFalse(p2.isChronometer());
        assertEquals("0:00", p2.text());

        // Stopwatch timer from startEpochS -> Chronometer countDown=false.
        final DateTextModel stopwatch = new DateTextModel(
                1_699_999_940L, 0L, DateTextModel.Mode.TIMER, "--");
        final DateTextModel.Presentation p3 = stopwatch.resolvePresentation(nowWallMs, nowElapsedMs);
        assertTrue(p3.isChronometer());
        assertFalse(p3.countDown());
        assertEquals(10_000L - 60_000L, p3.baseElapsedMs());

        // Static Date mode -> TextView.
        final DateTextModel date = new DateTextModel(0L, 1_709_215_509L, DateTextModel.Mode.DATE, "");
        final DateTextModel.Presentation p4 = date.resolvePresentation(nowWallMs, nowElapsedMs);
        assertFalse(p4.isChronometer());
        assertEquals("2024-02-29", p4.text());
    }

    @Test
    void decodesDateTextRowFromSceneReader() {
        final PackedSceneBuilder builder = new PackedSceneBuilder(4, 1L, 1);
        builder.node(2, 1, 0f, 0f, 80f, 20f);
        final PackedTable t = builder.table(NvDateTextTables.DateText.KEY, 0, NvDateTextTables.DateText.WORDS, false);
        t.set(2, NvDateTextTables.DateText.START_EPOCH_S, 1_700_000_000L);
        t.set(2, NvDateTextTables.DateText.TARGET_EPOCH_S, 1_700_000_125L);
        t.set(2, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.BOUNDED_COUNTDOWN);
        t.set(2, NvDateTextTables.DateText.FALLBACK, "0:00");

        final SceneReader reader = new SceneReader().attach(builder.header(), builder.slabs());
        final DateTextModel model = DateTextModel.decode(reader, 2);
        assertNotNull(model);
        assertEquals(1_700_000_000L, model.startEpochS());
        assertEquals(1_700_000_125L, model.targetEpochS());
        assertEquals(DateTextModel.Mode.BOUNDED_COUNTDOWN, model.mode());
        assertEquals("0:00", model.fallback());
        assertEquals("1:05", model.formatAt(1_700_000_060L));

        assertNull(DateTextModel.decode(reader, 1));
    }

    @Test
    void rejectsTruncatedTableWordsWithoutThrowing() {
        for (int words : new int[] {1, NvDateTextTables.DateText.WORDS - 1}) {
            final PackedSceneBuilder builder = new PackedSceneBuilder(4, 1L, 1);
            builder.node(2, 1, 0f, 0f, 80f, 20f);
            final PackedTable shortTable = builder.table(NvDateTextTables.DateText.KEY, 0, words, false);
            shortTable.row(2);

            final SceneReader reader = new SceneReader().attach(builder.header(), builder.slabs());
            assertNull(DateTextModel.decode(reader, 2));
        }
    }

    @Test
    void handlesEqualStartTargetExtremesAndElapsedRealtimeOverflowFallback() {
        final long nowWallMs = 1_700_000_000_000L;
        final long nowElapsedMs = 50_000L;

        // startEpochS == targetEpochS: BOUNDED_COUNTDOWN always renders static "0:00".
        final DateTextModel zeroWindow = new DateTextModel(
                1_700_000_000L, 1_700_000_000L, DateTextModel.Mode.BOUNDED_COUNTDOWN, "Done");
        assertEquals("0:00", zeroWindow.formatAt(1_699_999_900L));
        assertEquals("0:00", zeroWindow.formatAt(1_700_000_000L));
        assertEquals("0:00", zeroWindow.formatAt(1_700_000_100L));
        for (long wallMs : new long[] {nowWallMs - 10_000L, nowWallMs, nowWallMs + 10_000L}) {
            final DateTextModel.Presentation p = zeroWindow.resolvePresentation(wallMs, nowElapsedMs);
            assertFalse(p.isChronometer());
            assertEquals("0:00", p.text());
        }

        // startEpochS == targetEpochS in TIMER mode: live Chronometer counting down before target, up at/after.
        final DateTextModel equalTimer = new DateTextModel(
                1_700_000_060L, 1_700_000_060L, DateTextModel.Mode.TIMER, "--");
        final DateTextModel.Presentation before = equalTimer.resolvePresentation(nowWallMs, nowElapsedMs);
        assertTrue(before.isChronometer());
        assertTrue(before.countDown());
        assertEquals(nowElapsedMs + 60_000L, before.baseElapsedMs());
        final DateTextModel.Presentation atTarget = equalTimer.resolvePresentation(nowWallMs + 60_000L, nowElapsedMs);
        assertTrue(atTarget.isChronometer());
        assertFalse(atTarget.countDown());
        assertEquals(nowElapsedMs, atTarget.baseElapsedMs());

        // Long.MIN_VALUE / Long.MAX_VALUE target epochs never produce a live Chronometer.
        final DateTextModel maxTarget = new DateTextModel(0L, Long.MAX_VALUE, DateTextModel.Mode.TIMER, "--");
        final DateTextModel.Presentation pMax = maxTarget.resolvePresentation(nowWallMs, nowElapsedMs);
        assertFalse(pMax.isChronometer());
        assertEquals(maxTarget.formatAt(1_700_000_000L), pMax.text());

        final DateTextModel minTarget = new DateTextModel(0L, Long.MIN_VALUE, DateTextModel.Mode.TIMER, "--");
        final DateTextModel.Presentation pMin = minTarget.resolvePresentation(nowWallMs, nowElapsedMs);
        assertFalse(pMin.isChronometer());
        assertEquals(minTarget.formatAt(1_700_000_000L), pMin.text());

        // nowElapsedMs near Long.MAX_VALUE would overflow base -> falls back to static text (no clamping!).
        final DateTextModel futureCountdown = new DateTextModel(
                1_699_999_900L, 1_700_000_060L, DateTextModel.Mode.BOUNDED_COUNTDOWN, "Done");
        final DateTextModel.Presentation overflowHigh =
                futureCountdown.resolvePresentation(nowWallMs, Long.MAX_VALUE - 10_000L);
        assertFalse(overflowHigh.isChronometer());
        assertEquals("1:00", overflowHigh.text());

        // Exact boundary (nowElapsedMs + 60_000 == Long.MAX_VALUE) stays live Chronometer.
        final DateTextModel.Presentation exactHigh =
                futureCountdown.resolvePresentation(nowWallMs, Long.MAX_VALUE - 60_000L);
        assertTrue(exactHigh.isChronometer());
        assertEquals(Long.MAX_VALUE, exactHigh.baseElapsedMs());

        // nowElapsedMs near Long.MIN_VALUE with past stopwatch start -> underflow falls back to static text.
        final DateTextModel stopwatch = new DateTextModel(
                1_699_999_940L, 0L, DateTextModel.Mode.TIMER, "--");
        final DateTextModel.Presentation overflowLow =
                stopwatch.resolvePresentation(nowWallMs, Long.MIN_VALUE + 10_000L);
        assertFalse(overflowLow.isChronometer());
        assertEquals("1:00", overflowLow.text());

        // Sub-second overshoot past MAX_LIVE_CHRONOMETER_SPAN_S * 1000 ms falls back to static text.
        final DateTextModel spanOvershoot = new DateTextModel(
                0L, 1_700_000_000L - DateTextModel.MAX_LIVE_CHRONOMETER_SPAN_S, DateTextModel.Mode.TIMER, "--");
        final DateTextModel.Presentation overSpan =
                spanOvershoot.resolvePresentation(nowWallMs + 500L, nowElapsedMs);
        assertFalse(overSpan.isChronometer());
        assertEquals(spanOvershoot.formatAt(1_700_000_000L), overSpan.text());
    }
}
