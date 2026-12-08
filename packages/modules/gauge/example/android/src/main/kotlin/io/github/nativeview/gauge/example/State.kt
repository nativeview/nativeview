package io.github.nativeview.gauge.example

import io.github.nativeview.modules.gauge.GaugeModel
import java.util.Locale

/** Packs 8-bit channels into NativeView little-endian wire RGBA (`r | g << 8 | b << 16 | a << 24`). */
fun packRgba(r: Int, g: Int, b: Int, a: Int = 255): Int =
    (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

/**
 * Warm gold inherited text color attached to the ancestor `nv.typography` container so
 * [ShowcaseTint.Inherited] (omitting `Gauge.TINT`) visibly inherits ancestor color.
 */
val INHERITED_TEXT_COLOR_RGBA: Int = packRgba(250, 204, 21)

/** Discrete fill percentage presets stepped by the showcase controls. */
enum class ShowcaseStep(
    val percent: Int,
    val fraction: Float,
    val label: String,
    val tag: String,
) {
    P0(0, 0.0f, "0%", "step_0"),
    P25(25, 0.25f, "25%", "step_25"),
    P50(50, 0.50f, "50%", "step_50"),
    P75(75, 0.75f, "75%", "step_75"),
    P100(100, 1.0f, "100%", "step_100"),
    ;

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcaseStep = entries.getOrElse(ordinal) { P50 }
    }
}

/** Numeric domain presets exercising `0..100` percentage and signed `-20..120` thermal bounds. */
enum class ShowcaseRange(
    val min: Float,
    val max: Float,
    val label: String,
    val metricLabel: String,
    val unit: String,
) {
    Percent(0f, 100f, "0..100%", "System Load", "%"),
    Thermal(-20f, 120f, "-20..120\u00B0C", "Core Temperature", "\u00B0C"),
    ;

    fun valueFor(step: ShowcaseStep): Float = min + (max - min) * step.fraction

    fun formatValue(step: ShowcaseStep): String =
        String.format(Locale.US, "%.0f%s", valueFor(step), unit)

    fun toggled(): ShowcaseRange = when (this) {
        Percent -> Thermal
        Thermal -> Percent
    }

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcaseRange = entries.getOrElse(ordinal) { Percent }
    }
}

/** Explicit tint presets plus [Inherited] (omits `Gauge.TINT` so `Typography.COLOR` applies). */
enum class ShowcaseTint(
    val label: String,
    val tag: String,
    val packedRgba: Int?,
) {
    Ocean("Ocean", "tint_ocean", packRgba(56, 189, 248)),
    Emerald("Emerald", "tint_emerald", packRgba(16, 185, 129)),
    Amber("Amber", "tint_amber", packRgba(249, 115, 22)),
    Inherited("Inherited", "tint_inherited", null),
    ;

    val effectiveRgba: Int
        get() = packedRgba ?: INHERITED_TEXT_COLOR_RGBA

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcaseTint = entries.getOrElse(ordinal) { Ocean }
    }
}

/** Layout rect in dp inside the stage container. */
data class StageRect(
    val x: Float,
    val y: Float,
    val width: Float,
    val height: Float,
)

/** Immutable showcase state driving the circular and linear `nv.gauge` nodes. */
data class ShowcaseConfig(
    val step: ShowcaseStep = ShowcaseStep.P50,
    val range: ShowcaseRange = ShowcaseRange.Percent,
    val tint: ShowcaseTint = ShowcaseTint.Ocean,
    val capacityStyle: Boolean = false,
) {
    val circularStyle: GaugeModel.Style
        get() = if (capacityStyle) GaugeModel.Style.CIRCULAR_CAPACITY else GaugeModel.Style.CIRCULAR

    val linearStyle: GaugeModel.Style
        get() = if (capacityStyle) GaugeModel.Style.LINEAR_CAPACITY else GaugeModel.Style.LINEAR

    val currentValue: Float
        get() = range.valueFor(step)

    val formattedValue: String
        get() = range.formatValue(step)

    val normalizedFraction: Float
        get() = GaugeModel.normalize(currentValue, range.min, range.max)

    fun toggleRange(): ShowcaseConfig = copy(range = range.toggled())

    fun toggleCapacityStyle(): ShowcaseConfig = copy(capacityStyle = !capacityStyle)
}
