package io.github.nativeview.modules.svg.compose

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.LayoutDirection
import io.github.nativeview.hybrid.SvgClient
import kotlin.math.roundToInt

private fun packComposeColorRgba(color: Color): Int {
    val r = (color.red * 255f).roundToInt().coerceIn(0, 255)
    val g = (color.green * 255f).roundToInt().coerceIn(0, 255)
    val b = (color.blue * 255f).roundToInt().coerceIn(0, 255)
    val a = (color.alpha * 255f).roundToInt().coerceIn(0, 255)
    return r or (g shl 8) or (b shl 16) or (a shl 24)
}

/**
 * Standalone Jetpack Compose SVG vector view backed by [NvSvgPainter] over canonical validated
 * flat `nv.res.svg_picture` bytes (full paths, gradients, dashes, clips, and filter layers).
 */
@Composable
fun NvSvg(
    pictureBytes: ByteArray?,
    modifier: Modifier = Modifier,
    tint: Color? = null,
    opacity: Float = 1f,
    mirrorDirectional: Boolean = false,
    contentDescription: String? = null,
) {
    val painter = remember { NvSvgPainter() }
    val isRtl = mirrorDirectional && LocalLayoutDirection.current == LayoutDirection.Rtl
    val tintRgba = tint?.let(::packComposeColorRgba)
    val clampedOpacity = if (opacity.isFinite()) opacity.coerceIn(0f, 1f) else 1f

    var canvasModifier = modifier
    if (clampedOpacity < 1f) {
        canvasModifier = canvasModifier.alpha(clampedOpacity)
    }
    if (contentDescription != null) {
        canvasModifier = canvasModifier.semantics {
            this.contentDescription = contentDescription
            this.role = Role.Image
        }
    }

    Canvas(modifier = canvasModifier) {
        if (pictureBytes != null && pictureBytes.isNotEmpty() && clampedOpacity > 0f) {
            painter.draw(this, pictureBytes, tintRgba, isRtl)
        }
    }
}

/**
 * Standalone Jetpack Compose SVG vector view compiling `<svg>` [markup] once via [compileMarkup]
 * (defaulting to [SvgClient.parseMarkup]) and caching the compiled `nv.res.svg_picture` bytes
 * across recompositions with unchanged markup.
 */
@Composable
fun NvSvg(
    markup: String,
    modifier: Modifier = Modifier,
    compileMarkup: ((String) -> ByteArray)? = null,
    tint: Color? = null,
    opacity: Float = 1f,
    mirrorDirectional: Boolean = false,
    contentDescription: String? = null,
) {
    val compiledBytes = remember(markup, compileMarkup) {
        if (markup.isEmpty()) {
            null
        } else {
            runCatching {
                if (compileMarkup != null) {
                    compileMarkup(markup)
                } else {
                    SvgClient().use { it.parseMarkup(markup) }
                }
            }.getOrNull()
        }
    }
    NvSvg(
        pictureBytes = compiledBytes,
        modifier = modifier,
        tint = tint,
        opacity = opacity,
        mirrorDirectional = mirrorDirectional,
        contentDescription = contentDescription,
    )
}
