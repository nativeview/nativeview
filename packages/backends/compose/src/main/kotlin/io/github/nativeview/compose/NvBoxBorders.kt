package io.github.nativeview.compose

import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import io.github.nativeview.host.BoxBorders
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.generated.NvTables
import kotlin.math.floor
import kotlin.math.max

internal fun nvResolveBoxBorders(box: NvBox, out: BoxBorders.Resolved) {
    BoxBorders.resolve(box.borderWidth, box.borderColor, box.borderStyle, box.boxBorders, box.isRtl, out)
}

internal fun nvBorderStroke(style: Int, widthPx: Float, join: StrokeJoin = StrokeJoin.Miter): Stroke {
    val pat = BoxBorders.dashPattern(style, widthPx)
    return Stroke(
        width = widthPx,
        cap = if (style == NvTables.Values.BorderStyle.DOTTED) StrokeCap.Round else StrokeCap.Butt,
        join = join,
        pathEffect = if (pat != null) PathEffect.dashPathEffect(pat, 0f) else null,
    )
}

internal fun DrawScope.nvDrawResolvedBorders(box: NvBox, rb: BoxBorders.Resolved, density: Float) {
    if (!rb.hasVisibleBorder() || size.width <= 0f || size.height <= 0f) return
    val radiusPx = box.radius * density
    if (rb.isUniformBorder()) {
        val bw = rb.widths[0] * density
        val st = rb.styles[0]
        val col = rb.colors[0]
        if (bw <= 0f || st == NvTables.Values.BorderStyle.NONE || (col ushr 24) == 0) return
        fun drawInset(inset: Float, stroke: Stroke) {
            val sw = size.width - 2f * inset; val sh = size.height - 2f * inset
            if (sw <= 0f || sh <= 0f) return
            val r = max(0f, radiusPx - inset)
            if (box.continuousCorners && r > 0f) {
                val p = Path()
                nvBuildContinuousPath(p, inset, inset, sw, sh, r)
                drawPath(path = p, color = argb(col), style = stroke)
            } else if (r > 0f) {
                drawRoundRect(color = argb(col), topLeft = Offset(inset, inset), size = Size(sw, sh), cornerRadius = CornerRadius(r, r), style = stroke)
            } else {
                drawRect(color = argb(col), topLeft = Offset(inset, inset), size = Size(sw, sh), style = stroke)
            }
        }
        if (st == NvTables.Values.BorderStyle.DOUBLE && bw >= 3f) {
            val band = max(1f, floor(bw / 3f))
            drawInset(band * 0.5f, Stroke(width = band))
            drawInset(bw - band * 0.5f, Stroke(width = band))
        } else {
            drawInset(bw * 0.5f, nvBorderStroke(st, bw))
        }
        return
    }

    val widths = FloatArray(4) { rb.widths[it] * density }
    fun sideVis(i: Int) = widths[i] > 0f && rb.styles[i] != NvTables.Values.BorderStyle.NONE && (rb.colors[i] ushr 24) != 0
    val allSolid = (0..3).all { !sideVis(it) || rb.styles[it] == NvTables.Values.BorderStyle.SOLID }
    val w = size.width; val h = size.height
    fun drawSides() {
        if (allSolid) {
            val tw = if (sideVis(0)) widths[0] else 0f
            val rw = if (sideVis(1)) widths[1] else 0f
            val bw = if (sideVis(2)) widths[2] else 0f
            val lw = if (sideVis(3)) widths[3] else 0f
            fun trap(i: Int, ax: Float, ay: Float, bx: Float, by: Float, cx: Float, cy: Float, dx: Float, dy: Float) {
                if (!sideVis(i)) return
                val p = Path().apply { moveTo(ax, ay); lineTo(bx, by); lineTo(cx, cy); lineTo(dx, dy); close() }
                drawPath(path = p, color = argb(rb.colors[i]))
            }
            trap(0, 0f, 0f, w, 0f, w - rw, tw, lw, tw)
            trap(1, w, 0f, w, h, w - rw, h - bw, w - rw, tw)
            trap(2, w, h, 0f, h, lw, h - bw, w - rw, h - bw)
            trap(3, 0f, h, 0f, 0f, lw, tw, lw, h - bw)
        } else {
            fun edge(i: Int, ax: Float, ay: Float, bx: Float, by: Float, nx: Float, ny: Float) {
                if (!sideVis(i)) return
                val sw = widths[i]; val col = argb(rb.colors[i]); val st = rb.styles[i]
                if (st == NvTables.Values.BorderStyle.DOUBLE && sw >= 3f) {
                    val band = max(1f, floor(sw / 3f)); val off = (sw - band) * 0.5f
                    drawLine(col, Offset(ax - nx * off, ay - ny * off), Offset(bx - nx * off, by - ny * off), strokeWidth = band)
                    drawLine(col, Offset(ax + nx * off, ay + ny * off), Offset(bx + nx * off, by + ny * off), strokeWidth = band)
                    return
                }
                val pat = BoxBorders.dashPattern(st, sw)
                drawLine(
                    color = col,
                    start = Offset(ax, ay),
                    end = Offset(bx, by),
                    strokeWidth = sw,
                    cap = if (st == NvTables.Values.BorderStyle.DOTTED) StrokeCap.Round else StrokeCap.Butt,
                    pathEffect = if (pat != null) PathEffect.dashPathEffect(pat, 0f) else null,
                )
            }
            edge(0, 0f, widths[0] * 0.5f, w, widths[0] * 0.5f, 0f, 1f)
            edge(1, w - widths[1] * 0.5f, 0f, w - widths[1] * 0.5f, h, 1f, 0f)
            edge(2, 0f, h - widths[2] * 0.5f, w, h - widths[2] * 0.5f, 0f, 1f)
            edge(3, widths[3] * 0.5f, 0f, widths[3] * 0.5f, h, 1f, 0f)
        }
    }
    if (radiusPx > 0f) {
        val clip = Path()
        if (box.continuousCorners) nvBuildContinuousPath(clip, 0f, 0f, w, h, radiusPx)
        else clip.addRoundRect(RoundRect(Rect(0f, 0f, w, h), CornerRadius(radiusPx, radiusPx)))
        clipPath(clip) { drawSides() }
    } else {
        drawSides()
    }
}

internal fun DrawScope.nvDrawRingAndStyledOutline(
    box: NvBox,
    rb: BoxBorders.Resolved,
    density: Float,
    shape: SceneSemantics.OutlineShape,
    shapeOutline: NvShapeOutlinePath?,
) {
    val shapeBytes = box.borderShape?.bytes
    fun drawBand(rgba: Int, swPx: Float, offPx: Float, style: Int) {
        if (swPx <= 0f || style == NvTables.Values.BorderStyle.NONE || (rgba ushr 24) == 0) return
        if (shapeBytes != null && shapeOutline != null) {
            if (shapeOutline.resolve(shapeBytes, size.width, size.height, offPx + 0.5f * swPx, density)) {
                drawPath(path = shapeOutline.path, color = argb(rgba), style = nvBorderStroke(style, swPx, StrokeJoin.Round))
            }
            return
        }
        if (!SceneSemantics.computeOutline(0f, 0f, size.width, size.height, box.radius * density, swPx, offPx, shape)) return
        val st = nvBorderStroke(style, shape.strokeWidth)
        if (box.continuousCorners && shape.radius > 0f) {
            val p = Path()
            nvBuildContinuousPath(p, shape.x, shape.y, shape.width, shape.height, shape.radius)
            drawPath(path = p, color = argb(rgba), style = st)
        } else if (shape.radius > 0f) {
            drawRoundRect(color = argb(rgba), topLeft = Offset(shape.x, shape.y), size = Size(shape.width, shape.height), cornerRadius = CornerRadius(shape.radius, shape.radius), style = st)
        } else {
            drawRect(color = argb(rgba), topLeft = Offset(shape.x, shape.y), size = Size(shape.width, shape.height), style = st)
        }
    }

    if (rb.hasVisibleRing()) {
        val rwPx = rb.ringWidth * density
        val roPx = rb.ringOffsetWidth * density
        if (roPx > 0f && (rb.ringOffsetColor ushr 24) != 0) {
            drawBand(rb.ringOffsetColor, roPx, if (rb.ringInset) -roPx else 0f, NvTables.Values.BorderStyle.SOLID)
        }
        drawBand(rb.ringColor, rwPx, if (rb.ringInset) -(roPx + rwPx) else roPx, NvTables.Values.BorderStyle.SOLID)
    }

    val owPx = box.outlineWidth * density
    if (owPx > 0f && box.outlineStyle != NvTables.Values.BorderStyle.NONE && (box.outlineColor ushr 24) != 0) {
        val offPx = box.outlineOffset * density
        if (box.outlineStyle == NvTables.Values.BorderStyle.DOUBLE && owPx >= 3f) {
            val band = max(1f, floor(owPx / 3f))
            drawBand(box.outlineColor, band, offPx, NvTables.Values.BorderStyle.SOLID)
            drawBand(box.outlineColor, band, offPx + owPx - band, NvTables.Values.BorderStyle.SOLID)
        } else {
            drawBand(box.outlineColor, owPx, offPx, box.outlineStyle)
        }
    }
}

internal fun Modifier.nvCustomBorders(box: NvBox, rb: BoxBorders.Resolved, density: Float): Modifier =
    drawWithContent {
        drawContent()
        nvDrawResolvedBorders(box, rb, density)
    }
