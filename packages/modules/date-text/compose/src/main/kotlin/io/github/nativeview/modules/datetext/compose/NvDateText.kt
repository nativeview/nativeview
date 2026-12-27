package io.github.nativeview.modules.datetext.compose

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.datetext.DateTextCanvasPainter
import io.github.nativeview.modules.datetext.DateTextModel
import kotlinx.coroutines.delay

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
    relativeStyle: DateTextModel.RelativeStyle = DateTextModel.RelativeStyle.COMPACT,
    timeZone: String = "",
    locale: String = "",
    color: Color = Color.Black,
    fontSizeDp: Float = 0f,
    fontWeight: Int = 400,
    italic: Boolean = false,
    textAlign: Int = NvTables.Values.TextAlign.START,
    letterSpacingDp: Float = 0f,
    fixedNowEpochSeconds: Long? = null,
) {
    val painter = remember { DateTextCanvasPainter() }
    var tick by remember { mutableLongStateOf(0L) }
    LaunchedEffect(startEpochS, targetEpochS, mode, relativeStyle, timeZone, fallback, fixedNowEpochSeconds) {
        if (fixedNowEpochSeconds != null) return@LaunchedEffect
        while (true) {
            val delayMs = DateTextModel.nextChangeDelayMs(
                startEpochS, targetEpochS, mode, relativeStyle, timeZone, fallback, System.currentTimeMillis(),
            )
            if (delayMs < 0L) break
            delay(delayMs)
            tick++
        }
    }

    val _tick = tick
    val nowS = fixedNowEpochSeconds ?: Math.floorDiv(System.currentTimeMillis(), 1000L)
    val formatted = remember(startEpochS, targetEpochS, mode, relativeStyle, timeZone, locale, fallback, nowS, _tick) {
        val out = StringBuilder(48)
        DateTextModel.formatInto(startEpochS, targetEpochS, mode, relativeStyle, timeZone, locale, fallback, nowS, out)
        out.toString()
    }
    val anchor = if (targetEpochS != 0L) targetEpochS else startEpochS
    val tooltip = remember(anchor, timeZone, locale) {
        if (anchor != 0L) DateTextModel.formatTooltip(anchor, timeZone, locale) else ""
    }
    val a11yLabel = when {
        formatted.isNotEmpty() && tooltip.isNotEmpty() && mode == DateTextModel.Mode.RELATIVE -> "$formatted ($tooltip)"
        formatted.isNotEmpty() -> formatted
        else -> ""
    }
    val colorRgba = argbToPackedRgba(color.toArgb())
    val semanticModifier = if (a11yLabel.isNotEmpty()) {
        modifier.semantics { contentDescription = a11yLabel }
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
                relativeStyle,
                timeZone,
                locale,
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
        relativeStyle = model.relativeStyle(),
        timeZone = model.timeZone(),
        locale = model.locale(),
        color = color,
        fontSizeDp = fontSizeDp,
        fontWeight = fontWeight,
        italic = italic,
        textAlign = textAlign,
        letterSpacingDp = letterSpacingDp,
        fixedNowEpochSeconds = fixedNowEpochSeconds,
    )
}
