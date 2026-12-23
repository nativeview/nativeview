package io.github.nativeview.modules.slider.compose

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.input.pointer.pointerInput
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.modules.slider.SliderModel
import io.github.nativeview.modules.slider.generated.NvSliderPolicy
import io.github.nativeview.modules.slider.generated.NvSliderTables
import kotlin.math.abs

@Composable
internal fun FluidSliderContent(
    nodeId: Int,
    snap: NvSliderSnapshot,
    lo: Float,
    hi: Float,
    hasRange: Boolean,
    quantized: Float,
    interactive: Boolean,
    isRtl: Boolean,
    activeColor: Color,
    inactiveColor: Color,
    isDark: Boolean,
    containerMod: Modifier,
    controller: NvSurfaceController,
) {
    var isDragging by remember(nodeId) { mutableStateOf(false) }
    var dragValue by remember(nodeId) { mutableFloatStateOf(quantized) }
    var stretchDp by remember(nodeId) { mutableFloatStateOf(0f) }
    val displayValue = if (isDragging) dragValue else quantized

    val activeT by animateFloatAsState(
        targetValue = if (isDragging) 1f else 0f,
        animationSpec = spring(dampingRatio = 0.72f, stiffness = 420f),
        label = "nvFluidSliderExpand",
    )

    val clipPath = remember(nodeId) { Path() }
    val spanScratch = remember(nodeId) { FloatArray(2) }

    val gestureMod = if (interactive && hasRange) {
        Modifier.pointerInput(
            nodeId,
            lo,
            hi,
            snap.step,
            snap.tickCount,
            snap.snapToTicks,
            snap.vertical,
            isRtl,
        ) {
            val limitDp = SliderModel.defaultFluidStretchLimitDp()
            fun sendEvent(eventId: Int, value: Float) {
                val canonical = if (value == 0f) 0f else value
                controller.sendTableEvent(
                    tableKey = NvSliderTables.Slider.KEY,
                    eventId = eventId,
                    nodeId = nodeId,
                    p0 = canonical.toRawBits(),
                )
            }

            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                down.consume()
                isDragging = true
                var lastStretch = 0f
                var lastVal = Float.NaN

                fun updateForOffset(offset: Offset, emitAlways: Boolean) {
                    val spanPx = if (snap.vertical) size.height.toFloat() else size.width.toFloat()
                    if (spanPx <= 0f) return
                    val pos = when {
                        snap.vertical -> spanPx - offset.y
                        isRtl -> spanPx - offset.x
                        else -> offset.x
                    }
                    val overscrollPx = when {
                        pos < 0f -> pos
                        pos > spanPx -> pos - spanPx
                        else -> 0f
                    }
                    val rawStretch = SliderModel.rubberBandStretch(overscrollPx / density, limitDp)
                    val newStretch = if (abs(rawStretch) < 1e-4f) 0f else rawStretch
                    stretchDp = newStretch
                    if (newStretch != lastStretch) {
                        lastStretch = newStretch
                        sendEvent(NvSliderTables.Slider.Event.STRETCH, newStretch)
                    }
                    val rawFrac = (pos / spanPx).coerceIn(0f, 1f)
                    val rawVal = (lo.toDouble() + (hi.toDouble() - lo.toDouble()) * rawFrac.toDouble()).toFloat()
                    val q = SliderModel.quantizeTicks(
                        rawVal,
                        lo,
                        hi,
                        snap.step,
                        snap.tickCount,
                        snap.snapToTicks,
                    )
                    dragValue = q
                    if (emitAlways || lastVal != q) {
                        lastVal = q
                        sendEvent(NvSliderTables.Slider.Event.CHANGE, q)
                    }
                }

                updateForOffset(down.position, emitAlways = true)
                var committed = false
                try {
                    while (true) {
                        val event = awaitPointerEvent()
                        val change = event.changes.firstOrNull { it.id == down.id } ?: event.changes.firstOrNull()
                        if (change == null) break
                        if (!change.pressed) {
                            change.consume()
                            committed = true
                            break
                        }
                        if (change.isConsumed) {
                            break
                        }
                        change.consume()
                        updateForOffset(change.position, emitAlways = false)
                    }
                } finally {
                    isDragging = false
                    stretchDp = 0f
                    if (lastStretch != 0f) {
                        sendEvent(NvSliderTables.Slider.Event.STRETCH, 0f)
                    }
                    if (committed && lastVal.isFinite()) {
                        sendEvent(NvSliderTables.Slider.Event.COMMIT, lastVal)
                    }
                }
            }
        }
    } else {
        Modifier
    }

    Box(modifier = containerMod.then(gestureMod), contentAlignment = Alignment.Center) {
        Canvas(modifier = Modifier.fillMaxSize()) {
            val w = size.width
            val h = size.height
            if (w <= 0f || h <= 0f) return@Canvas

            val limitDp = SliderModel.defaultFluidStretchLimitDp()
            val stretchRatio = if (limitDp > 0f) stretchDp / limitDp else 0f
            val thickDp = SliderModel.fluidTrackThickness(
                SliderModel.defaultFluidRestThicknessDp(),
                SliderModel.defaultFluidExpandedThicknessDp(),
                activeT,
                stretchRatio,
            )
            val maxCrossPx = if (snap.vertical) w else h
            val thickPx = minOf(thickDp * density, maxCrossPx)
            if (thickPx <= 0f) return@Canvas
            val radius = thickPx * 0.5f
            val stretchPx = stretchDp * density

            val trackRect = if (snap.vertical) {
                val cx = w * 0.5f
                var top = 0f
                var bottom = h
                if (stretchPx > 0f) top -= stretchPx else if (stretchPx < 0f) bottom -= stretchPx
                Rect(cx - radius, top, cx + radius, bottom)
            } else {
                val cy = h * 0.5f
                var left = 0f
                var right = w
                if (isRtl) {
                    if (stretchPx > 0f) left -= stretchPx else if (stretchPx < 0f) right -= stretchPx
                } else {
                    if (stretchPx > 0f) right += stretchPx else if (stretchPx < 0f) left += stretchPx
                }
                Rect(left, cy - radius, right, cy + radius)
            }

            drawRoundRect(
                color = inactiveColor,
                topLeft = trackRect.topLeft,
                size = trackRect.size,
                cornerRadius = CornerRadius(radius, radius),
            )

            val frac = SliderModel.fraction(displayValue, lo, hi)
            val neutralFrac = SliderModel.neutralFraction(snap.hasNeutralValue, snap.neutralValue, lo, hi)
            SliderModel.fillSpan(frac, neutralFrac, spanScratch)
            val spanStart = spanScratch[0]
            val spanEnd = spanScratch[1]

            clipPath.reset()
            clipPath.addRoundRect(RoundRect(trackRect, CornerRadius(radius, radius)))
            clipPath(clipPath) {
                if (spanEnd > spanStart) {
                    if (snap.vertical) {
                        val len = trackRect.height
                        val fTop = trackRect.bottom - len * spanEnd
                        val fBot = trackRect.bottom - len * spanStart
                        drawRect(
                            color = activeColor,
                            topLeft = Offset(trackRect.left, fTop),
                            size = Size(trackRect.width, (fBot - fTop).coerceAtLeast(0f)),
                        )
                    } else {
                        val len = trackRect.width
                        val fLeft = if (isRtl) trackRect.right - len * spanEnd else trackRect.left + len * spanStart
                        val fRight = if (isRtl) trackRect.right - len * spanStart else trackRect.left + len * spanEnd
                        drawRect(
                            color = activeColor,
                            topLeft = Offset(fLeft, trackRect.top),
                            size = Size((fRight - fLeft).coerceAtLeast(0f), trackRect.height),
                        )
                    }
                }

                val renderedTicks = minOf(snap.tickCount, NvSliderPolicy.SLIDER_MAX_RENDERED_TICKS)
                if (renderedTicks >= 2) {
                    val tickR = minOf(SliderModel.defaultTickDiameterDp() * density * 0.5f, radius * 0.6f)
                    if (tickR >= 0.5f) {
                        val inset = maxOf(radius, tickR + density)
                        val onFill = Color(0xB4FFFFFF)
                        val useLightTrackTicks = if (inactiveColor.alpha < 0.5f) {
                            isDark
                        } else {
                            (0.299f * inactiveColor.red + 0.587f * inactiveColor.green + 0.114f * inactiveColor.blue) < 0.55f
                        }
                        val onTrack = if (useLightTrackTicks) Color(0x8CFFFFFF) else Color(0x78475569)
                        if (snap.vertical) {
                            val cx = trackRect.center.x
                            val usable = (trackRect.height - inset * 2f).coerceAtLeast(0f)
                            for (i in 0 until renderedTicks) {
                                val tf = SliderModel.tickFraction(i, renderedTicks)
                                val cy = trackRect.bottom - inset - usable * tf
                                val insideFill = tf in spanStart..spanEnd && spanEnd > spanStart
                                drawCircle(
                                    color = if (insideFill) onFill else onTrack,
                                    radius = tickR,
                                    center = Offset(cx, cy),
                                )
                            }
                        } else {
                            val cy = trackRect.center.y
                            val usable = (trackRect.width - inset * 2f).coerceAtLeast(0f)
                            for (i in 0 until renderedTicks) {
                                val tf = SliderModel.tickFraction(i, renderedTicks)
                                val cx = if (isRtl) {
                                    trackRect.right - inset - usable * tf
                                } else {
                                    trackRect.left + inset + usable * tf
                                }
                                val insideFill = tf in spanStart..spanEnd && spanEnd > spanStart
                                drawCircle(
                                    color = if (insideFill) onFill else onTrack,
                                    radius = tickR,
                                    center = Offset(cx, cy),
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}
