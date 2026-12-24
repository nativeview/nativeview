package io.github.nativeview.modules.gauge.compose

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import io.github.nativeview.modules.gauge.GaugeCanvasPainter
import io.github.nativeview.modules.gauge.GaugeModel

private fun argbToPackedRgba(argb: Int): Int {
    val a = (argb ushr 24) and 0xFF
    val r = (argb ushr 16) and 0xFF
    val g = (argb ushr 8) and 0xFF
    val b = argb and 0xFF
    return (a shl 24) or (b shl 16) or (g shl 8) or r
}

/**
 * Standalone Jetpack Compose gauge component (zero NativeView scene or controller required).
 *
 * Paints circular arc rings and linear rounded bars directly via [GaugeCanvasPainter].
 */
@Composable
fun NvGauge(
    value: Float,
    modifier: Modifier = Modifier,
    min: Float = 0f,
    max: Float = 1f,
    style: GaugeModel.Style = GaugeModel.Style.CIRCULAR,
    label: String = "",
    valueText: String = "",
    tint: Color? = null,
    textColor: Color = Color.Black,
) {
    val painter = remember { GaugeCanvasPainter() }
    val fraction = GaugeModel.normalize(value, min, max)
    val hasTint = tint != null
    val tintRgba = tint?.let { argbToPackedRgba(it.toArgb()) } ?: 0
    val inheritedRgba = argbToPackedRgba(textColor.toArgb())
    val desc = when {
        label.isNotEmpty() && valueText.isNotEmpty() -> "$label: $valueText"
        label.isNotEmpty() -> label
        valueText.isNotEmpty() -> valueText
        else -> null
    }
    val semanticModifier = if (desc != null) {
        modifier.semantics { contentDescription = desc }
    } else {
        modifier
    }
    Canvas(modifier = semanticModifier) {
        drawIntoCanvas { canvas ->
            painter.draw(
                canvas.nativeCanvas,
                size.width,
                size.height,
                density,
                fraction,
                style.isCircular(),
                valueText,
                hasTint,
                tintRgba,
                inheritedRgba,
            )
        }
    }
}

/** Standalone Jetpack Compose gauge overload taking a pre-built [GaugeModel]. */
@Composable
fun NvGauge(
    model: GaugeModel,
    modifier: Modifier = Modifier,
    textColor: Color = Color.Black,
) {
    val painter = remember { GaugeCanvasPainter() }
    val inheritedRgba = argbToPackedRgba(textColor.toArgb())
    val desc = when {
        model.label().isNotEmpty() && model.valueText().isNotEmpty() -> "${model.label()}: ${model.valueText()}"
        model.label().isNotEmpty() -> model.label()
        model.valueText().isNotEmpty() -> model.valueText()
        else -> null
    }
    val semanticModifier = if (desc != null) {
        modifier.semantics { contentDescription = desc }
    } else {
        modifier
    }
    Canvas(modifier = semanticModifier) {
        drawIntoCanvas { canvas ->
            painter.draw(
                canvas.nativeCanvas,
                size.width,
                size.height,
                density,
                model.normalizedFraction(),
                model.style().isCircular(),
                model.valueText(),
                model.hasTint(),
                model.tintRgba(),
                inheritedRgba,
            )
        }
    }
}
