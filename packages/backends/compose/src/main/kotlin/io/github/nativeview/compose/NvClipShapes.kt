package io.github.nativeview.compose

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.shape.GenericShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.colorspace.ColorSpaces
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.LinearGradientShader
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shader
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.BoxShapeNative
import io.github.nativeview.host.ClipGeometry
import io.github.nativeview.host.Rgba

internal fun nvBuildContinuousPath(out: Path, x: Float, y: Float, w: Float, h: Float, r: Float) {
    ClipGeometry.emitContinuousRRect(x, y, w, h, r, object : ClipGeometry.PathSink {
        override fun moveTo(px: Float, py: Float) = out.moveTo(px, py)
        override fun lineTo(px: Float, py: Float) = out.lineTo(px, py)
        override fun cubicTo(c1x: Float, c1y: Float, c2x: Float, c2y: Float, px: Float, py: Float) =
            out.cubicTo(c1x, c1y, c2x, c2y, px, py)
        override fun close() = out.close()
    })
}

internal fun nvCornerShapePx(radiusDp: Float, continuous: Boolean, density: Float): Shape = when {
    radiusDp <= 0f -> RectangleShape
    !continuous -> RoundedCornerShape(radiusDp.dp)
    else -> {
        val rPx = radiusDp * density
        GenericShape { size, _ -> nvBuildContinuousPath(this, 0f, 0f, size.width, size.height, rPx) }
    }
}

internal fun nvClipPathShape(shape: ClipGeometry.ClipShape, density: Float): Shape = GenericShape { size, _ ->
    val w = size.width
    val h = size.height
    if (w <= 0f || h <= 0f) return@GenericShape
    when (shape.kind) {
        ClipGeometry.ClipShape.KIND_INSET -> {
            val ir = shape.resolveInsetRect(w, h, density)
            if (ir != null) {
                if (ir.radius > 0f) addRoundRect(RoundRect(ir.x, ir.y, ir.x + ir.w, ir.y + ir.h, CornerRadius(ir.radius, ir.radius)))
                else addRect(Rect(ir.x, ir.y, ir.x + ir.w, ir.y + ir.h))
            }
        }
        ClipGeometry.ClipShape.KIND_CIRCLE -> {
            val rad = ClipGeometry.ClipShape.resolveCircleRadiusPx(shape.c, w, h)
            if (rad > 0f) {
                val cx = shape.a * w; val cy = shape.b * h
                addOval(Rect(cx - rad, cy - rad, cx + rad, cy + rad))
            }
        }
        ClipGeometry.ClipShape.KIND_ELLIPSE -> {
            val rx = maxOf(0f, shape.c * w); val ry = maxOf(0f, shape.d * h)
            if (rx > 0f && ry > 0f) {
                val cx = shape.a * w; val cy = shape.b * h
                addOval(Rect(cx - rx, cy - ry, cx + rx, cy + ry))
            }
        }
        ClipGeometry.ClipShape.KIND_POLYGON -> {
            fillType = PathFillType.EvenOdd
            val pts = shape.points
            if (pts != null && pts.size >= 6) {
                moveTo(pts[0] * w, pts[1] * h)
                var k = 2
                while (k + 1 < pts.size) { lineTo(pts[k] * w, pts[k + 1] * h); k += 2 }
                close()
            }
        }
    }
}

/** Click handler that gates native taps against active `clip-path` and `border_shape` without consuming outside hits. */
internal fun Modifier.nvClickable(node: NvNode, visible: Boolean, density: Float, onClick: () -> Unit): Modifier {
    if (!visible || node.pointerEventsNone || !node.pressable) return this
    val clip = node.box.clipPath?.takeIf { it.isActive() }
    val borderShape = node.box.borderShape
    if (clip == null && borderShape == null) return clickable(onClick = onClick)
    fun hits(x: Float, y: Float, w: Float, h: Float): Boolean {
        if (clip != null && !clip.containsPoint(x, y, w, h, density)) return false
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

internal fun nvBackgroundColor(fill: BackgroundFill): Color {
    if (fill.isSolid) return Color(Rgba.toArgb(fill.solidRgba))
    val a = fill.a.coerceIn(0f, 1f)
    val inUnit = fill.r in 0f..1f && fill.g in 0f..1f && fill.b in 0f..1f
    if (inUnit) {
        when (fill.colorSpace) {
            BackgroundFill.ColorSpace.SRGB -> return Color(fill.r, fill.g, fill.b, a, ColorSpaces.Srgb)
            BackgroundFill.ColorSpace.DISPLAY_P3 -> return Color(fill.r, fill.g, fill.b, a, ColorSpaces.DisplayP3)
            BackgroundFill.ColorSpace.REC2020 -> return Color(fill.r, fill.g, fill.b, a, ColorSpaces.Bt2020)
            else -> Unit
        }
    }
    val lin = FloatArray(3)
    fill.toLinearSrgb(lin)
    val cs = ColorSpaces.LinearExtendedSrgb
    return Color(
        lin[0].coerceIn(cs.getMinValue(0), cs.getMaxValue(0)),
        lin[1].coerceIn(cs.getMinValue(1), cs.getMaxValue(1)),
        lin[2].coerceIn(cs.getMinValue(2), cs.getMaxValue(2)),
        a,
        cs,
    )
}

internal fun nvResolveBoxFill(box: NvBox): Color? {
    val bf = box.backgroundFill
    if (bf != null) {
        if (bf.isGradient) return null
        return if (bf.hasVisibleAlpha()) nvBackgroundColor(bf) else null
    }
    return if ((box.background ushr 24) != 0) argb(box.background) else null
}
