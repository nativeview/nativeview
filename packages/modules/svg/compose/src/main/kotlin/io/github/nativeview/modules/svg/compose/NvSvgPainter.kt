package io.github.nativeview.modules.svg.compose

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import io.github.nativeview.modules.svg.SvgPicture

/**
 * Paints `nv.res.svg_picture` (`nv.svg`) pictures through the shared [SvgPicture] driver onto
 * Compose [Path]s ([PathFillType.EvenOdd] / [PathFillType.NonZero]) with [DrawScope.drawPath]
 * (fill, then round-capped [Stroke]), scaled into the scope (uniform `xMidYMid meet`) and clipped to
 * it like every other host. One painter per node reuses its [Path].
 */
class NvSvgPainter : SvgPicture.PathCanvas {
    private val path = Path()
    private var scope: DrawScope? = null
    private var scaleX = 1f
    private var scale = 1f
    private var tx = 0f
    private var ty = 0f

    /** Paints [picture] into the scope's size; [tint] (packed RGBA) is the CSS `color` of its `currentColor` paints; `false` draws nothing. */
    fun draw(scope: DrawScope, picture: ByteArray, tint: Int? = null, mirrorHorizontal: Boolean = false): Boolean {
        try {
            var drawn = false
            scope.clipRect(0f, 0f, scope.size.width, scope.size.height) {
                this@NvSvgPainter.scope = this
                drawn = SvgPicture.draw(
                    picture, size.width, size.height, tint != null, tint ?: 0, mirrorHorizontal, this@NvSvgPainter
                )
            }
            return drawn
        } finally {
            this.scope = null
            path.rewind()
        }
    }

    override fun transform(scale: Float, translateX: Float, translateY: Float) =
        transform(scale, scale, translateX, translateY)

    override fun transform(scaleX: Float, scaleY: Float, translateX: Float, translateY: Float) {
        this.scaleX = scaleX
        this.scale = scaleY
        tx = translateX
        ty = translateY
    }

    private fun x(v: Float) = v * scaleX + tx
    private fun y(v: Float) = v * scale + ty

    override fun moveTo(x: Float, y: Float) = path.moveTo(x(x), y(y))
    override fun lineTo(x: Float, y: Float) = path.lineTo(x(x), y(y))
    override fun quadTo(cx: Float, cy: Float, x: Float, y: Float) = path.quadraticTo(x(cx), y(cy), x(x), y(y))
    override fun cubicTo(c1x: Float, c1y: Float, c2x: Float, c2y: Float, x: Float, y: Float) =
        path.cubicTo(x(c1x), y(c1y), x(c2x), y(c2y), x(x), y(y))
    override fun close() = path.close()
    override fun reset() = path.rewind()

    override fun paint(
        fill: Boolean,
        fillArgb: Int,
        evenOdd: Boolean,
        stroke: Boolean,
        strokeArgb: Int,
        strokeWidth: Float,
        strokeCap: Int,
        strokeJoin: Int,
    ) {
        val s = scope ?: return
        if (fill) {
            path.fillType = if (evenOdd) PathFillType.EvenOdd else PathFillType.NonZero
            s.drawPath(path, Color(fillArgb))
        }
        if (stroke) {
            val cap = when (strokeCap) {
                SvgPicture.STROKE_CAP_BUTT -> StrokeCap.Butt
                SvgPicture.STROKE_CAP_SQUARE -> StrokeCap.Square
                else -> StrokeCap.Round
            }
            val join = when (strokeJoin) {
                SvgPicture.STROKE_JOIN_MITER -> StrokeJoin.Miter
                SvgPicture.STROKE_JOIN_BEVEL -> StrokeJoin.Bevel
                else -> StrokeJoin.Round
            }
            s.drawPath(path, Color(strokeArgb), style = Stroke(width = strokeWidth * scale, cap = cap, join = join))
        }
        path.rewind()
    }
}
