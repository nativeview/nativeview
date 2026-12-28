package io.github.nativeview.compose

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.internal.NvTextMeasurer
import io.github.nativeview.host.FontSettings
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.ParagraphRuns
import io.github.nativeview.host.ParagraphView
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import kotlin.math.ceil

/**
 * Host text / paragraph measurer over Compose's [TextMeasurer], so runtime layout sizes,
 * places inline embedded widget placeholders, and hit-tests single- and multi-run paragraphs
 * identically to the [androidx.compose.foundation.text.BasicText]s that draw them.
 */
class NvComposeTextMeasurer(
    private val measurer: TextMeasurer,
    private val density: Density,
    initialFontScale: Float = 1f,
) : NativeRuntime.TextMeasurer {
    @Volatile
    private var fontScale: Float = sanitizeFontScale(initialFontScale)

    /** Updates the live OS font-scale multiplier used for subsequent measurements. */
    fun setFontScale(scale: Float) {
        fontScale = sanitizeFontScale(scale)
    }

    override fun measure(text: String, fontSize: Float, fontWeight: Int, maxWidth: Float, out: FloatArray) {
        val size = if (fontSize.isFinite() && fontSize > 0f) fontSize else SceneSemantics.DEFAULT_FONT_SIZE
        val style = NvTextStyle(fontSize = size, fontWeight = fontWeight).toCompose(density, fontScale)
        val maxPx = when {
            maxWidth.isNaN() || maxWidth * density.density >= MAX_CONSTRAINT_PX -> Constraints.Infinity
            maxWidth <= 0f -> minContentPx(text, style)
            else -> ceil(maxWidth * density.density).toInt().coerceAtLeast(1)
        }
        val result = measurer.measure(text, style, constraints = Constraints(maxWidth = maxPx))
        val widest = (0 until result.lineCount).maxOfOrNull { result.getLineRight(it) - result.getLineLeft(it) } ?: 0f
        out[0] = NvTextMeasurer.ceilPhysicalPxToDp(widest, density.density)
        out[1] = ceil(result.size.height / density.density)
    }

    override fun measureParagraphView(v: ParagraphView, maxWidth: Float, out: FloatArray) {
        if (v.runCount() == 0) {
            measure(v.text(), SceneSemantics.DEFAULT_FONT_SIZE, SceneSemantics.DEFAULT_FONT_WEIGHT, maxWidth, out)
            return
        }
        val built = buildParagraphAnnotated(v)
        measureAnnotated(built.annotated, built.baseStyle, built.placeholders, v.whiteSpace(), v.maxLines(), maxWidth, out)
    }

    override fun layoutParagraphPlaceholdersView(
        v: ParagraphView,
        maxWidth: Float,
        outSize: FloatArray,
        outNodeIds: IntArray,
        outRects: FloatArray,
    ): Int {
        if (v.isEmpty() || v.runCount() == 0) {
            outSize[0] = 0f
            outSize[1] = 0f
            return 0
        }
        val built = buildParagraphAnnotated(v)
        val noWrap = v.whiteSpace() == NvTables.Values.WhiteSpace.NO_WRAP || v.whiteSpace() == NvTables.Values.WhiteSpace.PRE
        val maxPx = when {
            noWrap || maxWidth.isNaN() || maxWidth * density.density >= MAX_CONSTRAINT_PX -> Constraints.Infinity
            maxWidth <= 0f -> minContentAnnotatedPx(built.annotated, built.baseStyle, built.placeholders)
            else -> ceil(maxWidth * density.density).toInt().coerceAtLeast(1)
        }
        val minPx = if (maxPx == Constraints.Infinity) 0 else maxPx
        val result = measurer.measure(
            built.annotated,
            style = built.baseStyle,
            softWrap = !noWrap,
            maxLines = if (v.maxLines() > 0) v.maxLines() else Int.MAX_VALUE,
            placeholders = built.placeholders,
            constraints = Constraints(minWidth = minPx, maxWidth = maxPx),
        )
        val d = if (density.density.isFinite() && density.density > 0f) density.density else 1f
        val widest = (0 until result.lineCount).maxOfOrNull { result.getLineRight(it) - result.getLineLeft(it) } ?: 0f
        outSize[0] = NvTextMeasurer.ceilPhysicalPxToDp(widest, d)
        outSize[1] = ceil(result.size.height / d)
        val rects = result.placeholderRects
        val cap = minOf(outNodeIds.size, outRects.size / 4, built.placeholderNodeIds.size, rects.size)
        var written = 0
        for (i in 0 until cap) {
            val r = rects[i] ?: continue
            outNodeIds[written] = built.placeholderNodeIds[i]
            val base = written * 4
            outRects[base] = r.left / d
            outRects[base + 1] = r.top / d
            outRects[base + 2] = (r.right - r.left).coerceAtLeast(0f) / d
            outRects[base + 3] = (r.bottom - r.top).coerceAtLeast(0f) / d
            written++
        }
        return written
    }

    override fun hitTestParagraphView(v: ParagraphView, boxWidth: Float, x: Float, y: Float): Int {
        if (v.isEmpty() || v.runCount() == 0 || !x.isFinite() || !y.isFinite() || x < 0f || y < 0f) return 0
        val built = buildParagraphAnnotated(v)
        val offset = hitTestAnnotatedOffset(built.annotated, built.baseStyle, built.placeholders, v.whiteSpace(), v.maxLines(), boxWidth, x, y)
        return if (offset < 0) 0 else v.hitTestNodeIdAtUtf16Offset(offset)
    }

    override fun measureParagraph(p: ParagraphRuns, maxWidth: Float, out: FloatArray) {
        if (p.size() == 0) {
            measure(p.text, SceneSemantics.DEFAULT_FONT_SIZE, SceneSemantics.DEFAULT_FONT_WEIGHT, maxWidth, out)
            return
        }
        val (annotated, baseStyle, phs) = buildParagraphAnnotated(p)
        measureAnnotated(annotated, baseStyle, phs, p.whiteSpace, p.maxLines, maxWidth, out)
    }

    override fun hitTestParagraph(p: ParagraphRuns, boxWidth: Float, x: Float, y: Float): Int {
        if (p.text.isEmpty() || p.size() == 0 || !x.isFinite() || !y.isFinite() || x < 0f || y < 0f) return 0
        val (annotated, baseStyle, phs) = buildParagraphAnnotated(p)
        val offset = hitTestAnnotatedOffset(annotated, baseStyle, phs, p.whiteSpace, p.maxLines, boxWidth, x, y)
        if (offset < 0) return 0
        for (k in 0 until p.size()) {
            if (offset >= p.starts[k] && offset < p.ends[k]) {
                return if ((p.flags[k] and NvRuntimeAbi.TEXT_RUN_FLAG_HIDDEN) != 0) 0 else p.nodeIds[k]
            }
        }
        return 0
    }

    private class BuiltView(
        val annotated: AnnotatedString,
        val baseStyle: TextStyle,
        val placeholders: List<AnnotatedString.Range<Placeholder>>,
        val placeholderNodeIds: List<Int>,
    )

    private fun measureAnnotated(
        annotated: AnnotatedString,
        baseStyle: TextStyle,
        placeholders: List<AnnotatedString.Range<Placeholder>>,
        whiteSpace: Int,
        maxLines: Int,
        maxWidth: Float,
        out: FloatArray,
    ) {
        val noWrap = whiteSpace == NvTables.Values.WhiteSpace.NO_WRAP || whiteSpace == NvTables.Values.WhiteSpace.PRE
        val maxPx = when {
            noWrap || maxWidth.isNaN() || maxWidth * density.density >= MAX_CONSTRAINT_PX -> Constraints.Infinity
            maxWidth <= 0f -> minContentAnnotatedPx(annotated, baseStyle, placeholders)
            else -> ceil(maxWidth * density.density).toInt().coerceAtLeast(1)
        }
        val result = measurer.measure(
            annotated,
            style = baseStyle,
            softWrap = !noWrap,
            maxLines = if (maxLines > 0) maxLines else Int.MAX_VALUE,
            placeholders = placeholders,
            constraints = Constraints(maxWidth = maxPx),
        )
        val widest = (0 until result.lineCount).maxOfOrNull { result.getLineRight(it) - result.getLineLeft(it) } ?: 0f
        out[0] = NvTextMeasurer.ceilPhysicalPxToDp(widest, density.density)
        out[1] = ceil(result.size.height / density.density)
    }

    private fun hitTestAnnotatedOffset(
        annotated: AnnotatedString,
        baseStyle: TextStyle,
        placeholders: List<AnnotatedString.Range<Placeholder>>,
        whiteSpace: Int,
        maxLines: Int,
        boxWidth: Float,
        x: Float,
        y: Float,
    ): Int {
        val noWrap = whiteSpace == NvTables.Values.WhiteSpace.NO_WRAP || whiteSpace == NvTables.Values.WhiteSpace.PRE
        val maxPx = when {
            noWrap || !boxWidth.isFinite() || boxWidth <= 0f || boxWidth * density.density >= MAX_CONSTRAINT_PX ->
                Constraints.Infinity
            else -> ceil(boxWidth * density.density).toInt().coerceAtLeast(1)
        }
        val minPx = if (maxPx == Constraints.Infinity) 0 else maxPx
        val result = measurer.measure(
            annotated,
            style = baseStyle,
            softWrap = !noWrap,
            maxLines = if (maxLines > 0) maxLines else Int.MAX_VALUE,
            placeholders = placeholders,
            constraints = Constraints(minWidth = minPx, maxWidth = maxPx),
        )
        val xPx = x * density.density
        val yPx = y * density.density
        if (result.lineCount == 0 || yPx >= result.size.height.toFloat()) return -1
        val line = result.getLineForVerticalPosition(yPx)
        if (line < 0 || line >= result.lineCount) return -1
        if (yPx < result.getLineTop(line) || yPx >= result.getLineBottom(line)) return -1
        if (xPx < result.getLineLeft(line) || xPx >= result.getLineRight(line)) return -1
        var offset = result.getOffsetForPosition(Offset(xPx, yPx))
        val lineEnd = result.getLineEnd(line, visibleEnd = true)
        if (offset >= lineEnd && offset > result.getLineStart(line)) offset -= 1
        return if (offset < result.getLineStart(line) || offset >= lineEnd) -1 else offset
    }

    private fun buildParagraphAnnotated(v: ParagraphView): BuiltView = with(density) {
        val scale = fontScale
        fun isPh(k: Int) = (v.runFlags(k) and TEXT_RUN_FLAG_PLACEHOLDER) != 0
        val firstText = (0 until v.runCount()).firstOrNull { !isPh(it) }
        fun size(k: Int): Float {
            if (isPh(k)) return SceneSemantics.DEFAULT_FONT_SIZE
            val s = v.runFontSize(k)
            return if (s.isFinite() && s > 0f) s else SceneSemantics.DEFAULT_FONT_SIZE
        }
        fun weight(k: Int) = FontWeight(v.runFontWeight(k).coerceIn(1, 1000))
        fun style(k: Int) = if (v.runFontStyle(k) != NvTables.Values.FontStyle.NORMAL) FontStyle.Italic else FontStyle.Normal
        val baseSize = (if (firstText != null) size(firstText) else SceneSemantics.DEFAULT_FONT_SIZE) * scale
        val baseWeight = if (firstText != null) weight(firstText) else FontWeight.Normal
        val baseFontStyle = if (firstText != null) style(firstText) else FontStyle.Normal
        val baseLh = if (firstText != null) resolvedLineHeight(baseSize, v.runLineHeight(firstText), v.runLineHeightUnit(firstText), scale) else 0f
        val baseFv = if (firstText != null) composeFontVariationSettings(v, firstText) else null
        val baseStyle = TextStyle(
            fontSize = baseSize.dp.toSp(),
            fontWeight = baseWeight,
            fontStyle = baseFontStyle,
            fontFamily = if (firstText != null) composeFontFamily(v.runFontFamily(firstText).ifEmpty { null }, baseWeight, baseFontStyle, baseFv) else null,
            fontFeatureSettings = if (firstText != null) v.runFeaturesCss(firstText) else null,
            textAlign = composeTextAlign(v.textAlign()),
            textDirection = composeTextDirection(v.baseDirection()),
            lineHeight = if (baseLh > 0f) baseLh.dp.toSp() else TextUnit.Unspecified,
        )
        val placeholders = ArrayList<AnnotatedString.Range<Placeholder>>()
        val placeholderNodeIds = ArrayList<Int>()
        val annotated = buildAnnotatedString {
            for (k in 0 until v.runCount()) {
                if (isPh(k)) {
                    val start = length
                    append('\uFFFC')
                    val pw = if (v.runFontSize(k).isFinite() && v.runFontSize(k) > 0f) v.runFontSize(k) else 0f
                    val ph = if (v.runLineHeight(k).isFinite() && v.runLineHeight(k) > 0f) v.runLineHeight(k) else 0f
                    placeholders.add(AnnotatedString.Range(Placeholder(pw.dp.toSp(), ph.dp.toSp(), composePlaceholderVerticalAlign(v.runLineHeightUnit(k))), start, length))
                    placeholderNodeIds.add(v.runNodeId(k))
                    continue
                }
                val start = length
                append(v.runText(k))
                val end = length
                if (end <= start) continue
                val runFv = composeFontVariationSettings(v, k)
                val rawFam = v.runFontFamily(k)
                val fam = when {
                    runFv != null -> composeFontFamily(rawFam, weight(k), style(k), runFv)
                    baseFv != null -> composeFontFamily(rawFam, weight(k), style(k), null) ?: FontFamily.Default
                    rawFam.isNotEmpty() -> composeFontFamily(rawFam, weight(k), style(k), null)
                    else -> null
                }
                val ls = v.runLetterSpacing(k)
                addStyle(
                    SpanStyle(
                        fontSize = (size(k) * scale).dp.toSp(),
                        fontWeight = weight(k),
                        fontStyle = style(k),
                        fontFamily = fam,
                        letterSpacing = if (ls.isFinite() && ls != 0f) (ls * scale).dp.toSp() else TextUnit.Unspecified,
                        fontFeatureSettings = v.runFeaturesCss(k),
                    ),
                    start,
                    end,
                )
            }
        }
        BuiltView(annotated, baseStyle, placeholders, placeholderNodeIds)
    }

    private fun buildParagraphAnnotated(p: ParagraphRuns): Triple<AnnotatedString, TextStyle, List<AnnotatedString.Range<Placeholder>>> = with(density) {
        val scale = fontScale
        fun isPh(k: Int) = (p.flags[k] and TEXT_RUN_FLAG_PLACEHOLDER) != 0
        val firstText = (0 until p.size()).firstOrNull { !isPh(it) }
        fun size(k: Int) = if (!isPh(k) && p.fontSizes[k].isFinite() && p.fontSizes[k] > 0f) p.fontSizes[k] else SceneSemantics.DEFAULT_FONT_SIZE
        fun weight(k: Int) = FontWeight(p.fontWeights[k].coerceIn(1, 1000))
        fun style(k: Int) = if (p.fontStyles[k] != NvTables.Values.FontStyle.NORMAL) FontStyle.Italic else FontStyle.Normal
        fun variations(k: Int) = composeFontVariationSettings(FontSettings.parseSettings(p.variations(k)))
        val baseSize = (if (firstText != null) size(firstText) else SceneSemantics.DEFAULT_FONT_SIZE) * scale
        val baseWeight = if (firstText != null) weight(firstText) else FontWeight.Normal
        val baseFontStyle = if (firstText != null) style(firstText) else FontStyle.Normal
        val baseLh = if (firstText != null) resolvedLineHeight(baseSize, p.lineHeights[firstText], p.lineHeightUnits[firstText], scale) else 0f
        val baseFv = if (firstText != null) variations(firstText) else null
        val baseStyle = TextStyle(
            fontSize = baseSize.dp.toSp(),
            fontWeight = baseWeight,
            fontStyle = baseFontStyle,
            fontFamily = if (firstText != null) composeFontFamily(p.family(firstText).ifEmpty { null }, baseWeight, baseFontStyle, baseFv) else null,
            fontFeatureSettings = if (firstText != null) p.features(firstText) else null,
            textAlign = composeTextAlign(p.textAlign),
            textDirection = composeTextDirection(p.baseDirection),
            lineHeight = if (baseLh > 0f) baseLh.dp.toSp() else TextUnit.Unspecified,
        )
        val placeholders = ArrayList<AnnotatedString.Range<Placeholder>>()
        val annotated = buildAnnotatedString {
            append(p.text)
            for (k in 0 until p.size()) {
                val start = p.starts[k].coerceIn(0, p.text.length)
                val end = p.ends[k].coerceIn(start, p.text.length)
                if (end <= start) continue
                if (isPh(k)) {
                    val pw = if (p.fontSizes[k].isFinite() && p.fontSizes[k] > 0f) p.fontSizes[k] else 0f
                    val ph = if (p.lineHeights[k].isFinite() && p.lineHeights[k] > 0f) p.lineHeights[k] else 0f
                    placeholders.add(AnnotatedString.Range(Placeholder(pw.dp.toSp(), ph.dp.toSp(), composePlaceholderVerticalAlign(p.lineHeightUnits[k])), start, end))
                    continue
                }
                val runFv = variations(k)
                val rawFam = p.family(k)
                val fam = when {
                    runFv != null -> composeFontFamily(rawFam, weight(k), style(k), runFv)
                    baseFv != null -> composeFontFamily(rawFam, weight(k), style(k), null) ?: FontFamily.Default
                    rawFam.isNotEmpty() -> composeFontFamily(rawFam, weight(k), style(k), null)
                    else -> null
                }
                val ls = p.letterSpacings[k]
                addStyle(
                    SpanStyle(
                        fontSize = (size(k) * scale).dp.toSp(),
                        fontWeight = weight(k),
                        fontStyle = style(k),
                        fontFamily = fam,
                        letterSpacing = if (ls.isFinite() && ls != 0f) (ls * scale).dp.toSp() else TextUnit.Unspecified,
                        fontFeatureSettings = p.features(k),
                    ),
                    start,
                    end,
                )
            }
        }
        Triple(annotated, baseStyle, placeholders)
    }

    private fun resolvedLineHeight(fontSize: Float, lh: Float, unit: Int, scale: Float): Float {
        if (!lh.isFinite() || lh <= 0f) return 0f
        return when (unit) {
            NvRuntimeAbi.LINE_HEIGHT_POINTS -> lh * scale
            NvRuntimeAbi.LINE_HEIGHT_PERCENT -> fontSize * lh / 100f
            else -> 0f
        }
    }

    private fun minContentAnnotatedPx(
        text: AnnotatedString,
        style: TextStyle,
        placeholders: List<AnnotatedString.Range<Placeholder>>,
    ): Int {
        var widest = 1
        var start = 0
        for (i in 0..text.length) {
            if (i == text.length || text[i].isWhitespace()) {
                if (i > start) {
                    val subPh = if (placeholders.isEmpty()) emptyList() else placeholders.mapNotNull { ph ->
                        if (ph.start >= start && ph.end <= i) {
                            AnnotatedString.Range(ph.item, ph.start - start, ph.end - start)
                        } else null
                    }
                    widest = maxOf(widest, measurer.measure(text.subSequence(start, i), style, placeholders = subPh).size.width)
                }
                start = i + 1
            }
        }
        return widest
    }

    private fun minContentPx(text: String, style: TextStyle): Int {
        var widest = 1
        var start = 0
        for (i in 0..text.length) {
            if (i == text.length || text[i].isWhitespace()) {
                if (i > start) widest = maxOf(widest, measurer.measure(text.substring(start, i), style).size.width)
                start = i + 1
            }
        }
        return widest
    }

    private companion object {
        const val MAX_CONSTRAINT_PX = (1 shl 18) - 2f
    }
}
