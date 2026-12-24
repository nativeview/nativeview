package io.github.nativeview.compose

import android.graphics.LinearGradient
import android.graphics.Matrix
import android.graphics.RadialGradient
import android.graphics.Shader
import android.graphics.SweepGradient
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.asAndroidPath
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.nativeCanvas
import io.github.nativeview.android.internal.NvBoxShapeDrawable
import io.github.nativeview.android.internal.NvShapeShadowPainter
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.BoxBorders
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.generated.NvTables
import kotlin.math.abs
import kotlin.math.max

internal fun nvBuildGradientShader(
    fill: BackgroundFill,
    w: Float,
    h: Float,
    gradGeom: FloatArray,
    gradMatrix: Matrix,
): Shader? {
    val colors = fill.stopArgbsCopy()
    val positions = fill.stopOffsetsCopy()
    if (fill.isLinear) {
        fill.linearEndpoints(0f, 0f, w, h, gradGeom)
        return LinearGradient(
            gradGeom[0], gradGeom[1], gradGeom[2], gradGeom[3], colors, positions, Shader.TileMode.CLAMP,
        )
    }
    if (fill.isConic) {
        fill.conicGeometry(0f, 0f, w, h, gradGeom)
        val cx = gradGeom[0]; val cy = gradGeom[1]; val startRad = gradGeom[2]
        val grad = SweepGradient(cx, cy, colors, positions)
        gradMatrix.reset()
        gradMatrix.setRotate(Math.toDegrees(startRad.toDouble()).toFloat() - 90f, cx, cy)
        grad.setLocalMatrix(gradMatrix)
        return grad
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

internal fun nvResolveBoxGradientBrush(box: NvBox): ShaderBrush? {
    val bf = box.backgroundFill ?: return null
    if (!bf.isGradient || bf.stopCount() < 2) return null
    return object : ShaderBrush() {
        private val geom = FloatArray(4)
        private val mat = Matrix()
        override fun createShader(size: Size): Shader =
            nvBuildGradientShader(bf, size.width, size.height, geom, mat)
                ?: LinearGradient(0f, 0f, 1f, 0f, 0, 0, Shader.TileMode.CLAMP)
    }
}

/**
 * Resolves flat `nv.res.box_shape` bytes into Compose [out] at physical pixels `(xPx, yPx, wPx, hPx)`
 * through the Android backend's per-thread path sink (no per-call sink allocation).
 */
internal fun nvBuildBoxShapePath(
    out: Path,
    shapeBytes: ByteArray,
    xPx: Float,
    yPx: Float,
    wPx: Float,
    hPx: Float,
    insetPx: Float,
    density: Float,
): Boolean = NvBoxShapeDrawable.buildPath(out.asAndroidPath(), shapeBytes, xPx, yPx, wPx, hPx, insetPx, density)

/** Concentric `border_shape` focus-outline path, resolved once per box size. */
internal class NvShapeOutlinePath {
    val path = Path()
    private var builtW = -1f
    private var builtH = -1f
    private var builtMid = Float.NaN
    private var ok = false

    /** Outline stroke centerline `midPx` outside the shape; `false` when it does not resolve. */
    fun resolve(shapeBytes: ByteArray, w: Float, h: Float, midPx: Float, density: Float): Boolean {
        if (builtW != w || builtH != h || builtMid != midPx) {
            ok = nvBuildBoxShapePath(path, shapeBytes, 0f, 0f, w, h, -midPx, density)
            builtW = w
            builtH = h
            builtMid = midPx
        }
        return ok
    }
}

/**
 * Full unified `Visual::border_shape` box modifier: Canvas-blurred outer drop shadows (concave-safe,
 * never `Modifier.shadow`), solid / wide-gamut / gradient fill, inset shadows, concave-safe
 * `clipPath + 2w` round-join inner border, inner-path child clip, and concentric focus outline.
 * Shadows paint through the Android backend's [NvShapeShadowPainter] (shared with Android Views).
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
    val outlineSlots = NvShapeOutlineSlots()
    val outlineShape = SceneSemantics.OutlineShape()
    val borderCache = NvBorderDrawCache()
    val resolvedBorders = BoxBorders.Resolved()
    val shadowPainter = NvShapeShadowPainter()
    val fillPaint = Paint().apply { isAntiAlias = true }
    val gradGeom = FloatArray(4)
    val gradMatrix = Matrix()

    var builtW = -1f
    var builtH = -1f
    var hasOuter = false
    var hasInner = false
    var cachedShader: Shader? = null
    var cachedShaderW = -1f
    var cachedShaderH = -1f

    fun buildGradientShader(fill: BackgroundFill, w: Float, h: Float): Shader? =
        nvBuildGradientShader(fill, w, h, gradGeom, gradMatrix)

    return drawWithContent {
        val w = size.width
        val h = size.height
        if (w <= 0f || h <= 0f) {
            drawContent()
            return@drawWithContent
        }
        nvResolveBoxBorders(box, resolvedBorders)
        val uniform = resolvedBorders.isUniformBorder()
        val borderPx = if (uniform && resolvedBorders.widths[0] > 0f) resolvedBorders.widths[0] * density else 0f
        val hasStroke = resolvedBorders.hasVisibleBorder()
        val needInner = box.clipsOverflow || NvShapeShadowPainter.hasInset(box.boxShadows)

        if (builtW != w || builtH != h) {
            hasOuter = nvBuildBoxShapePath(outerPath, shapeBytes, 0f, 0f, w, h, 0f, density)
            hasInner = if (needInner) {
                if (borderPx > 0f) nvBuildBoxShapePath(innerPath, shapeBytes, 0f, 0f, w, h, borderPx, density)
                else hasOuter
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
        shadowPainter.paintOuter(
            canvas.nativeCanvas, shadows, shapeBytes, outerPath.asAndroidPath(), 0f, 0f, w, h, borderPx, density,
        )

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

        // 3. Inset shadows (clipped to innerPath; a collapsed inner path has no padding box).
        if (hasInner) {
            shadowPainter.paintInset(
                canvas.nativeCanvas, shadows, shapeBytes, activeInner.asAndroidPath(), 0f, 0f, w, h, borderPx, density,
            )
        }

        // 4. Optional BEFORE_BORDERS component paint.
        if (paintLayer == NvComposePaintLayer.BEFORE_BORDERS && paintDraw != null) {
            clipPath(outerPath) { paintDraw() }
        }

        // 5. Concave-safe inner border (uniform solid/double/dashed/dotted or per-side clipped to outerPath).
        if (hasStroke) {
            if (!uniform) {
                clipPath(outerPath) { nvDrawPerSideBorders(resolvedBorders, density, borderCache) }
            } else {
                val st = resolvedBorders.styles[0]
                val col = argb(resolvedBorders.colors[0])
                if (st == NvTables.Values.BorderStyle.DOUBLE && borderPx >= BoxBorders.DOUBLE_BORDER_MIN_WIDTH * density) {
                    val band = borderPx / 3f
                    val solid = borderCache.stroke(NvTables.Values.BorderStyle.SOLID, band * 2f, band, StrokeJoin.Round)
                    clipPath(outerPath) { drawPath(path = outerPath, color = col, style = solid) }
                    if (nvBuildBoxShapePath(borderCache.scratchPath, shapeBytes, 0f, 0f, w, h, borderPx - band, density)) {
                        clipPath(borderCache.scratchPath) { drawPath(path = borderCache.scratchPath, color = col, style = solid) }
                    }
                } else if (st == NvTables.Values.BorderStyle.DASHED || st == NvTables.Values.BorderStyle.DOTTED) {
                    if (nvBuildBoxShapePath(borderCache.scratchPath, shapeBytes, 0f, 0f, w, h, borderPx * 0.5f, density)) {
                        drawPath(path = borderCache.scratchPath, color = col, style = borderCache.stroke(st, borderPx, borderPx, StrokeJoin.Round))
                    } else {
                        clipPath(outerPath) {
                            drawPath(path = outerPath, color = col, style = borderCache.stroke(st, borderPx * 2f, borderPx, StrokeJoin.Round))
                        }
                    }
                } else if (borderPx > 0f) {
                    clipPath(outerPath) {
                        drawPath(path = outerPath, color = col, style = borderCache.stroke(NvTables.Values.BorderStyle.SOLID, borderPx * 2f, borderPx, StrokeJoin.Round))
                    }
                }
            }
        }

        // 6. Child content, clipped to innerPath when overflow clips. A collapsed inner path
        // (border >= min(w, h) / 2) leaves no padding box, so clipped children draw nothing.
        if (!box.clipsOverflow) {
            drawContent()
        } else if (hasInner) {
            clipPath(activeInner) { this@drawWithContent.drawContent() }
        }

        // 7. Optional FOREGROUND component paint.
        if (paintLayer == NvComposePaintLayer.FOREGROUND && paintDraw != null) {
            paintDraw()
        }

        // 8. Unclipped decoupled focus ring + styled concentric outline above children.
        nvDrawRingAndStyledOutline(box, resolvedBorders, density, outlineShape, outlineSlots, borderCache)
    }
}
