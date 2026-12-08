package io.github.nativeview.datetext.example

import io.github.nativeview.modules.datetext.DateTextModel
import java.util.Locale

/** Packs 8-bit channels into NativeView little-endian wire RGBA (`r | g << 8 | b << 16 | a << 24`). */
fun packRgba(r: Int, g: Int, b: Int, a: Int = 255): Int =
    (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

/** High-contrast cyan glyph color used on the dark stage card (`#38BDF8`). */
val STAGE_TEXT_COLOR_RGBA: Int = packRgba(56, 189, 248)

/** Crisp light text color inherited by inactive cells in the 6-mode comparison strip (`#F8FAFC`). */
val COMPARE_TEXT_COLOR_RGBA: Int = packRgba(248, 250, 252)

/** Primary `nv.date_text` font size in dp. */
const val PRIMARY_FONT_SIZE_DP: Float = 34f

/** Primary `nv.date_text` font weight. */
const val PRIMARY_FONT_WEIGHT: Int = 700

/** Comparison strip `nv.date_text` font size in dp. */
const val COMPARE_FONT_SIZE_DP: Float = 14f

/** Comparison strip `nv.date_text` font weight. */
const val COMPARE_FONT_WEIGHT: Int = 700

/** Step applied by the `-60s` / `+60s` interactive target nudge controls. */
const val NUDGE_STEP_S: Long = 60L

/** Overflow-saturating signed 64-bit addition matching Rust `i64::saturating_add`. */
fun saturatingAdd(a: Long, b: Long): Long {
    val r = a + b
    return if (((a xor r) and (b xor r)) < 0L) {
        if (b >= 0L) Long.MAX_VALUE else Long.MIN_VALUE
    } else {
        r
    }
}

/** Overflow-saturating signed 64-bit subtraction matching Rust `i64::saturating_sub`. */
fun saturatingSub(a: Long, b: Long): Long {
    val r = a - b
    return if (((a xor b) and (a xor r)) < 0L) {
        if (b < 0L) Long.MAX_VALUE else Long.MIN_VALUE
    } else {
        r
    }
}

/** All 6 `DateTextMode` variants in display order matching `packages/modules/date-text/example/src/state.rs`. */
enum class ShowcaseMode(
    val mode: DateTextModel.Mode,
    val label: String,
    val tag: String,
    val description: String,
) {
    Timer(
        DateTextModel.Mode.TIMER,
        "Timer",
        "mode_timer",
        "Elapsed stopwatch or unsigned distance to/from target",
    ),
    BoundedCountdown(
        DateTextModel.Mode.BOUNDED_COUNTDOWN,
        "Countdown",
        "mode_bounded_countdown",
        "Countdown clamped to 0:00 once target is reached",
    ),
    Relative(
        DateTextModel.Mode.RELATIVE,
        "Relative",
        "mode_relative",
        "Unsigned compact relative duration (s / m / h / d)",
    ),
    Offset(
        DateTextModel.Mode.OFFSET,
        "Offset",
        "mode_offset",
        "Signed relative offset (+future / -past / now)",
    ),
    Time(
        DateTextModel.Mode.TIME,
        "UTC Time",
        "mode_time",
        "Static UTC wall-clock time (HH:MM)",
    ),
    Date(
        DateTextModel.Mode.DATE,
        "UTC Date",
        "mode_date",
        "Static UTC calendar date (YYYY-MM-DD)",
    ),
    ;

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcaseMode = entries.getOrElse(ordinal) { BoundedCountdown }
    }
}

/** All 5 timestamp scenario presets matching `TimestampPreset::ALL` in `state.rs`. */
enum class ShowcasePreset(
    val label: String,
    val tag: String,
) {
    SoonFuture("+2m 30s", "preset_soon"),
    LongFuture("+2h 15m", "preset_long"),
    RecentPast("-45m", "preset_past"),
    ElapsedStopwatch("Stopwatch", "preset_stopwatch"),
    UnsetFallback("Fallback", "preset_fallback"),
    ;

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcasePreset = entries.getOrElse(ordinal) { SoonFuture }
    }
}

/** All 3 deterministic UTC reference epoch presets matching `EpochPreset::ALL` in `state.rs`. */
enum class ShowcaseEpoch(
    val epochS: Long,
    val label: String,
    val tag: String,
) {
    LeapDay2024(1_709_215_509L, "2024-02-29", "epoch_leap2024"),
    Solstice2030(1_908_273_600L, "2030-06-21", "epoch_solstice2030"),
    Pre1970(-1L, "1969-12-31", "epoch_pre1970"),
    ;

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcaseEpoch = entries.getOrElse(ordinal) { LeapDay2024 }
    }
}

/** Resolved `nv.date_text` row parameters derived from the active preset, anchor epoch, and nudge. */
data class DateTextSpec(
    val startEpochS: Long,
    val targetEpochS: Long,
    val mode: DateTextModel.Mode,
    val fallback: String,
) {
    fun datetimeEpochS(): Long? = when {
        targetEpochS != 0L -> targetEpochS
        startEpochS != 0L -> startEpochS
        else -> null
    }

    fun isTimeVarying(): Boolean =
        DateTextModel.isTimeVarying(startEpochS, targetEpochS, mode, fallback)

    fun formatAt(nowEpochS: Long): String {
        val out = StringBuilder(32)
        DateTextModel.formatInto(startEpochS, targetEpochS, mode, fallback, nowEpochS, out)
        return out.toString()
    }

    fun iso8601Label(): String {
        val epoch = datetimeEpochS() ?: return "none"
        val c = DateTextModel.utcComponents(epoch)
        val year = c[0]
        val yearStr = if (year < 0L) {
            String.format(Locale.US, "-%04d", -year)
        } else {
            String.format(Locale.US, "%04d", year)
        }
        return String.format(
            Locale.US,
            "%s-%02d-%02dT%02d:%02d:%02dZ",
            yearStr,
            c[1],
            c[2],
            c[3],
            c[4],
            c[5],
        )
    }

    companion object {
        fun resolve(
            preset: ShowcasePreset,
            anchorEpochS: Long,
            nudgeS: Long,
            mode: DateTextModel.Mode,
        ): DateTextSpec = when (preset) {
            ShowcasePreset.SoonFuture -> DateTextSpec(
                startEpochS = saturatingSub(anchorEpochS, 30L),
                targetEpochS = saturatingAdd(saturatingAdd(anchorEpochS, 150L), nudgeS),
                mode = mode,
                fallback = "--",
            )

            ShowcasePreset.LongFuture -> DateTextSpec(
                startEpochS = anchorEpochS,
                targetEpochS = saturatingAdd(saturatingAdd(anchorEpochS, 8_100L), nudgeS),
                mode = mode,
                fallback = "--",
            )

            ShowcasePreset.RecentPast -> DateTextSpec(
                startEpochS = saturatingSub(anchorEpochS, 2_700L),
                targetEpochS = saturatingAdd(saturatingSub(anchorEpochS, 2_700L), nudgeS),
                mode = mode,
                fallback = "--",
            )

            ShowcasePreset.ElapsedStopwatch -> DateTextSpec(
                startEpochS = saturatingSub(saturatingSub(anchorEpochS, 3_665L), nudgeS),
                targetEpochS = 0L,
                mode = mode,
                fallback = "Idle",
            )

            ShowcasePreset.UnsetFallback -> DateTextSpec(
                startEpochS = 0L,
                targetEpochS = 0L,
                mode = mode,
                fallback = "<no deadline>",
            )
        }
    }
}

/** Layout rect in dp inside the stage container. */
data class StageRect(
    val x: Float,
    val y: Float,
    val width: Float,
    val height: Float,
)

/** Immutable showcase state driving the primary and 6-mode comparison `nv.date_text` nodes. */
data class ShowcaseConfig(
    val mode: ShowcaseMode = ShowcaseMode.BoundedCountdown,
    val preset: ShowcasePreset = ShowcasePreset.SoonFuture,
    val epoch: ShowcaseEpoch = ShowcaseEpoch.LeapDay2024,
    val nudgeS: Long = 0L,
) {
    fun primarySpec(): DateTextSpec = specFor(mode)

    fun specFor(targetMode: ShowcaseMode): DateTextSpec =
        DateTextSpec.resolve(preset, epoch.epochS, nudgeS, targetMode.mode)

    fun selectMode(next: ShowcaseMode): ShowcaseConfig = copy(mode = next)

    fun selectPreset(next: ShowcasePreset): ShowcaseConfig = copy(preset = next, nudgeS = 0L)

    fun selectEpoch(next: ShowcaseEpoch): ShowcaseConfig = copy(epoch = next, nudgeS = 0L)

    fun nudgeBy(deltaS: Long): ShowcaseConfig = copy(nudgeS = saturatingAdd(nudgeS, deltaS))

    fun resetNudge(): ShowcaseConfig = copy(nudgeS = 0L)
}
