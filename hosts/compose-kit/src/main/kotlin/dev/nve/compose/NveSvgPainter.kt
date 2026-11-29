package dev.nve.compose

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import dev.nve.host.SvgPicture

/**
 * Paints `nve.res.svg_picture` (`nve.svg`) pictures through the shared [SvgPicture] driver onto
 * Compose [Path]s ([PathFillType.EvenOdd] / [PathFillType.NonZero]) with [DrawScope.drawPath]
 * (fill, then round-capped [Stroke]), scaled into the scope (uniform `xMidYMid meet`). One painter
 * per node reuses its [Path].
 */
class NveSvgPainter : SvgPicture.PathCanvas {
    private val path = Path()
    private var scope: DrawScope? = null
    private var scale = 1f
    private var tx = 0f
    private var ty = 0f

    /** Paints [picture] into the scope's size, recolored by [tint] (packed RGBA); `false` draws nothing. */
    fun draw(scope: DrawScope, picture: ByteArray, tint: Int? = null): Boolean {
        this.scope = scope
        try {
            return SvgPicture.draw(picture, scope.size.width, scope.size.height, tint != null, tint ?: 0, this)
        } finally {
            this.scope = null
            path.rewind()
        }
    }

    override fun transform(scale: Float, translateX: Float, translateY: Float) {
        this.scale = scale
        tx = translateX
        ty = translateY
    }

    private fun x(v: Float) = v * scale + tx
    private fun y(v: Float) = v * scale + ty

    override fun moveTo(x: Float, y: Float) = path.moveTo(x(x), y(y))
    override fun lineTo(x: Float, y: Float) = path.lineTo(x(x), y(y))
    override fun quadTo(cx: Float, cy: Float, x: Float, y: Float) = path.quadraticTo(x(cx), y(cy), x(x), y(y))
    override fun cubicTo(c1x: Float, c1y: Float, c2x: Float, c2y: Float, x: Float, y: Float) =
        path.cubicTo(x(c1x), y(c1y), x(c2x), y(c2y), x(x), y(y))
    override fun close() = path.close()
    override fun reset() = path.rewind()

    override fun paint(fill: Boolean, fillArgb: Int, evenOdd: Boolean, stroke: Boolean, strokeArgb: Int, strokeWidth: Float) {
        val s = scope ?: return
        if (fill) {
            path.fillType = if (evenOdd) PathFillType.EvenOdd else PathFillType.NonZero
            s.drawPath(path, Color(fillArgb))
        }
        if (stroke) {
            s.drawPath(path, Color(strokeArgb), style = Stroke(width = strokeWidth * scale, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
        path.rewind()
    }
}
