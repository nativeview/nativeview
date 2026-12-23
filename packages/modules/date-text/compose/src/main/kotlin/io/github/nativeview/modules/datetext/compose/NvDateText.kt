package io.github.nativeview.modules.datetext.compose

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
import io.github.nativeview.compose.NvComposeSecondTicker
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.datetext.DateTextCanvasPainter
import io.github.nativeview.modules.datetext.DateTextModel

private fun argbToPackedRgba(argb: Int): Int {
    val a = (argb ushr 24) and 0xFF
    val r = (argb ushr 16) and 0xFF
    val g = (argb ushr 8) and 0xFF
    val b = argb and 0xFF
    return (a shl 24) or (b shl 16) or (g shl 8) or r
}

/**
 * Standalone Jetpack Compose live date/countdown/timer component (zero NativeView scene or
 * controller required).
 *
 * Paints via [DateTextCanvasPainter] and drives a self-cleaning 1 Hz [NvComposeSecondTicker]
 * whenever the mode is time-varying and [fixedNowEpochSeconds] is `null`.
 */
@Composable
fun NvDateText(
    targetEpochS: Long = 0L,
    modifier: Modifier = Modifier,
    startEpochS: Long = 0L,
    mode: DateTextModel.Mode = DateTextModel.Mode.TIMER,
    fallback: String = "",
    color: Color = Color.Black,
    fontSizeDp: Float = 0f,
    fontWeight: Int = 400,
    italic: Boolean = false,
    textAlign: Int = NvTables.Values.TextAlign.START,
    letterSpacingDp: Float = 0f,
    fixedNowEpochSeconds: Long? = null,
) {
    val painter = remember { DateTextCanvasPainter() }
    val ticker = remember(fixedNowEpochSeconds == null) {
        NvComposeSecondTicker(
            nowEpochMillis = {
                if (fixedNowEpochSeconds != null) fixedNowEpochSeconds * 1000L else System.currentTimeMillis()
            },
            liveClock = fixedNowEpochSeconds == null,
        )
    }
    val timeVarying = DateTextModel.isTimeVarying(startEpochS, targetEpochS, mode, fallback)
    ticker.sync(timeVarying && fixedNowEpochSeconds == null)

    // Read tickState so Compose invalidates the draw phase once per second while ticking live.
    val _tick = ticker.tickState.value
    val nowS = fixedNowEpochSeconds ?: Math.floorDiv(System.currentTimeMillis(), 1000L)
    val formatted = remember(startEpochS, targetEpochS, mode, fallback, nowS, _tick) {
        val out = StringBuilder(32)
        DateTextModel.formatInto(startEpochS, targetEpochS, mode, fallback, nowS, out)
        out.toString()
    }
    val colorRgba = argbToPackedRgba(color.toArgb())
    val semanticModifier = if (formatted.isNotEmpty()) {
        modifier.semantics { contentDescription = formatted }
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
                startEpochS,
                targetEpochS,
                mode,
                fallback,
                nowS,
                colorRgba,
                fontSizeDp,
                fontWeight,
                italic,
                textAlign,
                letterSpacingDp,
            )
        }
    }
}

/** Standalone Jetpack Compose overload taking a pre-built [DateTextModel]. */
@Composable
fun NvDateText(
    model: DateTextModel,
    modifier: Modifier = Modifier,
    color: Color = Color.Black,
    fontSizeDp: Float = 0f,
    fontWeight: Int = 400,
    italic: Boolean = false,
    textAlign: Int = NvTables.Values.TextAlign.START,
    letterSpacingDp: Float = 0f,
    fixedNowEpochSeconds: Long? = null,
) {
    NvDateText(
        targetEpochS = model.targetEpochS(),
        modifier = modifier,
        startEpochS = model.startEpochS(),
        mode = model.mode(),
        fallback = model.fallback(),
        color = color,
        fontSizeDp = fontSizeDp,
        fontWeight = fontWeight,
        italic = italic,
        textAlign = textAlign,
        letterSpacingDp = letterSpacingDp,
        fixedNowEpochSeconds = fixedNowEpochSeconds,
    )
}
