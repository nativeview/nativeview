package io.github.nativeview.compose

import android.graphics.Paint
import android.os.Build
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.style.BaselineShift
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.internal.NvTextMeasurer
import io.github.nativeview.host.FontSettings
import io.github.nativeview.host.SceneSemantics

internal const val TEXT_RUN_FLAG_PLACEHOLDER = 1
internal const val INLINE_PLACEHOLDER_PREFIX = "nv_ph_"
private const val FALLBACK_ASCENT_RATIO = 0.9277f

private val metricPaint = ThreadLocal.withInitial { Paint(Paint.ANTI_ALIAS_FLAG) }

/** Maps core `VerticalAlign` (`run.lineHeightUnit` on a placeholder run) to Compose [PlaceholderVerticalAlign]. */
internal fun composePlaceholderVerticalAlign(verticalAlign: Int): PlaceholderVerticalAlign = when (verticalAlign) {
    1, 5, 6 -> PlaceholderVerticalAlign.TextTop
    2 -> PlaceholderVerticalAlign.TextCenter
    3, 4, 7 -> PlaceholderVerticalAlign.TextBottom
    else -> PlaceholderVerticalAlign.AboveBaseline
}

private fun configuredPaint(
    fontSizeDp: Float,
    weight: Int,
    italic: Boolean,
    family: String?,
    variations: FontSettings?,
): Paint {
    val p = metricPaint.get()!!
    p.textSize = fontSizeDp
    p.typeface = NvTextMeasurer.typeface(weight, italic, family)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        p.fontVariationSettings = variations?.toAndroidSettings()
    }
    return p
}

/**
 * Core's baseline shift (dp, positive raises) as a Compose [BaselineShift].
 *
 * Compose's `BaselineShiftSpan` computes `ceil(textPaint.ascent() * multiplier)` (multiplying
 * negative font *ascent*, not font size). Dividing `shiftDp` by the font's actual positive ascent
 * magnitude cancels that ~7% inflation so raised superscripts land at the exact core shift.
 */
internal fun composeBaselineShift(
    shiftDp: Float,
    fontSizeDp: Float,
    weight: Int = SceneSemantics.DEFAULT_FONT_WEIGHT,
    italic: Boolean = false,
    family: String? = null,
    variations: FontSettings? = null,
): BaselineShift? {
    if (!shiftDp.isFinite() || shiftDp == 0f || !fontSizeDp.isFinite() || fontSizeDp <= 0f) return null
    val rawAscent = -configuredPaint(fontSizeDp, weight, italic, family, variations).ascent()
    val ascent = if (rawAscent.isFinite() && rawAscent > 0f) rawAscent else fontSizeDp * FALLBACK_ASCENT_RATIO
    return BaselineShift(shiftDp / ascent)
}

/** Unshifted natural line height (dp) for pinning Compose line boxes when a run has a superscript shift. */
internal fun composeUnshiftedLineHeightDp(
    fontSizeDp: Float,
    weight: Int = SceneSemantics.DEFAULT_FONT_WEIGHT,
    italic: Boolean = false,
    family: String? = null,
    variations: FontSettings? = null,
): Float {
    val sz = if (fontSizeDp.isFinite() && fontSizeDp > 0f) fontSizeDp else SceneSemantics.DEFAULT_FONT_SIZE
    val fm = configuredPaint(sz, weight, italic, family, variations).fontMetrics
    val h = fm.descent - fm.ascent
    return if (h.isFinite() && h > 0f) h else sz * 1.2f
}

/** Builds Compose `BasicText` `inlineContent` placeholders for `NvTextRun.placeholder` runs. */
internal fun composeInlineContentForRuns(
    runs: List<NvTextRun>,
    density: Density,
    fontScale: Float,
): Map<String, InlineTextContent> {
    var hasAny = false
    for (r in runs) if (r.placeholder) { hasAny = true; break }
    if (!hasAny) return emptyMap()
    val map = LinkedHashMap<String, InlineTextContent>()
    with(density) {
        for (k in runs.indices) {
            val r = runs[k]
            if (!r.placeholder) continue
            // Placeholder outer dimensions are already resolved in logical dp; `.dp.toSp()` maps
            // directly to `dp * density` px without double-multiplying by `fontScale`.
            val w = if (r.placeholderWidth.isFinite() && r.placeholderWidth > 0f) r.placeholderWidth else 0f
            val h = if (r.placeholderHeight.isFinite() && r.placeholderHeight > 0f) r.placeholderHeight else 0f
            map["$INLINE_PLACEHOLDER_PREFIX$k"] = InlineTextContent(
                Placeholder(
                    width = w.dp.toSp(),
                    height = h.dp.toSp(),
                    placeholderVerticalAlign = composePlaceholderVerticalAlign(r.placeholderAlign),
                ),
            ) {}
        }
    }
    return map
}
