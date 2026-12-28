package io.github.nativeview.compose

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.DeviceFontFamilyName
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.BaselineShift
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.FontSettings
import io.github.nativeview.host.ParagraphView
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables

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
 * Core's baseline shift (dp, positive raises) as a Compose [BaselineShift], dividing by actual
 * font ascent (since Compose multiplies `textPaint.ascent()`, not font size).
 */
internal fun baselineShiftOf(
    shift: Float,
    fontSize: Float,
    weight: Int = SceneSemantics.DEFAULT_FONT_WEIGHT,
    italic: Boolean = false,
    family: String? = null,
    variations: FontSettings? = null,
): BaselineShift? = composeBaselineShift(shift, fontSize, weight, italic, family, variations)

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

internal fun sanitizeFontScale(scale: Float): Float =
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
    val scale = sanitizeFontScale(fontScale)
    val baseStyle = node.textStyle.toCompose(density, fontScale)
    val hasShift = node.runs.any { !it.placeholder && it.baselineShift != 0f }
    val style = if (hasShift && baseStyle.lineHeight == TextUnit.Unspecified) {
        val lh = composeUnshiftedLineHeightDp(
            node.textStyle.fontSize * scale, node.textStyle.fontWeight, node.textStyle.italic,
            node.textStyle.fontFamily.ifEmpty { null }, node.textStyle.fontVariations,
        )
        with(density) {
            baseStyle.copy(
                lineHeight = lh.dp.toSp(),
                lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Proportional, LineHeightStyle.Trim.None),
            )
        }
    } else baseStyle
    val inlineContent = if (node.runs.isNotEmpty()) composeInlineContentForRuns(node.runs, density, scale) else emptyMap()
    var layoutResult by remember(node.id) { mutableStateOf<TextLayoutResult?>(null) }
    val decoCache = remember(node.id) { NvDecoStrokeCache() }
    val scalePx = with(density) { scale.dp.toPx() }
    val decoMod = Modifier.nvStyledTextDecorations(node, layoutResult, scalePx, decoCache)
    val full = node.accessibilityText
    val spoken = if (full != null) Modifier.semantics { text = AnnotatedString(full) } else Modifier
    if (visible && isTextSelectable(node.textStyle.userSelect)) {
        SelectionContainer(modifier = base) {
            if (node.runs.isNotEmpty()) {
                BasicText(
                    node.runs.toAnnotatedString(density, fontScale, node.textStyle.fontFamily, node.textStyle.fontVariations),
                    Modifier.fillMaxSize().then(decoMod).then(spoken),
                    style = style,
                    inlineContent = inlineContent,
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
            inlineContent = inlineContent,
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
        for (idx in this@toAnnotatedString.indices) {
            val run = this@toAnnotatedString[idx]
            if (run.placeholder) {
                appendInlineContent("$INLINE_PLACEHOLDER_PREFIX$idx", "\uFFFC")
                continue
            }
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
                    baselineShift = baselineShiftOf(run.baselineShift, run.fontSize, run.fontWeight, run.italic, effFamily.ifEmpty { null }, run.fontVariations),
                    textDecoration = if (decos.isEmpty()) TextDecoration.None else TextDecoration.combine(decos),
                ),
                start,
                end,
            )
        }
    }
}

