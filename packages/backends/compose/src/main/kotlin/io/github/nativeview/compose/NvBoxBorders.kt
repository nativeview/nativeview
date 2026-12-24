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
import kotlin.math.max

internal fun nvResolveBoxBorders(box: NvBox, out: BoxBorders.Resolved) {
    BoxBorders.resolve(box.borderWidth, box.borderColor, box.borderStyle, box.boxBorders, box.isRtl, out)
}

/** Reusable stroke/dash/path scratch holder avoiding per-frame allocations in Compose draw loops. */
internal class NvBorderDrawCache {
    val scratchPath = Path()
    val clipPath = Path()
    val widths = FloatArray(4)
    private var lastStyle = -1
    private var lastWidthBits = 0
    private var lastDashBits = 0
    private var lastJoin: StrokeJoin = StrokeJoin.Miter
    private var lastStroke: Stroke? = null
    private var lastEffectStyle = -1
    private var lastEffectDashBits = 0
    private var lastEffect: PathEffect? = null

    fun pathEffect(style: Int, dashPx: Float): PathEffect? {
        if (style != NvTables.Values.BorderStyle.DASHED && style != NvTables.Values.BorderStyle.DOTTED) return null
        val bits = dashPx.toRawBits()
        if (lastEffect == null || lastEffectStyle != style || lastEffectDashBits != bits) {
            val pat = BoxBorders.dashPattern(style, dashPx)
            lastEffect = if (pat != null) PathEffect.dashPathEffect(pat, 0f) else null
            lastEffectStyle = style
            lastEffectDashBits = bits
        }
        return lastEffect
    }

    fun stroke(style: Int, widthPx: Float, dashPx: Float = widthPx, join: StrokeJoin = StrokeJoin.Miter): Stroke {
        val wBits = widthPx.toRawBits()
        val dBits = dashPx.toRawBits()
        val existing = lastStroke
        if (existing != null && lastStyle == style && lastWidthBits == wBits && lastDashBits == dBits && lastJoin == join) {
            return existing
        }
        val next = Stroke(
            width = widthPx,
            cap = if (style == NvTables.Values.BorderStyle.DOTTED) StrokeCap.Round else StrokeCap.Butt,
            join = join,
            pathEffect = pathEffect(style, dashPx),
        )
        lastStyle = style
        lastWidthBits = wBits
        lastDashBits = dBits
        lastJoin = join
        lastStroke = next
        return next
    }
}

/** Dedicated concentric `border_shape` outline slots so ring, ring-offset, and outline never thrash. */
internal class NvShapeOutlineSlots {
    val ringOffset = NvShapeOutlinePath()
    val ring = NvShapeOutlinePath()
    val outline = NvShapeOutlinePath()
    val outlineSecond = NvShapeOutlinePath()
}

internal fun DrawScope.nvDrawPerSideBorders(
    rb: BoxBorders.Resolved,
    density: Float,
    cache: NvBorderDrawCache,
) {
    val widths = cache.widths
    for (i in 0..3) widths[i] = rb.widths[i] * density
    fun sideVis(i: Int) = widths[i] > 0f && rb.styles[i] != NvTables.Values.BorderStyle.NONE && (rb.colors[i] ushr 24) != 0
    var allSolid = true
    for (i in 0..3) {
        if (sideVis(i) && rb.styles[i] != NvTables.Values.BorderStyle.SOLID) { allSolid = false; break }
    }
    val w = size.width; val h = size.height
    if (allSolid) {
        val tw = if (sideVis(0)) widths[0] else 0f
        val rw = if (sideVis(1)) widths[1] else 0f
        val bw = if (sideVis(2)) widths[2] else 0f
        val lw = if (sideVis(3)) widths[3] else 0f
        val p = cache.scratchPath
        fun trap(i: Int, ax: Float, ay: Float, bx: Float, by: Float, cx: Float, cy: Float, dx: Float, dy: Float) {
            if (!sideVis(i)) return
            p.reset(); p.moveTo(ax, ay); p.lineTo(bx, by); p.lineTo(cx, cy); p.lineTo(dx, dy); p.close()
            drawPath(path = p, color = argb(rb.colors[i]))
        }
        trap(0, 0f, 0f, w, 0f, w - rw, tw, lw, tw)
        trap(1, w, 0f, w, h, w - rw, h - bw, w - rw, tw)
        trap(2, w, h, 0f, h, lw, h - bw, w - rw, h - bw)
        trap(3, 0f, h, 0f, 0f, lw, tw, lw, h - bw)
    } else {
        val minDoublePx = BoxBorders.DOUBLE_BORDER_MIN_WIDTH * density
        fun edge(i: Int, ax: Float, ay: Float, bx: Float, by: Float, nx: Float, ny: Float) {
            if (!sideVis(i)) return
            val sw = widths[i]; val col = argb(rb.colors[i]); val st = rb.styles[i]
            if (st == NvTables.Values.BorderStyle.DOUBLE && sw >= minDoublePx) {
                val band = sw / 3f; val off = (sw - band) * 0.5f
                drawLine(col, Offset(ax - nx * off, ay - ny * off), Offset(bx - nx * off, by - ny * off), strokeWidth = band)
                drawLine(col, Offset(ax + nx * off, ay + ny * off), Offset(bx + nx * off, by + ny * off), strokeWidth = band)
                return
            }
            drawLine(
                color = col,
                start = Offset(ax, ay),
                end = Offset(bx, by),
                strokeWidth = sw,
                cap = if (st == NvTables.Values.BorderStyle.DOTTED) StrokeCap.Round else StrokeCap.Butt,
                pathEffect = cache.pathEffect(st, sw),
            )
        }
        edge(0, 0f, widths[0] * 0.5f, w, widths[0] * 0.5f, 0f, 1f)
        edge(1, w - widths[1] * 0.5f, 0f, w - widths[1] * 0.5f, h, 1f, 0f)
        edge(2, 0f, h - widths[2] * 0.5f, w, h - widths[2] * 0.5f, 0f, 1f)
        edge(3, widths[3] * 0.5f, 0f, widths[3] * 0.5f, h, 1f, 0f)
    }
}

internal fun DrawScope.nvDrawResolvedBorders(
    box: NvBox,
    rb: BoxBorders.Resolved,
    density: Float,
    cache: NvBorderDrawCache,
) {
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
                cache.scratchPath.reset()
                nvBuildContinuousPath(cache.scratchPath, inset, inset, sw, sh, r)
                drawPath(path = cache.scratchPath, color = argb(col), style = stroke)
            } else if (r > 0f) {
                drawRoundRect(color = argb(col), topLeft = Offset(inset, inset), size = Size(sw, sh), cornerRadius = CornerRadius(r, r), style = stroke)
            } else {
                drawRect(color = argb(col), topLeft = Offset(inset, inset), size = Size(sw, sh), style = stroke)
            }
        }
        if (st == NvTables.Values.BorderStyle.DOUBLE && bw >= BoxBorders.DOUBLE_BORDER_MIN_WIDTH * density) {
            val band = bw / 3f
            val solid = cache.stroke(NvTables.Values.BorderStyle.SOLID, band)
            drawInset(band * 0.5f, solid)
            drawInset(bw - band * 0.5f, solid)
        } else {
            drawInset(bw * 0.5f, cache.stroke(st, bw))
        }
        return
    }

    if (radiusPx > 0f) {
        val clip = cache.clipPath
        clip.reset()
        if (box.continuousCorners) nvBuildContinuousPath(clip, 0f, 0f, size.width, size.height, radiusPx)
        else clip.addRoundRect(RoundRect(Rect(0f, 0f, size.width, size.height), CornerRadius(radiusPx, radiusPx)))
        clipPath(clip) { nvDrawPerSideBorders(rb, density, cache) }
    } else {
        nvDrawPerSideBorders(rb, density, cache)
    }
}

internal fun DrawScope.nvDrawRingAndStyledOutline(
    box: NvBox,
    rb: BoxBorders.Resolved,
    density: Float,
    shape: SceneSemantics.OutlineShape,
    shapeSlots: NvShapeOutlineSlots?,
    cache: NvBorderDrawCache,
) {
    val shapeBytes = box.borderShape?.bytes
    fun drawBand(rgba: Int, swPx: Float, offPx: Float, style: Int, slot: NvShapeOutlinePath?) {
        if (swPx <= 0f || style == NvTables.Values.BorderStyle.NONE || (rgba ushr 24) == 0) return
        if (shapeBytes != null && slot != null) {
            if (slot.resolve(shapeBytes, size.width, size.height, offPx + 0.5f * swPx, density)) {
                drawPath(path = slot.path, color = argb(rgba), style = cache.stroke(style, swPx, swPx, StrokeJoin.Round))
            }
            return
        }
        if (!SceneSemantics.computeOutline(0f, 0f, size.width, size.height, box.radius * density, swPx, offPx, shape)) return
        val st = cache.stroke(style, shape.strokeWidth)
        if (box.continuousCorners && shape.radius > 0f) {
            cache.scratchPath.reset()
            nvBuildContinuousPath(cache.scratchPath, shape.x, shape.y, shape.width, shape.height, shape.radius)
            drawPath(path = cache.scratchPath, color = argb(rgba), style = st)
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
            drawBand(rb.ringOffsetColor, roPx, if (rb.ringInset) -roPx else 0f, NvTables.Values.BorderStyle.SOLID, shapeSlots?.ringOffset)
        }
        drawBand(rb.ringColor, rwPx, if (rb.ringInset) -(roPx + rwPx) else roPx, NvTables.Values.BorderStyle.SOLID, shapeSlots?.ring)
    }

    val owPx = box.outlineWidth * density
    if (owPx > 0f && box.outlineStyle != NvTables.Values.BorderStyle.NONE && (box.outlineColor ushr 24) != 0) {
        val offPx = box.outlineOffset * density
        if (box.outlineStyle == NvTables.Values.BorderStyle.DOUBLE && owPx >= BoxBorders.DOUBLE_BORDER_MIN_WIDTH * density) {
            val band = owPx / 3f
            drawBand(box.outlineColor, band, offPx, NvTables.Values.BorderStyle.SOLID, shapeSlots?.outline)
            drawBand(box.outlineColor, band, offPx + owPx - band, NvTables.Values.BorderStyle.SOLID, shapeSlots?.outlineSecond)
        } else {
            drawBand(box.outlineColor, owPx, offPx, box.outlineStyle, shapeSlots?.outline)
        }
    }
}

internal fun Modifier.nvCustomBorders(box: NvBox, rb: BoxBorders.Resolved, density: Float): Modifier {
    val cache = NvBorderDrawCache()
    return drawWithContent {
        drawContent()
        nvDrawResolvedBorders(box, rb, density, cache)
    }
}
