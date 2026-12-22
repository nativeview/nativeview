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
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.graphicsLayer
import io.github.nativeview.host.MaskImage
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import java.util.Locale
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.min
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

private fun nvDecodeMaskBitmap(uri: String?, luminance: Boolean): Bitmap? {
    if (uri.isNullOrEmpty()) return null
    val raw: Bitmap? = when {
        uri.startsWith("data:") -> {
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
        uri.startsWith("file://") -> BitmapFactory.decodeFile(uri.substring(7))
        else -> null
    }
    if (raw == null || !luminance) return raw
    val w = raw.width
    val h = raw.height
    if (w <= 0 || h <= 0) return null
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
    return Bitmap.createBitmap(px, w, h, Bitmap.Config.ARGB_8888)
}

private fun nvBuildMaskShader(mask: MaskImage, w: Float, h: Float): Shader? {
    if (!(w > 0f) || !(h > 0f)) return null
    val lum = mask.isLuminance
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
    val offsets = FloatArray(n) { min(1f, max(0f, mask.stopOffset(it))) }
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

/** Applies `Visual::mix_blend_mode` (isolated `saveLayer` blend) around a node and its subtree. */
internal fun Modifier.nvMixBlendMode(mode: Int): Modifier {
    if (mode == NvTables.Values.BlendMode.NORMAL || !MaskImage.isValidBlendMode(mode)) return this
    val paint = Paint().apply { blendMode = nvComposeBlendMode(mode) }
    return drawWithContent {
        val bounds = Rect(Offset.Zero, size)
        drawContext.canvas.saveLayer(bounds, paint)
        try {
            drawContent()
        } finally {
            drawContext.canvas.restore()
        }
    }
}

/** Applies `Visual::mask_image` (`Linear | Radial | Conic | Image`, `Alpha | Luminance`) via `BlendMode.DstIn`. */
internal fun Modifier.nvMaskImage(mask: MaskImage?): Modifier {
    if (mask == null) return this
    val paint = Paint().apply { blendMode = BlendMode.DstIn }
    var cachedW = -1f
    var cachedH = -1f
    var cachedShader: Shader? = null
    return graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
        drawContent()
        val w = size.width
        val h = size.height
        if (w > 0f && h > 0f) {
            if (w != cachedW || h != cachedH) {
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
