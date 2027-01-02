package io.github.nativeview.compose

import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.TextLayoutResult
import io.github.nativeview.host.DecorationStroke
import io.github.nativeview.host.generated.NvTables.Values.TextDecoration
import io.github.nativeview.host.generated.NvTables.Values.TextDecorationStyle
import kotlin.math.round

internal class NvDecoStrokeCache {
    val wavePath: Path = Path()
    val stroke = DecorationStroke()
    private val dotted = HashMap<Int, PathEffect>(4)
    private val dashed = HashMap<Int, PathEffect>(4)

    fun dotted(thick: Float): PathEffect {
        val key = thick.toRawBits()
        dotted[key]?.let { return it }
        if (dotted.size >= 16) dotted.clear()
        return PathEffect.dashPathEffect(floatArrayOf(thick, thick * 1.6f), 0f).also { dotted[key] = it }
    }

    fun dashed(thick: Float): PathEffect {
        val key = thick.toRawBits()
        dashed[key]?.let { return it }
        if (dashed.size >= 16) dashed.clear()
        return PathEffect.dashPathEffect(floatArrayOf(thick * 4f, thick * 2f), 0f).also { dashed[key] = it }
    }
}

/** A rule on whole rows of pixels. */
private fun DrawScope.crispRule(x0: Float, x1: Float, center: Float, thick: Float, color: Color) =
    drawRect(color, Offset(x0, round(center - thick * 0.5f)), Size(x1 - x0, maxOf(1f, round(thick))))

private fun DrawScope.strokeRule(x0: Float, x1: Float, y: Float, style: Int, color: Color, cache: NvDecoStrokeCache) {
    val stroke = cache.stroke
    val thick = stroke.thickness
    when (style) {
        TextDecorationStyle.DOUBLE -> {
            crispRule(x0, x1, y - stroke.pitch * 0.5f, thick, color)
            crispRule(x0, x1, y + stroke.pitch * 0.5f, thick, color)
        }
        TextDecorationStyle.DOTTED -> drawLine(color, Offset(x0, y), Offset(x1, y), thick, pathEffect = cache.dotted(thick))
        TextDecorationStyle.DASHED -> drawLine(color, Offset(x0, y), Offset(x1, y), thick, pathEffect = cache.dashed(thick))
        TextDecorationStyle.WAVY -> {
            val path = cache.wavePath
            path.reset()
            path.moveTo(x0, y)
            var x = x0
            var sign = 1f
            while (x < x1) {
                val next = minOf(x + stroke.waveHalf, x1)
                path.quadraticTo((x + next) * 0.5f, y + sign * stroke.waveAmplitude, next, y)
                x = next
                sign = -sign
            }
            drawPath(path, color = color, style = Stroke(width = thick))
        }
        else -> crispRule(x0, x1, y, thick, color)
    }
}

private val LINES = intArrayOf(TextDecoration.UNDERLINE, TextDecoration.OVERLINE, TextDecoration.LINE_THROUGH)

private fun DrawScope.drawLines(
    layout: TextLayoutResult, line: Int, x0: Float, x1: Float, lines: Int, style: Int, color: Color,
    own: NvTextLine, scalePx: Float, sizePx: Float, shiftPx: Float, cache: NvDecoStrokeCache,
) {
    if (lines == 0 || x1 <= x0 || color.alpha == 0f) return
    val baseline = layout.getLineBaseline(line)
    for (kind in LINES) {
        if (lines and kind == 0) continue
        cache.stroke.place(
            kind, style, own.thickness, own.underlineOffset, scalePx, sizePx,
            layout.getLineTop(line) - baseline, layout.getLineBottom(line) - baseline,
        )
        strokeRule(x0, x1, baseline - shiftPx + cache.stroke.center, style, color, cache)
    }
}

/** Draws the lines that the text of Compose has no form for: underlines/overlines behind glyphs, line-through above. */
internal fun Modifier.nvStyledTextDecorations(
    node: NvNode,
    layoutState: TextLayoutResult?,
    scalePx: Float,
    cache: NvDecoStrokeCache,
): Modifier {
    val hasCustom = if (node.runs.isNotEmpty()) {
        node.runs.any { !it.hidden && it.customLines != 0 }
    } else {
        DecorationStroke.custom(node.textStyle.decoration, node.textStyle.decorationStyle, false) != 0
    }
    if (!hasCustom) return this
    return drawWithContent {
        drawNodeLines(node, layoutState, scalePx, cache, behind = true)
        drawContent()
        drawNodeLines(node, layoutState, scalePx, cache, behind = false)
    }
}

/** Underlines and overlines lie behind the glyphs, but over the background of their run. */
private fun DrawScope.drawNodeLines(
    node: NvNode, layoutState: TextLayoutResult?, scalePx: Float, cache: NvDecoStrokeCache, behind: Boolean,
) {
    fun pass(lines: Int, filled: Boolean): Int {
        val under = if (filled) 0 else lines and TextDecoration.LINE_THROUGH.inv()
        return if (behind) under else lines and under.inv()
    }
    val layout = layoutState ?: return
    if (node.runs.isEmpty()) {
        val custom = DecorationStroke.custom(node.textStyle.decoration, node.textStyle.decorationStyle, false)
        val col = argb(node.textStyle.color)
        for (line in 0 until layout.lineCount) {
            drawLines(
                layout, line, layout.getLineLeft(line), layout.getLineRight(line), pass(custom, false),
                node.textStyle.decorationStyle, col, NvTextLine.Auto, scalePx, node.textStyle.fontSize * scalePx, 0f, cache,
            )
        }
        return
    }
    val textLen = layout.layoutInput.text.length
    if (textLen <= 0) return
    var off = 0
    for (run in node.runs) {
        val len = run.text.length
        val end = off + len
        if (len > 0 && !run.hidden && run.customLines != 0) {
            val s = off.coerceIn(0, textLen)
            val e = end.coerceIn(s, textLen)
            if (e > s) {
                val firstLine = layout.getLineForOffset(s)
                val lastLine = layout.getLineForOffset(e - 1)
                val col = argb(run.decorationLine.color ?: run.color)
                val runSize = if (run.fontSize.isFinite() && run.fontSize > 0f) run.fontSize else node.textStyle.fontSize
                val passed = pass(run.customLines, (run.background ushr 24) != 0)
                if (passed != 0) {
                    for (line in firstLine..lastLine) {
                        // Letter boxes, not cursor positions: at the end of a line of the other
                        // direction a cursor stands on the paragraph's side, not on the letter's.
                        val start = maxOf(s, layout.getLineStart(line))
                        val last = minOf(e, layout.getLineEnd(line, visibleEnd = true)) - 1
                        if (last < start) continue // A blank line.
                        val from = layout.getBoundingBox(start)
                        val to = layout.getBoundingBox(last)
                        val x0 = minOf(from.left, to.left)
                        val x1 = maxOf(from.right, to.right)
                        drawLines(
                            layout, line, x0, x1, passed, run.decorationStyle, col, run.decorationLine,
                            scalePx, runSize * scalePx, run.baselineShift * scalePx, cache,
                        )
                    }
                }
            }
        }
        off = end
    }
}
