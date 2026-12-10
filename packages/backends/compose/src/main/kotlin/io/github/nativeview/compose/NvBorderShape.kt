package io.github.nativeview.compose

import android.graphics.BlurMaskFilter
import android.graphics.LinearGradient
import android.graphics.Matrix
import android.graphics.RadialGradient
import android.graphics.Shader
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.BoxShadows
import io.github.nativeview.host.BoxShapeNative
import io.github.nativeview.host.Rgba
import kotlin.math.abs
import kotlin.math.max

/** Resolves flat `nv.res.box_shape` bytes into Compose [out] at physical pixels `(xPx, yPx, wPx, hPx)`. */
internal fun nvBuildBoxShapePath(
    out: Path,
    shapeBytes: ByteArray,
    xPx: Float,
    yPx: Float,
    wPx: Float,
    hPx: Float,
    insetPx: Float,
    density: Float,
): Boolean {
    out.rewind()
    out.fillType = PathFillType.EvenOdd
    if (wPx <= 0f || hPx <= 0f || !density.isFinite() || density <= 0f) return false
    val ok = BoxShapeNative.resolveScaled(
        shapeBytes, xPx, yPx, wPx, hPx, insetPx, density,
        object : BoxShapeNative.PathSink {
            override fun moveTo(x: Float, y: Float) = out.moveTo(x, y)
            override fun lineTo(x: Float, y: Float) = out.lineTo(x, y)
            override fun cubicTo(c1x: Float, c1y: Float, c2x: Float, c2y: Float, x: Float, y: Float) =
                out.cubicTo(c1x, c1y, c2x, c2y, x, y)
            override fun close() = out.close()
        },
    )
    if (!ok) out.rewind()
    return ok
}

/**
 * Full unified `Visual::border_shape` box modifier: Canvas-blurred outer drop shadows (concave-safe,
 * never `Modifier.shadow`), solid / wide-gamut / gradient fill, inset shadows, concave-safe
 * `clipPath + 2w` round-join inner border, inner-path child clip, and concentric focus outline.
 */
internal fun Modifier.nvBorderShapeBox(
    box: NvBox,
    density: Float,
    paintLayer: NvComposePaintLayer? = null,
    paintDraw: (DrawScope.() -> Unit)? = null,
): Modifier {
    val shapeBytes = box.borderShape?.bytes ?: return this
    val outerPath = Path()
    val innerPath = Path()
    val shadowPath = Path()
    val clipScratch = Path()
    val outlinePath = Path()
    val fillPaint = Paint().apply { isAntiAlias = true }
    val shadowPaint = Paint().apply { isAntiAlias = true }
    val gradGeom = FloatArray(4)
    val gradMatrix = Matrix()

    var builtW = -1f
    var builtH = -1f
    var hasOuter = false
    var hasInner = false
    var hasOutlinePath = false
    var cachedShader: Shader? = null
    var cachedShaderW = -1f
    var cachedShaderH = -1f
    var cachedBlur: BlurMaskFilter? = null
    var cachedBlurSigma = -1f

    fun blurFor(sigma: Float): BlurMaskFilter? {
        if (!(sigma > 0f)) return null
        if (cachedBlur == null || cachedBlurSigma.toRawBits() != sigma.toRawBits()) {
            cachedBlur = BlurMaskFilter(sigma, BlurMaskFilter.Blur.NORMAL)
            cachedBlurSigma = sigma
        }
        return cachedBlur
    }

    fun buildGradientShader(fill: BackgroundFill, w: Float, h: Float): Shader? {
        val colors = fill.stopArgbsCopy()
        val positions = fill.stopOffsetsCopy()
        if (fill.isLinear) {
            fill.linearEndpoints(0f, 0f, w, h, gradGeom)
            return LinearGradient(
                gradGeom[0], gradGeom[1], gradGeom[2], gradGeom[3], colors, positions, Shader.TileMode.CLAMP,
            )
        }
        fill.radialGeometry(0f, 0f, w, h, gradGeom)
        val cx = gradGeom[0]; val cy = gradGeom[1]; val rx = gradGeom[2]; val ry = gradGeom[3]
        if (rx <= 1e-6f || ry <= 1e-6f) return null
        val r = max(rx, ry)
        val grad = RadialGradient(cx, cy, r, colors, positions, Shader.TileMode.CLAMP)
        if (abs(rx - ry) > 1e-4f) {
            gradMatrix.reset()
            gradMatrix.setScale(rx / r, ry / r, cx, cy)
            grad.setLocalMatrix(gradMatrix)
        }
        return grad
    }

    return drawWithContent {
        val w = size.width
        val h = size.height
        if (w <= 0f || h <= 0f) {
            drawContent()
            return@drawWithContent
        }
        val borderPx = if (box.borderWidth > 0f) box.borderWidth * density else 0f
        val hasStroke = borderPx > 0f && (box.borderColor ushr 24) != 0
        val outlinePx = if (box.outlineWidth > 0f && (box.outlineColor ushr 24) != 0) box.outlineWidth * density else 0f
        val outlineOffsetPx = box.outlineOffset * density
        val needInner = box.clipsOverflow || (box.boxShadows?.hasInset == true)

        if (builtW != w || builtH != h) {
            hasOuter = nvBuildBoxShapePath(outerPath, shapeBytes, 0f, 0f, w, h, 0f, density)
            hasInner = if (needInner) {
                if (borderPx > 0f) nvBuildBoxShapePath(innerPath, shapeBytes, 0f, 0f, w, h, borderPx, density)
                else hasOuter
            } else false
            hasOutlinePath = if (outlinePx > 0f) {
                val midPx = outlineOffsetPx + 0.5f * outlinePx
                nvBuildBoxShapePath(outlinePath, shapeBytes, 0f, 0f, w, h, -midPx, density)
            } else false
            builtW = w
            builtH = h
        }
        if (!hasOuter) {
            drawContent()
            return@drawWithContent
        }
        val activeInner = if (borderPx > 0f) innerPath else outerPath
        val canvas = drawContext.canvas
        val shadows = box.boxShadows

        // 1. Outer drop shadows (Canvas BlurMaskFilter, never hardware elevation / Modifier.shadow).
        if (shadows != null && shadows.hasOuter) {
            val fw = shadowPaint.asFrameworkPaint()
            for (i in shadows.count() - 1 downTo 0) {
                val e = shadows.get(i)
                if (e.inset || Rgba.a(e.rgba) == 0) continue
                val oxPx = e.offsetX * density
                val oyPx = e.offsetY * density
                val spreadPx = e.spreadRadius * density
                val blurPx = e.blurRadius * density
                val sigma = if (blurPx > 0.5f) blurPx * BoxShadows.SIGMA_PER_BLUR else 0f
                if (!nvBuildBoxShapePath(shadowPath, shapeBytes, oxPx, oyPx, w, h, -spreadPx, density)) continue
                val reach = sigma * 3f + 2f
                val sb = shadowPath.getBounds()
                val clipRect = Rect(
                    minOf(0f, sb.left - reach),
                    minOf(0f, sb.top - reach),
                    maxOf(w, sb.right + reach),
                    maxOf(h, sb.bottom + reach),
                )
                clipScratch.rewind()
                clipScratch.fillType = PathFillType.EvenOdd
                clipScratch.addRect(clipRect)
                clipScratch.addPath(outerPath)
                fw.color = Rgba.toArgb(e.rgba)
                fw.maskFilter = blurFor(sigma)
                canvas.save()
                try {
                    canvas.clipPath(clipScratch)
                    canvas.drawPath(shadowPath, shadowPaint)
                } finally {
                    fw.maskFilter = null
                    canvas.restore()
                }
            }
        }

        // 2. Fill (solid, wide-gamut, linear gradient, or radial gradient).
        val bgFill = box.backgroundFill
        if (bgFill != null && bgFill.isGradient) {
            val stops = bgFill.stopCount()
            if (stops == 1) {
                val c = bgFill.stopRgba(0)
                if (Rgba.a(c) != 0) drawPath(outerPath, color = argb(c))
            } else if (stops > 1) {
                if (cachedShader == null || cachedShaderW != w || cachedShaderH != h) {
                    cachedShader = buildGradientShader(bgFill, w, h)
                    cachedShaderW = w
                    cachedShaderH = h
                }
                val sh = cachedShader
                if (sh != null) {
                    val fw = fillPaint.asFrameworkPaint()
                    fw.color = 0xFFFFFFFF.toInt()
                    fw.shader = sh
                    canvas.drawPath(outerPath, fillPaint)
                    fw.shader = null
                } else if (bgFill.isRadial) {
                    val c = bgFill.stopRgba(stops - 1)
                    if (Rgba.a(c) != 0) drawPath(outerPath, color = argb(c))
                }
            }
        } else {
            val fillColor = nvResolveBoxFill(box)
            if (fillColor != null) drawPath(outerPath, color = fillColor)
        }

        // 3. Inset shadows (clipped to innerPath).
        if (shadows != null && shadows.hasInset && hasInner) {
            val fw = shadowPaint.asFrameworkPaint()
            for (i in shadows.count() - 1 downTo 0) {
                val e = shadows.get(i)
                if (!e.inset || Rgba.a(e.rgba) == 0) continue
                val oxPx = e.offsetX * density
                val oyPx = e.offsetY * density
                val spreadPx = e.spreadRadius * density
                val blurPx = e.blurRadius * density
                val sigma = if (blurPx > 0.5f) blurPx * BoxShadows.SIGMA_PER_BLUR else 0f
                val hasHole = nvBuildBoxShapePath(shadowPath, shapeBytes, oxPx, oyPx, w, h, borderPx + spreadPx, density)
                canvas.save()
                try {
                    canvas.clipPath(activeInner)
                    fw.color = Rgba.toArgb(e.rgba)
                    if (!hasHole) {
                        fw.maskFilter = null
                        canvas.drawPath(activeInner, shadowPaint)
                    } else {
                        val sb = shadowPath.getBounds()
                        val outset = sigma * 4f + 4f
                        val outerRect = Rect(
                            minOf(0f, sb.left) - outset,
                            minOf(0f, sb.top) - outset,
                            maxOf(w, sb.right) + outset,
                            maxOf(h, sb.bottom) + outset,
                        )
                        clipScratch.rewind()
                        clipScratch.fillType = PathFillType.EvenOdd
                        clipScratch.addRect(outerRect)
                        clipScratch.addPath(shadowPath)
                        fw.maskFilter = blurFor(sigma)
                        canvas.drawPath(clipScratch, shadowPaint)
                    }
                } finally {
                    fw.maskFilter = null
                    canvas.restore()
                }
            }
        }

        // 4. Optional BEFORE_BORDERS component paint.
        if (paintLayer == NvComposePaintLayer.BEFORE_BORDERS && paintDraw != null) {
            clipPath(outerPath) { paintDraw() }
        }

        // 5. Concave-safe inner border: clip outerPath + stroke 2 * borderPx with Round join.
        if (hasStroke) {
            clipPath(outerPath) {
                drawPath(
                    path = outerPath,
                    color = argb(box.borderColor),
                    style = Stroke(width = borderPx * 2f, join = StrokeJoin.Round, cap = StrokeCap.Round),
                )
            }
        }

        // 6. Child content, clipped to innerPath when overflow clips.
        if (box.clipsOverflow && hasInner) {
            clipPath(activeInner) { this@drawWithContent.drawContent() }
        } else {
            drawContent()
        }

        // 7. Optional FOREGROUND component paint.
        if (paintLayer == NvComposePaintLayer.FOREGROUND && paintDraw != null) {
            paintDraw()
        }

        // 8. Unclipped concentric focus outline above children.
        if (outlinePx > 0f && hasOutlinePath) {
            drawPath(
                path = outlinePath,
                color = argb(box.outlineColor),
                style = Stroke(width = outlinePx, join = StrokeJoin.Round),
            )
        }
    }
}
