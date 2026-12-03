package dev.nve.compose

import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalAutofillManager
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.DeviceFontFamilyName
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import dev.nve.host.NativeRuntime
import dev.nve.host.SceneSemantics
import dev.nve.host.Utf8
import dev.nve.host.generated.NveRuntimeAbi
import dev.nve.host.generated.NveTables
import kotlin.math.ceil

internal fun composeTextAlign(align: Int): TextAlign = when (align) {
    NveTables.Values.TextAlign.CENTER -> TextAlign.Center
    NveTables.Values.TextAlign.RIGHT -> TextAlign.Right
    NveTables.Values.TextAlign.LEFT -> TextAlign.Left
    NveTables.Values.TextAlign.END -> TextAlign.End
    NveTables.Values.TextAlign.JUSTIFY -> TextAlign.Justify
    else -> TextAlign.Start
}

internal fun composeTextDirection(baseDirection: Int): TextDirection = when (baseDirection) {
    NveRuntimeAbi.BASE_DIR_RTL -> TextDirection.Rtl
    NveRuntimeAbi.BASE_DIR_LTR -> TextDirection.Ltr
    else -> TextDirection.Content
}

internal fun composeFontFamily(fontFamily: String?): FontFamily? {
    if (fontFamily.isNullOrBlank()) return null
    var pos = 0
    val len = fontFamily.length
    var sawNonEmpty = false
    while (pos < len) {
        var comma = fontFamily.indexOf(',', pos)
        if (comma < 0) comma = len
        val raw = fontFamily.substring(pos, comma).trim()
        pos = comma + 1
        val token = if (raw.length >= 2 && ((raw.startsWith('"') && raw.endsWith('"')) || (raw.startsWith('\'') && raw.endsWith('\'')))) {
            raw.substring(1, raw.length - 1).trim()
        } else {
            raw
        }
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

/** Runtime text style → Compose: sizes are dp (logical points), independent of the font scale. */
internal fun NveTextStyle.toCompose(density: Density): TextStyle = with(density) {
    TextStyle(
        color = argb(color),
        fontSize = fontSize.dp.toSp(),  // sanitized by SceneSemantics.TextStyle
        fontWeight = FontWeight(fontWeight.coerceIn(1, 1000)),
        fontStyle = if (italic) FontStyle.Italic else FontStyle.Normal,
        fontFamily = composeFontFamily(fontFamily),
        textAlign = composeTextAlign(align),
        textDirection = composeTextDirection(baseDirection),
    )
}

/** Compiled multi-run paragraph → Compose [AnnotatedString] with per-run colors, backgrounds, fonts, and decorations. */
internal fun List<NveTextRun>.toAnnotatedString(density: Density): AnnotatedString = with(density) {
    buildAnnotatedString {
        for (run in this@toAnnotatedString) {
            val start = length
            append(run.text)
            val end = length
            if (end <= start) continue
            val decos = ArrayList<TextDecoration>(2)
            if ((run.decoration and NveTables.Values.TextDecoration.UNDERLINE) != 0) decos.add(TextDecoration.Underline)
            if ((run.decoration and NveTables.Values.TextDecoration.LINE_THROUGH) != 0) decos.add(TextDecoration.LineThrough)
            addStyle(
                SpanStyle(
                    color = if (run.hidden) Color.Transparent else argb(run.color),
                    background = if (!run.hidden && (run.background ushr 24) != 0) argb(run.background) else Color.Unspecified,
                    fontSize = run.fontSize.dp.toSp(),
                    fontWeight = FontWeight(run.fontWeight.coerceIn(1, 1000)),
                    fontStyle = if (run.italic) FontStyle.Italic else FontStyle.Normal,
                    fontFamily = composeFontFamily(run.fontFamily),
                    letterSpacing = if (run.letterSpacing != 0f) run.letterSpacing.dp.toSp() else TextUnit.Unspecified,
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
class NveComposeTextMeasurer(private val measurer: TextMeasurer, private val density: Density) : NativeRuntime.TextMeasurer {
    override fun measure(text: String, fontSize: Float, fontWeight: Int, maxWidth: Float, out: FloatArray) {
        val size = if (fontSize.isFinite() && fontSize > 0f) fontSize else SceneSemantics.DEFAULT_FONT_SIZE
        val style = NveTextStyle(fontSize = size, fontWeight = fontWeight).toCompose(density)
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

    override fun measureParagraph(
        text: String,
        runStarts: IntArray,
        runEnds: IntArray,
        fontSizes: FloatArray,
        fontWeights: IntArray,
        fontStyles: IntArray,
        fontFamilies: Array<String>,
        letterSpacings: FloatArray,
        lineHeights: FloatArray,
        lineHeightUnits: IntArray,
        textAlign: Int,
        baseDirection: Int,
        maxLines: Int,
        whiteSpace: Int,
        wordBreak: Int,
        overflowWrap: Int,
        maxWidth: Float,
        out: FloatArray,
    ) {
        if (runStarts.isEmpty()) {
            measure(text, SceneSemantics.DEFAULT_FONT_SIZE, SceneSemantics.DEFAULT_FONT_WEIGHT, maxWidth, out)
            return
        }
        val (annotated, baseStyle) = buildParagraphAnnotated(
            text, runStarts, runEnds, fontSizes, fontWeights, fontStyles, fontFamilies,
            letterSpacings, lineHeights, lineHeightUnits, textAlign, baseDirection,
        )
        val noWrap = whiteSpace == NveTables.Values.WhiteSpace.NO_WRAP || whiteSpace == NveTables.Values.WhiteSpace.PRE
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

    override fun hitTestParagraph(
        text: String,
        runStarts: IntArray,
        runEnds: IntArray,
        runNodeIds: IntArray,
        runFlags: IntArray,
        fontSizes: FloatArray,
        fontWeights: IntArray,
        fontStyles: IntArray,
        fontFamilies: Array<String>,
        letterSpacings: FloatArray,
        lineHeights: FloatArray,
        lineHeightUnits: IntArray,
        textAlign: Int,
        baseDirection: Int,
        maxLines: Int,
        whiteSpace: Int,
        wordBreak: Int,
        overflowWrap: Int,
        boxWidth: Float,
        x: Float,
        y: Float,
    ): Int {
        if (text.isEmpty() || runStarts.isEmpty() || !x.isFinite() || !y.isFinite() || x < 0f || y < 0f) return 0
        val (annotated, baseStyle) = buildParagraphAnnotated(
            text, runStarts, runEnds, fontSizes, fontWeights, fontStyles, fontFamilies,
            letterSpacings, lineHeights, lineHeightUnits, textAlign, baseDirection,
        )
        val noWrap = whiteSpace == NveTables.Values.WhiteSpace.NO_WRAP || whiteSpace == NveTables.Values.WhiteSpace.PRE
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
        if (result.lineCount == 0 || yPx >= result.size.height.toFloat()) return 0
        val line = result.getLineForVerticalPosition(yPx)
        if (line < 0 || line >= result.lineCount) return 0
        if (yPx < result.getLineTop(line) || yPx >= result.getLineBottom(line)) return 0
        if (xPx < result.getLineLeft(line) || xPx >= result.getLineRight(line)) return 0
        var offset = result.getOffsetForPosition(Offset(xPx, yPx))
        val lineEnd = result.getLineEnd(line, visibleEnd = true)
        if (offset >= lineEnd && offset > result.getLineStart(line)) offset -= 1
        if (offset < result.getLineStart(line) || offset >= lineEnd) return 0
        for (k in runStarts.indices) {
            if (offset >= runStarts[k] && offset < runEnds[k]) {
                return if ((runFlags[k] and NveRuntimeAbi.TEXT_RUN_FLAG_HIDDEN) != 0) 0 else runNodeIds[k]
            }
        }
        return 0
    }

    private fun buildParagraphAnnotated(
        text: String,
        runStarts: IntArray,
        runEnds: IntArray,
        fontSizes: FloatArray,
        fontWeights: IntArray,
        fontStyles: IntArray,
        fontFamilies: Array<String>,
        letterSpacings: FloatArray,
        lineHeights: FloatArray,
        lineHeightUnits: IntArray,
        textAlign: Int,
        baseDirection: Int,
    ): Pair<AnnotatedString, TextStyle> = with(density) {
        val baseSize = if (fontSizes[0].isFinite() && fontSizes[0] > 0f) fontSizes[0] else SceneSemantics.DEFAULT_FONT_SIZE
        val baseLh = resolvedLineHeight(baseSize, lineHeights[0], lineHeightUnits[0])
        val baseFamily = if (fontFamilies.isNotEmpty()) composeFontFamily(fontFamilies[0]) else null
        val baseStyle = TextStyle(
            fontSize = baseSize.dp.toSp(),
            fontWeight = FontWeight(fontWeights[0].coerceIn(1, 1000)),
            fontStyle = if (fontStyles[0] != NveTables.Values.FontStyle.NORMAL) FontStyle.Italic else FontStyle.Normal,
            fontFamily = baseFamily,
            textAlign = composeTextAlign(textAlign),
            textDirection = composeTextDirection(baseDirection),
            lineHeight = if (baseLh > 0f) baseLh.dp.toSp() else TextUnit.Unspecified,
        )
        val annotated = buildAnnotatedString {
            append(text)
            for (k in runStarts.indices) {
                val start = runStarts[k].coerceIn(0, text.length)
                val end = runEnds[k].coerceIn(start, text.length)
                if (end <= start) continue
                val fs = if (fontSizes[k].isFinite() && fontSizes[k] > 0f) fontSizes[k] else SceneSemantics.DEFAULT_FONT_SIZE
                val fam = if (k < fontFamilies.size) composeFontFamily(fontFamilies[k]) else null
                val ls = if (letterSpacings[k].isFinite() && letterSpacings[k] != 0f) letterSpacings[k].dp.toSp() else TextUnit.Unspecified
                addStyle(
                    SpanStyle(
                        fontSize = fs.dp.toSp(),
                        fontWeight = FontWeight(fontWeights[k].coerceIn(1, 1000)),
                        fontStyle = if (fontStyles[k] != NveTables.Values.FontStyle.NORMAL) FontStyle.Italic else FontStyle.Normal,
                        fontFamily = fam,
                        letterSpacing = ls,
                    ),
                    start,
                    end,
                )
            }
        }
        annotated to baseStyle
    }

    private fun resolvedLineHeight(fontSize: Float, lh: Float, unit: Int): Float {
        if (!lh.isFinite() || lh <= 0f) return 0f
        return when (unit) {
            NveRuntimeAbi.LINE_HEIGHT_POINTS -> lh
            NveRuntimeAbi.LINE_HEIGHT_PERCENT -> fontSize * lh / 100f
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

/**
 * Controlled text field: the runtime value is the source of truth. A keystroke is sent (lone
 * surrogates repaired first); with a local app ([NveSurfaceController.dispatchIsSynchronous])
 * the frame is applied before `textChanged` returns, so the field shows the app's verdict at
 * once and a rejected or rewritten keystroke snaps back. While paired the echo is asynchronous:
 * the field keeps the typing, a late echo of a value it sent never clobbers newer typing, and
 * only a value it never sent (the app rewrote it) replaces the text.
 */
internal data class TextFieldEditOutcome(
    val nextValue: TextFieldValue,
    val committedText: String?,
)

/**
 * Pure IME-safe `TextFieldValue` reconciler: preserves active IME composition (`composition != null`)
 * without clamping `maxLength` or emitting `textChange`, then repairs lone surrogates and clamps
 * Unicode grapheme clusters (`BreakIterator`) once composition commits.
 */
internal fun reconcileTextFieldValue(
    previousCommittedText: String,
    incoming: TextFieldValue,
    maxLength: Int,
): TextFieldEditOutcome {
    if (incoming.composition != null) {
        return TextFieldEditOutcome(nextValue = incoming, committedText = null)
    }
    val clamped = NveTextInputHints.clampMaxLength(Utf8.wellFormed(incoming.text), maxLength)
    val sel = TextRange(
        incoming.selection.start.coerceIn(0, clamped.length),
        incoming.selection.end.coerceIn(0, clamped.length),
    )
    val next = TextFieldValue(text = clamped, selection = sel, composition = null)
    return TextFieldEditOutcome(
        nextValue = next,
        committedText = if (clamped != previousCommittedText) clamped else null,
    )
}

@Composable
internal fun NveTextField(node: NveNode, base: Modifier, controller: NveSurfaceController, enabled: Boolean) {
    val input = node.input ?: return
    var fieldValue by remember(node.id) { mutableStateOf(TextFieldValue(input.value, TextRange(input.value.length))) }
    var lastCommitted by remember(node.id) { mutableStateOf(input.value) }
    // Values sent while paired and not yet echoed, oldest first (capped at 32 like host-cxx `ControlledText`).
    val inFlight = remember(node.id) { ArrayDeque<String>() }
    LaunchedEffect(node.id, input.value) {
        val echoed = inFlight.indexOf(input.value)
        if (echoed >= 0) {
            repeat(echoed + 1) { inFlight.removeFirst() }
        } else {
            inFlight.clear()
            lastCommitted = input.value
            if (fieldValue.composition == null && fieldValue.text != input.value) {
                val sel = TextRange(
                    fieldValue.selection.start.coerceIn(0, input.value.length),
                    fieldValue.selection.end.coerceIn(0, input.value.length),
                )
                fieldValue = TextFieldValue(input.value, sel)
            }
        }
    }
    // `onFocusChanged` reports the initial (unfocused) state on attach: only transitions are events.
    var focused by remember(node.id) { mutableStateOf(false) }
    val style = node.textStyle.toCompose(LocalDensity.current)
    val autofillManager = LocalAutofillManager.current
    fun applyIncoming(incoming: TextFieldValue): String {
        val outcome = reconcileTextFieldValue(lastCommitted, incoming, input.maxLength)
        val typed = outcome.committedText
        if (typed == null) {
            fieldValue = outcome.nextValue
            return outcome.nextValue.text
        }
        return if (controller.dispatchIsSynchronous) {
            controller.textChanged(node.id, typed)
            val verdict = controller.scene[node.id]?.input?.value ?: typed
            lastCommitted = verdict
            val sel = TextRange(
                outcome.nextValue.selection.start.coerceIn(0, verdict.length),
                outcome.nextValue.selection.end.coerceIn(0, verdict.length),
            )
            fieldValue = TextFieldValue(verdict, sel)
            verdict
        } else {
            if (inFlight.size >= MAX_IN_FLIGHT_ECHOES) inFlight.removeFirst()
            inFlight.addLast(typed)
            lastCommitted = typed
            fieldValue = outcome.nextValue
            controller.textChanged(node.id, typed)
            typed
        }
    }
    val submitAction: () -> Unit = {
        val finalText = applyIncoming(fieldValue.copy(composition = null))
        autofillManager?.commit()
        controller.submit(node.id, finalText)
    }
    BasicTextField(
        value = fieldValue,
        onValueChange = { incoming -> applyIncoming(incoming) },
        enabled = enabled,
        modifier = with(NveTextInputHints) { base.applyAutofillSemantics(input.autofill) }
            .onFocusChanged {
                if (it.isFocused != focused) {
                    focused = it.isFocused
                    if (!it.isFocused && fieldValue.composition != null) {
                        applyIncoming(fieldValue.copy(composition = null))
                    }
                    controller.focusChanged(node.id, it.isFocused)
                }
            },
        readOnly = input.readOnly,
        singleLine = !input.multiline,
        textStyle = style,
        visualTransformation = if (input.secure) PasswordVisualTransformation() else VisualTransformation.None,
        keyboardOptions = NveTextInputHints.keyboardOptions(input),
        keyboardActions = KeyboardActions(
            onDone = { submitAction() },
            onSearch = { submitAction() },
        ),
        decorationBox = { field ->
            if (fieldValue.text.isEmpty() && input.placeholder.isNotEmpty()) {
                BasicText(input.placeholder, style = style.copy(color = style.color.copy(alpha = 0.5f)))
            }
            field()
        },
    )
}

private const val MAX_IN_FLIGHT_ECHOES = 32
