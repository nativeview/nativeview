package io.github.nativeview.compose

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BitmapShader
import android.graphics.LinearGradient
import android.graphics.Matrix
import android.graphics.RadialGradient
import android.graphics.Shader
import android.graphics.SweepGradient
import android.util.Base64
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.node.invalidateDraw
import androidx.compose.ui.platform.InspectorInfo
import io.github.nativeview.host.generated.NvMaskImageView
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import java.util.LinkedHashMap
import java.util.Locale
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.roundToInt
import kotlin.math.sin

/** Maps all 17 CSS/IR `BlendMode` discriminants (`0..=16`) onto Compose [BlendMode]. */
internal fun nvComposeBlendMode(mode: Int): BlendMode = when (mode) {
    NvTables.Values.BlendMode.MULTIPLY -> BlendMode.Multiply
    NvTables.Values.BlendMode.SCREEN -> BlendMode.Screen
    NvTables.Values.BlendMode.OVERLAY -> BlendMode.Overlay
    NvTables.Values.BlendMode.DARKEN -> BlendMode.Darken
    NvTables.Values.BlendMode.LIGHTEN -> BlendMode.Lighten
    NvTables.Values.BlendMode.COLOR_DODGE -> BlendMode.ColorDodge
    NvTables.Values.BlendMode.COLOR_BURN -> BlendMode.ColorBurn
    NvTables.Values.BlendMode.HARD_LIGHT -> BlendMode.Hardlight
    NvTables.Values.BlendMode.SOFT_LIGHT -> BlendMode.Softlight
    NvTables.Values.BlendMode.DIFFERENCE -> BlendMode.Difference
    NvTables.Values.BlendMode.EXCLUSION -> BlendMode.Exclusion
    NvTables.Values.BlendMode.HUE -> BlendMode.Hue
    NvTables.Values.BlendMode.SATURATION -> BlendMode.Saturation
    NvTables.Values.BlendMode.COLOR -> BlendMode.Color
    NvTables.Values.BlendMode.LUMINOSITY -> BlendMode.Luminosity
    NvTables.Values.BlendMode.PLUS_LIGHTER -> BlendMode.Plus
    else -> BlendMode.SrcOver
}

/** Exact CSS Masking L1 mask stop ARGB: alpha channel for Alpha mode, Rec.709 `luma * a` for Luminance. */
private fun nvMaskStopArgb(rgba: Int, luminance: Boolean): Int {
    val a = (rgba ushr 24) and 0xFF
    if (!luminance) return a shl 24
    val r = rgba and 0xFF
    val g = (rgba ushr 8) and 0xFF
    val b = (rgba ushr 16) and 0xFF
    val luma = ((0.2126 * r + 0.7152 * g + 0.0722 * b) * (a / 255.0)).roundToInt().coerceIn(0, 255)
    return luma shl 24
}

private const val MAX_MASK_BITMAP_CACHE = 32
private val nvMaskBitmapCache = object : LinkedHashMap<String, Bitmap?>(32, 0.75f, true) {
    override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, Bitmap?>?): Boolean =
        size > MAX_MASK_BITMAP_CACHE
}

private fun nvDecodeMaskBitmap(uri: String?, luminance: Boolean): Bitmap? {
    if (uri.isNullOrEmpty()) return null
    val key = (if (luminance) "L|" else "A|") + uri
    synchronized(nvMaskBitmapCache) {
        if (nvMaskBitmapCache.containsKey(key)) return nvMaskBitmapCache[key]
    }
    val raw: Bitmap? = when {
        uri.regionMatches(0, "data:", 0, 5, ignoreCase = true) -> {
            val comma = uri.indexOf(',')
            if (comma > 0 && uri.substring(0, comma).lowercase(Locale.ROOT).contains(";base64")) {
                try {
                    val bytes = Base64.decode(uri.substring(comma + 1), Base64.DEFAULT)
                    BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
                } catch (_: IllegalArgumentException) {
                    null
                }
            } else null
        }
        uri.regionMatches(0, "file://", 0, 7, ignoreCase = true) -> BitmapFactory.decodeFile(uri.substring(7))
        else -> null
    }
    val result: Bitmap? = if (raw == null || !luminance) {
        raw
    } else {
        val w = raw.width
        val h = raw.height
        if (w <= 0 || h <= 0) {
            null
        } else {
            val px = IntArray(w * h)
            raw.getPixels(px, 0, w, 0, 0, w, h)
            for (i in px.indices) {
                val argb = px[i]
                val a = (argb ushr 24) and 0xFF
                val r = (argb ushr 16) and 0xFF
                val g = (argb ushr 8) and 0xFF
                val b = argb and 0xFF
                val luma = ((0.2126 * r + 0.7152 * g + 0.0722 * b) * (a / 255.0)).roundToInt().coerceIn(0, 255)
                px[i] = luma shl 24
            }
            Bitmap.createBitmap(px, w, h, Bitmap.Config.ARGB_8888)
        }
    }
    synchronized(nvMaskBitmapCache) { nvMaskBitmapCache[key] = result }
    return result
}

private fun nvBuildMaskShader(mask: NvMaskImageView, w: Float, h: Float): Shader? {
    if (!(w > 0f) || !(h > 0f)) return null
    val lum = mask.mode == NvRuntimeAbi.MASK_MODE_LUMINANCE
    if (mask.tag == NvRuntimeAbi.MASK_IMAGE_TAG_IMAGE) {
        val bmp = nvDecodeMaskBitmap(mask.uri, lum) ?: return null
        if (bmp.width <= 0 || bmp.height <= 0) return null
        return BitmapShader(bmp, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP).apply {
            setLocalMatrix(Matrix().apply { setScale(w / bmp.width.toFloat(), h / bmp.height.toFloat()) })
        }
    }
    val n = mask.stopCount
    if (n < 2) return null
    val colors = IntArray(n) { nvMaskStopArgb(mask.stopColor(it), lum) }
    val offsets = FloatArray(n) { mask.stopOffset(it) }
    return when (mask.tag) {
        NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR -> {
            val rad = Math.toRadians(mask.angleDeg.toDouble())
            val dx = sin(rad)
            val dy = -cos(rad)
            val half = 0.5 * (abs(dx) * w + abs(dy) * h)
            val cx = w * 0.5
            val cy = h * 0.5
            LinearGradient(
                (cx - dx * half).toFloat(), (cy - dy * half).toFloat(),
                (cx + dx * half).toFloat(), (cy + dy * half).toFloat(),
                colors, offsets, Shader.TileMode.CLAMP,
            )
        }
        NvRuntimeAbi.MASK_IMAGE_TAG_RADIAL -> {
            val cx = mask.cx * w
            val cy = mask.cy * h
            val rx = mask.rx * w * 0.5f
            val ry = mask.ry * h * 0.5f
            if (rx <= 1e-6f || ry <= 1e-6f) {
                val last = colors[n - 1]
                LinearGradient(0f, 0f, w, 0f, intArrayOf(last, last), floatArrayOf(0f, 1f), Shader.TileMode.CLAMP)
            } else {
                val r = max(rx, ry)
                RadialGradient(cx, cy, r, colors, offsets, Shader.TileMode.CLAMP).apply {
                    if (abs(rx - ry) > 1e-4f && r > 0f) {
                        setLocalMatrix(Matrix().apply { setScale(rx / r, ry / r, cx, cy) })
                    }
                }
            }
        }
        NvRuntimeAbi.MASK_IMAGE_TAG_CONIC -> {
            val cx = mask.cx * w
            val cy = mask.cy * h
            SweepGradient(cx, cy, colors, offsets).apply {
                setLocalMatrix(Matrix().apply { setRotate(Math.toDegrees(mask.startAngleRad.toDouble()).toFloat() - 90f, cx, cy) })
            }
        }
        else -> null
    }
}

private class NvMixBlendModeNode(var mode: Int) : Modifier.Node(), DrawModifierNode {
    private val paint = Paint().apply { blendMode = nvComposeBlendMode(mode) }

    fun updateMode(next: Int) {
        if (mode != next) {
            mode = next
            paint.blendMode = nvComposeBlendMode(next)
            invalidateDraw()
        }
    }

    override fun ContentDrawScope.draw() {
        val nc = drawContext.canvas.nativeCanvas
        val save = nc.saveLayer(null, paint.asFrameworkPaint())
        try {
            drawContent()
        } finally {
            nc.restoreToCount(save)
        }
    }
}

private data class NvMixBlendModeElement(val mode: Int) : ModifierNodeElement<NvMixBlendModeNode>() {
    override fun create(): NvMixBlendModeNode = NvMixBlendModeNode(mode)
    override fun update(node: NvMixBlendModeNode) { node.updateMode(mode) }
    override fun InspectorInfo.inspectableProperties() { name = "nvMixBlendMode"; properties["mode"] = mode }
}

private class NvMaskImageNode(var mask: NvMaskImageView) : Modifier.Node(), DrawModifierNode {
    private val paint = Paint().apply { blendMode = BlendMode.DstIn }
    private var cachedMask: NvMaskImageView? = null
    private var cachedW = -1f
    private var cachedH = -1f
    private var cachedShader: Shader? = null

    fun updateMask(next: NvMaskImageView) {
        if (mask != next) {
            mask = next
            cachedMask = null
            invalidateDraw()
        }
    }

    override fun ContentDrawScope.draw() {
        drawContent()
        val w = size.width
        val h = size.height
        if (w > 0f && h > 0f) {
            if (cachedMask != mask || w != cachedW || h != cachedH) {
                cachedMask = mask
                cachedW = w
                cachedH = h
                cachedShader = nvBuildMaskShader(mask, w, h)
            }
            val sh = cachedShader
            if (sh != null) {
                paint.shader = sh
                drawContext.canvas.drawRect(Rect(Offset.Zero, size), paint)
                paint.shader = null
            }
        }
    }
}

private data class NvMaskImageElement(val mask: NvMaskImageView) : ModifierNodeElement<NvMaskImageNode>() {
    override fun create(): NvMaskImageNode = NvMaskImageNode(mask)
    override fun update(node: NvMaskImageNode) { node.updateMask(mask) }
    override fun InspectorInfo.inspectableProperties() { name = "nvMaskImage" }
}

/** Applies the captured (valid) `Visual::mix_blend_mode` (isolated unbounded `saveLayer` blend) around a node and its subtree. */
internal fun Modifier.nvMixBlendMode(mode: Int): Modifier {
    if (mode == NvTables.Values.BlendMode.NORMAL) return this
    return this.then(NvMixBlendModeElement(mode))
}

/** Applies `Visual::mask_image` (`Linear | Radial | Conic | Image`, `Alpha | Luminance`) via `BlendMode.DstIn` with `mask-clip: border-box`. */
internal fun Modifier.nvMaskImage(mask: NvMaskImageView?): Modifier {
    if (mask == null) return this
    return this.graphicsLayer {
        compositingStrategy = CompositingStrategy.Offscreen
        clip = true
    }.then(NvMaskImageElement(mask))
}
