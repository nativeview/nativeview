package io.github.nativeview.modules.svg.compose

import android.graphics.Bitmap
import android.graphics.Paint as AndroidPaint
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.PaintingStyle
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.nativeCanvas
import io.github.nativeview.modules.svg.PictureEffects
import io.github.nativeview.modules.svg.SvgPicture
import kotlin.math.ceil

/**
 * Paints `nv.res.svg_picture` (`nv.svg`) pictures through the shared [SvgPicture] driver onto
 * Compose [Path]s ([PathFillType.EvenOdd] / [PathFillType.NonZero]) with full linear/radial
 * gradients, stroke dash patterns, nested clips, and isolated opacity / Gaussian blur /
 * drop-shadow layers, scaled into the scope (uniform `xMidYMid meet`) and clipped to it like every
 * other host. One painter per node reuses its [Path] and [Paint] objects.
 */
class NvSvgPainter : SvgPicture.PathCanvas {
    private class LayerFrame(
        val spec: SvgPicture.LayerSpec,
        val parentCanvas: Canvas,
        val offscreenBitmap: Bitmap?,
        val padX: Int,
        val padY: Int,
    )

    private val path = Path()
    private val fillPaint = Paint().apply {
        isAntiAlias = true
        style = PaintingStyle.Fill
    }
    private val strokePaint = Paint().apply {
        isAntiAlias = true
        style = PaintingStyle.Stroke
    }
    private val layerBitmapPaint = AndroidPaint(AndroidPaint.ANTI_ALIAS_FLAG or AndroidPaint.FILTER_BITMAP_FLAG)
    private val layers = ArrayDeque<LayerFrame>()

    private var activeCanvas: Canvas? = null
    private var targetWidth = 0f
    private var targetHeight = 0f
    private var scaleX = 1f
    private var scale = 1f
    private var tx = 0f
    private var ty = 0f

    /** Paints [picture] into the scope's size; [tint] (packed RGBA) is the CSS `color` of its `currentColor` paints; `false` draws nothing. */
    fun draw(scope: DrawScope, picture: ByteArray, tint: Int? = null, mirrorHorizontal: Boolean = false): Boolean {
        try {
            var drawn = false
            scope.clipRect(0f, 0f, scope.size.width, scope.size.height) {
                targetWidth = size.width
                targetHeight = size.height
                activeCanvas = drawContext.canvas
                drawn = SvgPicture.draw(
                    picture, size.width, size.height, tint != null, tint ?: 0, mirrorHorizontal, this@NvSvgPainter
                )
            }
            return drawn
        } finally {
            while (layers.isNotEmpty()) {
                val frame = layers.removeLast()
                val bmp = frame.offscreenBitmap
                if (bmp != null && !bmp.isRecycled) bmp.recycle()
            }
            fillPaint.shader = null
            strokePaint.shader = null
            strokePaint.pathEffect = null
            activeCanvas = null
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
        fillGradient: SvgPicture.Gradient?,
        evenOdd: Boolean,
        stroke: Boolean,
        strokeArgb: Int,
        strokeGradient: SvgPicture.Gradient?,
        strokeWidth: Float,
        strokeCap: Int,
        strokeJoin: Int,
        strokeDash: SvgPicture.StrokeDash?,
    ) {
        val canvas = activeCanvas ?: return
        if (fill) {
            path.fillType = if (evenOdd) PathFillType.EvenOdd else PathFillType.NonZero
            if (fillGradient != null) {
                val resolved = PictureEffects.resolveGradient(fillGradient, scaleX, scale, tx, ty)
                if (resolved != null) {
                    if (resolved.shader != null) {
                        fillPaint.color = Color.White
                        fillPaint.shader = resolved.shader
                        canvas.drawPath(path, fillPaint)
                        fillPaint.shader = null
                    } else if (resolved.isSolidFallback && (resolved.fallbackArgb ushr 24) != 0) {
                        fillPaint.shader = null
                        fillPaint.color = Color(resolved.fallbackArgb)
                        canvas.drawPath(path, fillPaint)
                    }
                }
            } else {
                fillPaint.shader = null
                fillPaint.color = Color(fillArgb)
                canvas.drawPath(path, fillPaint)
            }
        }
        if (stroke) {
            strokePaint.strokeWidth = strokeWidth * scale
            strokePaint.strokeCap = when (strokeCap) {
                SvgPicture.STROKE_CAP_BUTT -> StrokeCap.Butt
                SvgPicture.STROKE_CAP_SQUARE -> StrokeCap.Square
                else -> StrokeCap.Round
            }
            strokePaint.strokeJoin = when (strokeJoin) {
                SvgPicture.STROKE_JOIN_MITER -> StrokeJoin.Miter
                SvgPicture.STROKE_JOIN_BEVEL -> StrokeJoin.Bevel
                else -> StrokeJoin.Round
            }
            strokePaint.pathEffect = buildComposeDashEffect(strokeDash)
            if (strokeGradient != null) {
                val resolved = PictureEffects.resolveGradient(strokeGradient, scaleX, scale, tx, ty)
                if (resolved != null) {
                    if (resolved.shader != null) {
                        strokePaint.color = Color.White
                        strokePaint.shader = resolved.shader
                        canvas.drawPath(path, strokePaint)
                    } else if (resolved.isSolidFallback && (resolved.fallbackArgb ushr 24) != 0) {
                        strokePaint.shader = null
                        strokePaint.color = Color(resolved.fallbackArgb)
                        canvas.drawPath(path, strokePaint)
                    }
                }
            } else {
                strokePaint.shader = null
                strokePaint.color = Color(strokeArgb)
                canvas.drawPath(path, strokePaint)
            }
            strokePaint.shader = null
            strokePaint.pathEffect = null
        }
        path.rewind()
    }

    private fun buildComposeDashEffect(dash: SvgPicture.StrokeDash?): PathEffect? {
        if (dash == null || !dash.isActive || !scale.isFinite() || scale <= 0f) return null
        val intervals = FloatArray(dash.count)
        var sum = 0f
        for (i in 0 until dash.count) {
            val v = (dash.intervals[i] * scale).coerceAtLeast(0f)
            intervals[i] = v
            sum += v
        }
        if (sum <= 1e-6f) return null
        return PathEffect.dashPathEffect(intervals, dash.offset * scale)
    }

    override fun pushClip(evenOdd: Boolean) {
        val canvas = activeCanvas ?: return
        path.fillType = if (evenOdd) PathFillType.EvenOdd else PathFillType.NonZero
        canvas.save()
        canvas.clipPath(path)
        path.rewind()
    }

    override fun popClip() {
        val canvas = activeCanvas ?: return
        canvas.restore()
        path.rewind()
    }

    override fun pushLayer(spec: SvgPicture.LayerSpec) {
        val canvas = activeCanvas ?: return
        if (!spec.hasBlur() && !spec.hasShadow()) {
            if (spec.hasOpacity()) {
                canvas.nativeCanvas.saveLayerAlpha(null, Math.round(spec.opacity * 255f))
            } else {
                canvas.save()
            }
            layers.addLast(LayerFrame(spec, canvas, null, 0, 0))
            return
        }

        val padX = PictureEffects.computeLayerPaddingPx(spec, scale, true)
        val padY = PictureEffects.computeLayerPaddingPx(spec, scale, false)
        val bmpW = PictureEffects.clampLayerDim(ceil(targetWidth).toInt() + 2 * padX)
        val bmpH = PictureEffects.clampLayerDim(ceil(targetHeight).toInt() + 2 * padY)
        val offBmp = Bitmap.createBitmap(bmpW, bmpH, Bitmap.Config.ARGB_8888)
        val offNative = android.graphics.Canvas(offBmp)
        offNative.translate(padX.toFloat(), padY.toFloat())
        val offCompose = Canvas(offNative)

        layers.addLast(LayerFrame(spec, canvas, offBmp, padX, padY))
        activeCanvas = offCompose
    }

    override fun popLayer() {
        if (layers.isEmpty()) return
        val frame = layers.removeLast()
        val raw = frame.offscreenBitmap
        if (raw == null) {
            activeCanvas?.restore()
            return
        }

        val parent = frame.parentCanvas
        activeCanvas = parent
        var result: Bitmap = raw
        try {
            result = PictureEffects.applyLayerFilters(raw, frame.spec, scaleX, scale)
            layerBitmapPaint.alpha = Math.round(frame.spec.opacity * 255f)
            parent.nativeCanvas.drawBitmap(result, -frame.padX.toFloat(), -frame.padY.toFloat(), layerBitmapPaint)
        } finally {
            if (result !== raw && !result.isRecycled) {
                result.recycle()
            }
            if (!raw.isRecycled) {
                raw.recycle()
            }
        }
    }
}
