package io.github.nativeview.compose

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.DeviceFontFamilyName
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.BaselineShift
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.FontSettings
import io.github.nativeview.host.ParagraphRuns
import io.github.nativeview.host.ParagraphView
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import kotlin.math.ceil

internal fun composeTextAlign(align: Int): TextAlign = when (align) {
    NvTables.Values.TextAlign.CENTER -> TextAlign.Center
    NvTables.Values.TextAlign.RIGHT -> TextAlign.Right
    NvTables.Values.TextAlign.LEFT -> TextAlign.Left
    NvTables.Values.TextAlign.END -> TextAlign.End
    NvTables.Values.TextAlign.JUSTIFY -> TextAlign.Justify
    else -> TextAlign.Start
}

internal fun composeTextDirection(baseDirection: Int): TextDirection = when (baseDirection) {
    NvRuntimeAbi.BASE_DIR_RTL -> TextDirection.Rtl
    NvRuntimeAbi.BASE_DIR_LTR -> TextDirection.Ltr
    else -> TextDirection.Content
}

internal fun composeFontVariationSettings(fv: FontSettings?): FontVariation.Settings? {
    if (fv == null || fv.isEmpty) return null
    val settings = Array(fv.size()) { k -> FontVariation.Setting(fv.tagStringAt(k), fv.valueAt(k)) }
    return FontVariation.Settings(*settings)
}

internal fun composeFontVariationSettings(v: ParagraphView, runIndex: Int): FontVariation.Settings? {
    val off = v.runVariationOffset(runIndex)
    val len = v.runVariationCount(runIndex)
    if (len <= 0 || off < 0 || off + len > v.settingCount()) return null
    val list = ArrayList<FontVariation.Setting>(len)
    for (k in 0 until len) {
        val tag = v.settingTag(off + k)
        val value = v.settingValue(off + k)
        if (FontSettings.isValidTag(tag) && value.isFinite()) {
            list.add(FontVariation.Setting(FontSettings.tagToString(tag), if (value == 0f) 0f else value))
        }
    }
    return if (list.isEmpty()) null else FontVariation.Settings(*list.toTypedArray())
}

/**
 * Core's baseline shift (points, positive raises) as a Compose [BaselineShift], a multiple of the
 * run's font size (`null` when unshifted).
 */
internal fun baselineShiftOf(shift: Float, fontSize: Float): BaselineShift? =
    if (shift.isFinite() && shift != 0f && fontSize.isFinite() && fontSize > 0f) BaselineShift(shift / fontSize) else null

private data class VarFontKey(
    val deviceName: String,
    val weight: Int,
    val style: FontStyle,
    val variationSettings: FontVariation.Settings,
)

private const val MAX_VAR_FONT_CACHE = 64
private val varFontFamilyCache = object : LinkedHashMap<VarFontKey, FontFamily>(MAX_VAR_FONT_CACHE, 0.75f, true) {
    override fun removeEldestEntry(eldest: MutableMap.MutableEntry<VarFontKey, FontFamily>): Boolean =
        size > MAX_VAR_FONT_CACHE
}

internal fun composeFontFamily(
    fontFamily: String?,
    weight: FontWeight = FontWeight.Normal,
    style: FontStyle = FontStyle.Normal,
    variationSettings: FontVariation.Settings? = null,
): FontFamily? {
    if (variationSettings != null) {
        val deviceName = resolveDeviceFontFamilyName(fontFamily)
        val key = VarFontKey(deviceName, weight.weight, style, variationSettings)
        synchronized(varFontFamilyCache) {
            varFontFamilyCache[key]?.let { return it }
            val created = FontFamily(
                Font(
                    familyName = DeviceFontFamilyName(deviceName),
                    weight = weight,
                    style = style,
                    variationSettings = variationSettings,
                ),
            )
            varFontFamilyCache[key] = created
            return created
        }
    }
    if (fontFamily.isNullOrBlank()) return null
    var pos = 0
    val len = fontFamily.length
    var sawNonEmpty = false
    while (pos < len) {
        var comma = fontFamily.indexOf(',', pos)
        if (comma < 0) comma = len
        val raw = fontFamily.substring(pos, comma).trim()
        pos = comma + 1
        val token = stripQuotes(raw)
        if (token.isEmpty()) continue
        sawNonEmpty = true
        when (token.lowercase()) {
            "monospace", "ui-monospace" -> return FontFamily.Monospace
            "serif", "ui-serif" -> return FontFamily.Serif
            "sans-serif", "ui-sans-serif" -> return FontFamily.SansSerif
            "cursive" -> return FontFamily.Cursive
            "system-ui" -> return FontFamily.Default
            else -> {
                val created = android.graphics.Typeface.create(token, android.graphics.Typeface.NORMAL)
                if (created != null && created != android.graphics.Typeface.DEFAULT) {
                    return FontFamily(Font(DeviceFontFamilyName(token)))
                }
            }
        }
    }
    return if (sawNonEmpty) FontFamily.Default else null
}

private fun stripQuotes(raw: String): String =
    if (raw.length >= 2 && ((raw.startsWith('"') && raw.endsWith('"')) || (raw.startsWith('\'') && raw.endsWith('\'')))) {
        raw.substring(1, raw.length - 1).trim()
    } else {
        raw
    }

private fun resolveDeviceFontFamilyName(fontFamily: String?): String {
    if (fontFamily.isNullOrBlank()) return "sans-serif"
    var pos = 0
    val len = fontFamily.length
    while (pos < len) {
        var comma = fontFamily.indexOf(',', pos)
        if (comma < 0) comma = len
        val token = stripQuotes(fontFamily.substring(pos, comma).trim())
        pos = comma + 1
        if (token.isEmpty()) continue
        when (token.lowercase()) {
            "monospace", "ui-monospace" -> return "monospace"
            "serif", "ui-serif" -> return "serif"
            "sans-serif", "ui-sans-serif", "system-ui" -> return "sans-serif"
            "cursive" -> return "cursive"
            else -> {
                val created = android.graphics.Typeface.create(token, android.graphics.Typeface.NORMAL)
                if (created != null && created != android.graphics.Typeface.DEFAULT) return token
            }
        }
    }
    return "sans-serif"
}

private fun sanitizeFontScale(scale: Float): Float =
    if (scale.isFinite() && scale > 0f) scale else 1f

/** Runtime text style → Compose: sizes are dp (logical points) scaled by the active live [fontScale]. */
fun NvTextStyle.toCompose(density: Density, fontScale: Float = 1f): TextStyle = with(density) {
    val scale = sanitizeFontScale(fontScale)
    val weight = FontWeight(fontWeight.coerceIn(1, 1000))
    val style = if (italic) FontStyle.Italic else FontStyle.Normal
    val varSettings = composeFontVariationSettings(fontVariations)
    val solid = decorationStyle == NvTables.Values.TextDecorationStyle.SOLID
    val decos = ArrayList<TextDecoration>(2)
    if (solid && (decoration and NvTables.Values.TextDecoration.UNDERLINE) != 0) decos.add(TextDecoration.Underline)
    if (solid && (decoration and NvTables.Values.TextDecoration.LINE_THROUGH) != 0) decos.add(TextDecoration.LineThrough)
    TextStyle(
        color = argb(color),
        fontSize = (fontSize * scale).dp.toSp(),  // sanitized by SceneSemantics.TextStyle
        fontWeight = weight,
        fontStyle = style,
        fontFamily = composeFontFamily(fontFamily, weight, style, varSettings),
        fontFeatureSettings = fontFeatures?.toAndroidSettings(),
        textAlign = composeTextAlign(align),
        textDirection = composeTextDirection(baseDirection),
        letterSpacing = if (letterSpacing != 0f) (letterSpacing * scale).dp.toSp() else TextUnit.Unspecified,
        textDecoration = if (decos.isEmpty()) TextDecoration.None else TextDecoration.combine(decos),
    )
}

private fun isTextSelectable(userSelect: Int): Boolean =
    userSelect == NvTables.Values.UserSelect.TEXT || userSelect == NvTables.Values.UserSelect.ALL

/** Leaf `nv.text` / paragraph composable (with opt-in text selection). */
@Composable
internal fun NvLeafText(node: NvNode, base: Modifier, visible: Boolean, density: Density, fontScale: Float = 1f) {
    val style = node.textStyle.toCompose(density, fontScale)
    var layoutResult by remember(node.id) { mutableStateOf<TextLayoutResult?>(null) }
    val decoCache = remember(node.id) { NvDecoStrokeCache() }
    val scalePx = with(density) { sanitizeFontScale(fontScale).dp.toPx() }
    val decoMod = Modifier.nvStyledTextDecorations(node, layoutResult, scalePx, decoCache)
    // A `text-overflow` cut is painted; screen readers get the logical text. Applied outside the
    // text's own semantics, it replaces the painted string in the node's `text` property.
    val full = node.accessibilityText
    val spoken = if (full != null) Modifier.semantics { text = AnnotatedString(full) } else Modifier
    if (visible && isTextSelectable(node.textStyle.userSelect)) {
        SelectionContainer(modifier = base) {
            if (node.runs.isNotEmpty()) {
                BasicText(
                    node.runs.toAnnotatedString(density, fontScale, node.textStyle.fontFamily, node.textStyle.fontVariations),
                    Modifier.fillMaxSize().then(decoMod).then(spoken),
                    style = style,
                    onTextLayout = { layoutResult = it },
                )
            } else {
                BasicText(node.text, Modifier.fillMaxSize().then(decoMod).then(spoken), style = style, onTextLayout = { layoutResult = it })
            }
        }
    } else if (node.runs.isNotEmpty()) {
        BasicText(
            node.runs.toAnnotatedString(density, fontScale, node.textStyle.fontFamily, node.textStyle.fontVariations),
            base.then(decoMod).then(spoken),
            style = style,
            onTextLayout = { layoutResult = it },
        )
    } else {
        BasicText(node.text, base.then(decoMod).then(spoken), style = style, onTextLayout = { layoutResult = it })
    }
}

/** Direct `nv.text` owned by a `CONTAINER` or `SCROLL` node (mixed text + child elements). */
@Composable
internal fun NvOwnText(node: NvNode, visible: Boolean, density: Density, fontScale: Float = 1f) {
    if (node.text.isEmpty()) return
    val style = node.textStyle.toCompose(density, fontScale)
    val textMod = if (node.semantics.label.isNotEmpty()) Modifier.fillMaxSize().clearAndSetSemantics {} else Modifier.fillMaxSize()
    if (visible && !node.pressable && isTextSelectable(node.textStyle.userSelect)) {
        SelectionContainer(Modifier.fillMaxSize()) { BasicText(node.text, textMod, style = style) }
    } else {
        BasicText(node.text, textMod, style = style)
    }
}

/** Compiled multi-run paragraph → Compose [AnnotatedString] with per-run colors, backgrounds, fonts, variations, and decorations. */
internal fun List<NvTextRun>.toAnnotatedString(
    density: Density,
    fontScale: Float = 1f,
    rootFontFamily: String = "",
    rootFontVariations: FontSettings? = null,
): AnnotatedString = with(density) {
    val scale = sanitizeFontScale(fontScale)
    val rootHasVars = rootFontVariations != null && !rootFontVariations.isEmpty()
    buildAnnotatedString {
        for (run in this@toAnnotatedString) {
            val start = length
            append(run.text)
            val end = length
            if (end <= start) continue
            val solidDeco = run.decorationStyle == NvTables.Values.TextDecorationStyle.SOLID
            val decos = ArrayList<TextDecoration>(2)
            if (solidDeco && (run.decoration and NvTables.Values.TextDecoration.UNDERLINE) != 0) decos.add(TextDecoration.Underline)
            if (solidDeco && (run.decoration and NvTables.Values.TextDecoration.LINE_THROUGH) != 0) decos.add(TextDecoration.LineThrough)
            val weight = FontWeight(run.fontWeight.coerceIn(1, 1000))
            val style = if (run.italic) FontStyle.Italic else FontStyle.Normal
            val runVarSettings = composeFontVariationSettings(run.fontVariations)
            val effFamily = run.fontFamily.ifEmpty { rootFontFamily }
            val fam = when {
                runVarSettings != null -> composeFontFamily(effFamily, weight, style, runVarSettings)
                rootHasVars -> composeFontFamily(effFamily, weight, style, null) ?: FontFamily.Default
                run.fontFamily.isNotEmpty() -> composeFontFamily(run.fontFamily, weight, style, null)
                else -> null
            }
            addStyle(
                SpanStyle(
                    color = if (run.hidden) Color.Transparent else argb(run.color),
                    background = if (!run.hidden && (run.background ushr 24) != 0) argb(run.background) else Color.Unspecified,
                    fontSize = (run.fontSize * scale).dp.toSp(),
                    fontWeight = weight,
                    fontStyle = style,
                    fontFamily = fam,
                    letterSpacing = if (run.letterSpacing != 0f) (run.letterSpacing * scale).dp.toSp() else TextUnit.Unspecified,
                    fontFeatureSettings = run.fontFeatures?.toAndroidSettings(),
                    baselineShift = baselineShiftOf(run.baselineShift, run.fontSize),
                    textDecoration = if (decos.isEmpty()) TextDecoration.None else TextDecoration.combine(decos),
                ),
                start,
                end,
            )
        }
    }
}

/**
 * Host text / paragraph measurer over Compose's [TextMeasurer], so runtime layout sizes and
 * hit-tests single- and multi-run paragraphs identically to the [BasicText]s that draw them.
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
            // Unconstrained: +Inf, NaN, or wider than `Constraints` can encode.
            maxWidth.isNaN() || maxWidth * density.density >= MAX_CONSTRAINT_PX -> Constraints.Infinity
            // Min-content: the widest unbreakable word, as CSS does.
            maxWidth <= 0f -> minContentPx(text, style)
            else -> ceil(maxWidth * density.density).toInt().coerceAtLeast(1)
        }
        // An empty string still measures one line height (an empty paragraph, like a caret line).
        val result = measurer.measure(text, style, constraints = Constraints(maxWidth = maxPx))
        val widest = (0 until result.lineCount).maxOfOrNull { result.getLineRight(it) - result.getLineLeft(it) } ?: 0f
        out[0] = ceil(widest / density.density)
        out[1] = ceil(result.size.height / density.density)
    }

    override fun measureParagraphView(v: ParagraphView, maxWidth: Float, out: FloatArray) {
        if (v.runCount() == 0) {
            measure(v.text(), SceneSemantics.DEFAULT_FONT_SIZE, SceneSemantics.DEFAULT_FONT_WEIGHT, maxWidth, out)
            return
        }
        val (annotated, baseStyle) = buildParagraphAnnotated(v)
        measureAnnotated(annotated, baseStyle, v.whiteSpace(), v.maxLines(), maxWidth, out)
    }

    override fun hitTestParagraphView(v: ParagraphView, boxWidth: Float, x: Float, y: Float): Int {
        if (v.isEmpty() || v.runCount() == 0 || !x.isFinite() || !y.isFinite() || x < 0f || y < 0f) return 0
        val (annotated, baseStyle) = buildParagraphAnnotated(v)
        val offset = hitTestAnnotatedOffset(annotated, baseStyle, v.whiteSpace(), v.maxLines(), boxWidth, x, y)
        return if (offset < 0) 0 else v.hitTestNodeIdAtUtf16Offset(offset)
    }

    override fun measureParagraph(p: ParagraphRuns, maxWidth: Float, out: FloatArray) {
        if (p.size() == 0) {
            measure(p.text, SceneSemantics.DEFAULT_FONT_SIZE, SceneSemantics.DEFAULT_FONT_WEIGHT, maxWidth, out)
            return
        }
        val (annotated, baseStyle) = buildParagraphAnnotated(p)
        measureAnnotated(annotated, baseStyle, p.whiteSpace, p.maxLines, maxWidth, out)
    }

    override fun hitTestParagraph(p: ParagraphRuns, boxWidth: Float, x: Float, y: Float): Int {
        if (p.text.isEmpty() || p.size() == 0 || !x.isFinite() || !y.isFinite() || x < 0f || y < 0f) return 0
        val (annotated, baseStyle) = buildParagraphAnnotated(p)
        val offset = hitTestAnnotatedOffset(annotated, baseStyle, p.whiteSpace, p.maxLines, boxWidth, x, y)
        if (offset < 0) return 0
        for (k in 0 until p.size()) {
            if (offset >= p.starts[k] && offset < p.ends[k]) {
                return if ((p.flags[k] and NvRuntimeAbi.TEXT_RUN_FLAG_HIDDEN) != 0) 0 else p.nodeIds[k]
            }
        }
        return 0
    }

    private fun measureAnnotated(
        annotated: AnnotatedString,
        baseStyle: TextStyle,
        whiteSpace: Int,
        maxLines: Int,
        maxWidth: Float,
        out: FloatArray,
    ) {
        val noWrap = whiteSpace == NvTables.Values.WhiteSpace.NO_WRAP || whiteSpace == NvTables.Values.WhiteSpace.PRE
        val maxPx = when {
            noWrap || maxWidth.isNaN() || maxWidth * density.density >= MAX_CONSTRAINT_PX -> Constraints.Infinity
            maxWidth <= 0f -> minContentAnnotatedPx(annotated, baseStyle)
            else -> ceil(maxWidth * density.density).toInt().coerceAtLeast(1)
        }
        val result = measurer.measure(
            annotated,
            style = baseStyle,
            softWrap = !noWrap,
            maxLines = if (maxLines > 0) maxLines else Int.MAX_VALUE,
            constraints = Constraints(maxWidth = maxPx),
        )
        val widest = (0 until result.lineCount).maxOfOrNull { result.getLineRight(it) - result.getLineLeft(it) } ?: 0f
        out[0] = ceil(widest / density.density)
        out[1] = ceil(result.size.height / density.density)
    }

    private fun hitTestAnnotatedOffset(
        annotated: AnnotatedString,
        baseStyle: TextStyle,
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

    private fun buildParagraphAnnotated(v: ParagraphView): Pair<AnnotatedString, TextStyle> = with(density) {
        val scale = fontScale
        fun size(k: Int): Float {
            val s = v.runFontSize(k)
            return if (s.isFinite() && s > 0f) s else SceneSemantics.DEFAULT_FONT_SIZE
        }
        fun weight(k: Int) = FontWeight(v.runFontWeight(k).coerceIn(1, 1000))
        fun style(k: Int) = if (v.runFontStyle(k) != NvTables.Values.FontStyle.NORMAL) FontStyle.Italic else FontStyle.Normal
        val baseSize = size(0) * scale
        val baseLh = resolvedLineHeight(baseSize, v.runLineHeight(0), v.runLineHeightUnit(0), scale)
        val baseFv = composeFontVariationSettings(v, 0)
        val baseStyle = TextStyle(
            fontSize = baseSize.dp.toSp(),
            fontWeight = weight(0),
            fontStyle = style(0),
            fontFamily = composeFontFamily(v.runFontFamily(0).ifEmpty { null }, weight(0), style(0), baseFv),
            fontFeatureSettings = v.runFeaturesCss(0),
            textAlign = composeTextAlign(v.textAlign()),
            textDirection = composeTextDirection(v.baseDirection()),
            lineHeight = if (baseLh > 0f) baseLh.dp.toSp() else TextUnit.Unspecified,
        )
        val annotated = buildAnnotatedString {
            for (k in 0 until v.runCount()) {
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
                        baselineShift = baselineShiftOf(v.runBaselineShift(k), size(k)),
                    ),
                    start,
                    end,
                )
            }
        }
        annotated to baseStyle
    }

    private fun buildParagraphAnnotated(p: ParagraphRuns): Pair<AnnotatedString, TextStyle> = with(density) {
        val scale = fontScale
        fun size(k: Int) = (if (p.fontSizes[k].isFinite() && p.fontSizes[k] > 0f) p.fontSizes[k] else SceneSemantics.DEFAULT_FONT_SIZE)
        fun weight(k: Int) = FontWeight(p.fontWeights[k].coerceIn(1, 1000))
        fun style(k: Int) = if (p.fontStyles[k] != NvTables.Values.FontStyle.NORMAL) FontStyle.Italic else FontStyle.Normal
        fun variations(k: Int) = composeFontVariationSettings(FontSettings.parseSettings(p.variations(k)))
        val baseSize = size(0) * scale
        val baseLh = resolvedLineHeight(baseSize, p.lineHeights[0], p.lineHeightUnits[0], scale)
        val baseFv = variations(0)
        val baseStyle = TextStyle(
            fontSize = baseSize.dp.toSp(),
            fontWeight = weight(0),
            fontStyle = style(0),
            fontFamily = composeFontFamily(p.family(0).ifEmpty { null }, weight(0), style(0), baseFv),
            fontFeatureSettings = p.features(0),
            textAlign = composeTextAlign(p.textAlign),
            textDirection = composeTextDirection(p.baseDirection),
            lineHeight = if (baseLh > 0f) baseLh.dp.toSp() else TextUnit.Unspecified,
        )
        val annotated = buildAnnotatedString {
            append(p.text)
            for (k in 0 until p.size()) {
                val start = p.starts[k].coerceIn(0, p.text.length)
                val end = p.ends[k].coerceIn(start, p.text.length)
                if (end <= start) continue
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
                        baselineShift = baselineShiftOf(p.baselineShift(k), size(k)),
                    ),
                    start,
                    end,
                )
            }
        }
        annotated to baseStyle
    }

    private fun resolvedLineHeight(fontSize: Float, lh: Float, unit: Int, scale: Float): Float {
        if (!lh.isFinite() || lh <= 0f) return 0f
        return when (unit) {
            NvRuntimeAbi.LINE_HEIGHT_POINTS -> lh * scale
            NvRuntimeAbi.LINE_HEIGHT_PERCENT -> fontSize * lh / 100f
            else -> 0f
        }
    }

    private fun minContentAnnotatedPx(text: AnnotatedString, style: TextStyle): Int {
        var widest = 1
        var start = 0
        for (i in 0..text.length) {
            if (i == text.length || text[i].isWhitespace()) {
                if (i > start) {
                    widest = maxOf(widest, measurer.measure(text.subSequence(start, i), style).size.width)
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
        /** Widest finite `Constraints.maxWidth` used (larger widths encode as unbounded). */
        const val MAX_CONSTRAINT_PX = (1 shl 18) - 2f
    }
}

