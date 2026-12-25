package io.github.nativeview.compose

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.clickable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.LinearGradientShader
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.Shader
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.TextLayoutResult
import io.github.nativeview.host.BoxShapeNative
import io.github.nativeview.host.ClipGeometry
import io.github.nativeview.host.generated.NvTables

/** Click handler that gates native taps against active `clip-path` and `border_shape` without consuming outside hits. */
internal fun Modifier.nvClickable(node: NvNode, visible: Boolean, density: Float, onClick: () -> Unit): Modifier {
    if (!visible || node.pointerEventsNone || !node.pressable) return this
    val clip = node.box.clipPath
    val borderShape = node.box.borderShape
    if (clip == null && borderShape == null) return clickable(onClick = onClick)
    fun hits(x: Float, y: Float, w: Float, h: Float): Boolean {
        if (clip != null && !BoxShapeNative.containsPointScaled(clip.bytes, x, y, w, h, density)) return false
        if (borderShape != null && !BoxShapeNative.containsPointScaled(borderShape.bytes, x, y, w, h, density)) return false
        return true
    }
    return pointerInput(node.id, clip, borderShape, density) {
        awaitPointerEventScope {
            while (true) {
                val down = awaitPointerEvent(PointerEventPass.Main).primaryPressDown() ?: continue
                if (!hits(down.position.x, down.position.y, size.width.toFloat(), size.height.toFloat())) continue
                down.consume()
                while (true) {
                    val ev = awaitPointerEvent(PointerEventPass.Main)
                    val cur = ev.changes.firstOrNull { it.id == down.id } ?: break
                    if (!cur.pressed) {
                        if (!cur.isConsumed && cur.position.x >= 0f && cur.position.y >= 0f &&
                            cur.position.x <= size.width && cur.position.y <= size.height &&
                            hits(cur.position.x, cur.position.y, size.width.toFloat(), size.height.toFloat())
                        ) {
                            cur.consume()
                            onClick()
                        }
                        break
                    }
                }
            }
        }
    }
}

/** Offscreen-composited `BlendMode.DstIn` fading-edge mask on an overflowing scroll viewport. */
internal fun Modifier.nvFadingEdges(node: NvNode, across: ScrollState, down: ScrollState, density: Float): Modifier {
    val canScrollY = node.scrollsVertically && node.scrollContentHeight > node.height + 0.5f
    val canScrollX = node.scrollsHorizontally && node.scrollContentWidth > node.width + 0.5f
    if (node.fadingEdgeLength <= 0f || (!canScrollX && !canScrollY)) return this
    val pos = FloatArray(4)
    val alp = FloatArray(4)
    val colors = ArrayList<Color>(4).apply { repeat(4) { add(Color.Black) } }
    val stops = ArrayList<Float>(4).apply { repeat(4) { add(0f) } }
    val paint = Paint().apply { blendMode = BlendMode.DstIn }
    var yW = -1f; var yH = -1f; var yScroll = Float.NaN; var yContent = -1f; var yLen = -1f
    var yShader: Shader? = null
    var xW = -1f; var xH = -1f; var xScroll = Float.NaN; var xContent = -1f; var xLen = -1f
    var xShader: Shader? = null
    fun buildShader(horiz: Boolean, scrollPx: Float, contentPx: Float, vpPx: Float, lenPx: Float): Shader? {
        if (!ClipGeometry.FadingEdge.resolveAxisStops(scrollPx, contentPx, vpPx, lenPx, pos, alp)) return null
        for (k in 0 until 4) {
            stops[k] = pos[k]
            colors[k] = if (alp[k] > 0.5f) Color.Black else Color.Transparent
        }
        return LinearGradientShader(
            from = Offset.Zero,
            to = if (horiz) Offset(vpPx, 0f) else Offset(0f, vpPx),
            colors = colors,
            colorStops = stops,
            tileMode = TileMode.Clamp,
        )
    }
    return graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen).drawWithContent {
        drawContent()
        val lenPx = node.fadingEdgeLength * density
        val canvas = drawContext.canvas
        if (canScrollY) {
            val sy = down.value.toFloat()
            val ch = node.scrollContentHeight * density
            if (yW != size.width || yH != size.height || yScroll != sy || yContent != ch || yLen != lenPx) {
                yW = size.width; yH = size.height; yScroll = sy; yContent = ch; yLen = lenPx
                yShader = buildShader(false, sy, ch, size.height, lenPx)
            }
            yShader?.let { sh -> paint.shader = sh; canvas.drawRect(0f, 0f, size.width, size.height, paint) }
        }
        if (canScrollX) {
            val sx = across.value.toFloat()
            val cw = node.scrollContentWidth * density
            if (xW != size.width || xH != size.height || xScroll != sx || xContent != cw || xLen != lenPx) {
                xW = size.width; xH = size.height; xScroll = sx; xContent = cw; xLen = lenPx
                xShader = buildShader(true, sx, cw, size.width, lenPx)
            }
            xShader?.let { sh -> paint.shader = sh; canvas.drawRect(0f, 0f, size.width, size.height, paint) }
        }
        paint.shader = null
    }
}

internal class NvDecoStrokeCache {
    val wavePath: Path = Path()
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

private fun DrawScope.strokeStyledRule(
    x0: Float, x1: Float, y: Float, style: Int, color: Color, thick: Float, cache: NvDecoStrokeCache,
) {
    if (x1 <= x0) return
    when (style) {
        NvTables.Values.TextDecorationStyle.DOUBLE -> {
            val off = maxOf(1.5f, thick * 1.4f) * 0.5f
            drawLine(color, Offset(x0, y - off), Offset(x1, y - off), strokeWidth = thick)
            drawLine(color, Offset(x0, y + off), Offset(x1, y + off), strokeWidth = thick)
        }
        NvTables.Values.TextDecorationStyle.DOTTED -> drawLine(
            color, Offset(x0, y), Offset(x1, y), strokeWidth = thick, pathEffect = cache.dotted(thick),
        )
        NvTables.Values.TextDecorationStyle.DASHED -> drawLine(
            color, Offset(x0, y), Offset(x1, y), strokeWidth = thick, pathEffect = cache.dashed(thick),
        )
        NvTables.Values.TextDecorationStyle.WAVY -> {
            val path = cache.wavePath
            path.reset()
            val amp = maxOf(1.5f, thick * 1.25f)
            val half = maxOf(3f, thick * 2.5f)
            path.moveTo(x0, y)
            var x = x0
            var sign = 1f
            while (x < x1) {
                val next = minOf(x + half, x1)
                path.quadraticTo((x + next) * 0.5f, y + sign * amp, next, y)
                x = next
                sign = -sign
            }
            drawPath(path, color = color, style = Stroke(width = thick))
        }
        else -> drawLine(color, Offset(x0, y), Offset(x1, y), strokeWidth = thick)
    }
}

private fun DrawScope.drawLineDeco(
    layout: TextLayoutResult, line: Int, x0: Float, x1: Float, deco: Int, style: Int, color: Color, thick: Float,
    cache: NvDecoStrokeCache,
) {
    val top = layout.getLineTop(line)
    val bot = layout.getLineBottom(line)
    val base = layout.getLineBaseline(line)
    val solid = style == NvTables.Values.TextDecorationStyle.SOLID
    if (!solid && (deco and NvTables.Values.TextDecoration.UNDERLINE) != 0) {
        strokeStyledRule(x0, x1, minOf(bot - thick, base + thick * 1.6f), style, color, thick, cache)
    }
    if ((deco and NvTables.Values.TextDecoration.OVERLINE) != 0) {
        strokeStyledRule(x0, x1, top + thick * 0.8f, style, color, thick, cache)
    }
    if (!solid && (deco and NvTables.Values.TextDecoration.LINE_THROUGH) != 0) {
        strokeStyledRule(x0, x1, (top + base) * 0.55f, style, color, thick, cache)
    }
}

private fun needsStyledDeco(deco: Int, style: Int): Boolean =
    deco != 0 && (style != NvTables.Values.TextDecorationStyle.SOLID || (deco and NvTables.Values.TextDecoration.OVERLINE) != 0)

internal fun Modifier.nvStyledTextDecorations(
    node: NvNode,
    layoutState: TextLayoutResult?,
    scalePx: Float,
    cache: NvDecoStrokeCache,
): Modifier {
    val hasCustom = if (node.runs.isNotEmpty()) {
        node.runs.any { needsStyledDeco(it.decoration, it.decorationStyle) }
    } else {
        needsStyledDeco(node.textStyle.decoration, node.textStyle.decorationStyle)
    }
    if (!hasCustom) return this
    return drawWithContent {
        drawContent()
        val layout = layoutState ?: return@drawWithContent
        if (node.runs.isEmpty()) {
            val thick = maxOf(1f, (node.textStyle.fontSize * scalePx) / 14f)
            val col = argb(node.textStyle.color)
            for (line in 0 until layout.lineCount) {
                drawLineDeco(
                    layout, line, layout.getLineLeft(line), layout.getLineRight(line),
                    node.textStyle.decoration, node.textStyle.decorationStyle, col, thick, cache,
                )
            }
            return@drawWithContent
        }
        val textLen = layout.layoutInput.text.length
        if (textLen <= 0) return@drawWithContent
        var off = 0
        for (run in node.runs) {
            val len = run.text.length
            val end = off + len
            if (len > 0 && !run.hidden && needsStyledDeco(run.decoration, run.decorationStyle)) {
                val s = off.coerceIn(0, textLen)
                val e = end.coerceIn(s, textLen)
                if (e > s) {
                    val firstLine = layout.getLineForOffset(s)
                    val lastLine = layout.getLineForOffset(e - 1)
                    val col = argb(run.color)
                    val runSize = if (run.fontSize.isFinite() && run.fontSize > 0f) run.fontSize else node.textStyle.fontSize
                    val runThick = maxOf(1f, (runSize * scalePx) / 14f)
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
                        drawLineDeco(layout, line, x0, x1, run.decoration, run.decorationStyle, col, runThick, cache)
                    }
                }
            }
            off = end
        }
    }
}
