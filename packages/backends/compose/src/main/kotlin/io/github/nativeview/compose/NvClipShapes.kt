package io.github.nativeview.compose

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.shape.GenericShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.ClipGeometry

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
            val l = shape.d * density; val t = shape.a * density; val r = w - shape.b * density; val b = h - shape.c * density
            if (r > l && b > t) {
                val cr = minOf(maxOf(0f, shape.radius * density), minOf(r - l, b - t) * 0.5f)
                if (cr > 0f) addRoundRect(RoundRect(l, t, r, b, CornerRadius(cr, cr)))
                else addRect(Rect(l, t, r, b))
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

/** Offscreen-composited `BlendMode.DstIn` fading-edge mask on a scroll viewport. */
internal fun Modifier.nvFadingEdges(node: NvNode, across: ScrollState, down: ScrollState, density: Float): Modifier {
    if (node.fadingEdgeLength <= 0f || (!node.scrollsHorizontally && !node.scrollsVertically)) return this
    val ext = FloatArray(2)
    val pos = FloatArray(4)
    val alp = FloatArray(4)
    return graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen).drawWithContent {
        drawContent()
        val lenPx = node.fadingEdgeLength * density
        if (node.scrollsVertically) {
            ClipGeometry.FadingEdge.computeExtents(down.value.toFloat(), node.scrollContentHeight * density, size.height, lenPx, ext)
            if (ClipGeometry.FadingEdge.maskStops(ext[0], ext[1], size.height, pos, alp)) {
                drawRect(
                    brush = Brush.verticalGradient(
                        pos[0] to Color.Black.copy(alpha = alp[0]), pos[1] to Color.Black.copy(alpha = alp[1]),
                        pos[2] to Color.Black.copy(alpha = alp[2]), pos[3] to Color.Black.copy(alpha = alp[3]),
                    ),
                    blendMode = BlendMode.DstIn,
                )
            }
        }
        if (node.scrollsHorizontally) {
            ClipGeometry.FadingEdge.computeExtents(across.value.toFloat(), node.scrollContentWidth * density, size.width, lenPx, ext)
            if (ClipGeometry.FadingEdge.maskStops(ext[0], ext[1], size.width, pos, alp)) {
                drawRect(
                    brush = Brush.horizontalGradient(
                        pos[0] to Color.Black.copy(alpha = alp[0]), pos[1] to Color.Black.copy(alpha = alp[1]),
                        pos[2] to Color.Black.copy(alpha = alp[2]), pos[3] to Color.Black.copy(alpha = alp[3]),
                    ),
                    blendMode = BlendMode.DstIn,
                )
            }
        }
    }
}
