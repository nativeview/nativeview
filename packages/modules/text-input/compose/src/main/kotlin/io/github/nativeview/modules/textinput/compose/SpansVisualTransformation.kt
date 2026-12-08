package io.github.nativeview.modules.textinput.compose

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextDecoration
import io.github.nativeview.modules.textinput.NvTextInputSpans

/**
 * Lightweight Jetpack Compose [VisualTransformation] that projects canonical [NvTextInputSpans]
 * onto `BasicTextField` via [OffsetMapping.Identity], preserving `TextFieldValue` selection,
 * undo history, and active IME composition without mutating the underlying text buffer.
 */
class SpansVisualTransformation(
    val spans: NvTextInputSpans,
) : VisualTransformation {
    override fun filter(text: AnnotatedString): TransformedText {
        if (text.isEmpty() || spans.isEmpty) {
            return TransformedText(text, OffsetMapping.Identity)
        }
        val raw = text.text
        var anyStyled = false
        val styled = buildAnnotatedString {
            append(text)
            spans.forEachClamped(raw) { span, start, end ->
                val style = span.toComposeSpanStyle() ?: return@forEachClamped
                anyStyled = true
                addStyle(style, start, end)
            }
        }
        return TransformedText(if (anyStyled) styled else text, OffsetMapping.Identity)
    }

    override fun equals(other: Any?): Boolean =
        this === other || (other is SpansVisualTransformation && spans == other.spans)

    override fun hashCode(): Int = spans.hashCode()
}

internal fun NvTextInputSpans.Span.toComposeSpanStyle(): SpanStyle? {
    if (!hasStyle()) return null
    val color = if (colorRgba != 0) Color(colorArgb()) else Color.Unspecified
    val background = if (backgroundRgba != 0) Color(backgroundArgb()) else Color.Unspecified
    val weight = if (fontWeight > 0) FontWeight(fontWeight) else null
    val fontStyle = if (isItalic) FontStyle.Italic else null
    val fontFamily = if (isMonospace) FontFamily.Monospace else null
    val decoration = when {
        isUnderline && isStrikethrough -> TextDecoration.combine(
            listOf(TextDecoration.Underline, TextDecoration.LineThrough),
        )
        isUnderline -> TextDecoration.Underline
        isStrikethrough -> TextDecoration.LineThrough
        else -> null
    }
    return SpanStyle(
        color = color,
        background = background,
        fontWeight = weight,
        fontStyle = fontStyle,
        fontFamily = fontFamily,
        textDecoration = decoration,
    )
}
