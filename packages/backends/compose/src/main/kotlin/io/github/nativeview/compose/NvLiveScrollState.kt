package io.github.nativeview.compose

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.gestures.stopScroll
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/**
 * Where a scroll container is on the screen, and where the runtime has it. [NvScrollContainer] registers one for each
 * container, also for hit tests and sticky boxes, which read it without an allocation.
 */
internal class NvLiveScrollState(
    val across: ScrollState,
    val down: ScrollState,
    var scrollsH: Boolean,
    var scrollsV: Boolean,
    var isRtl: Boolean,
    var density: Float,
    var fallbackXPx: Float,
    var fallbackYPx: Float,
    private val scope: CoroutineScope,
) {
    /** Where the runtime has the container, in dp: where it was told that people are, or a place that it chose since. */
    var placeX = 0f
        private set
    var placeY = 0f
        private set

    /** Where `scroll-snap-stop` counts from, in dp: the place that a gesture starts at, then the item its fling goes to. */
    var originX = 0f
    var originY = 0f

    /** The px on the screen that belong to the place. Whatever the scroll states say beyond that, people did. */
    private var seenAcross = across.value
    private var seenDown = down.value

    val isMoving: Boolean get() = across.isScrollInProgress || down.isScrollInProgress

    /** Direction-aware core horizontal scroll offset in px (`[-max, 0]` for RTL, `[0, max]` for LTR). */
    fun xPx(): Float =
        if (!scrollsH) fallbackXPx
        else if (isRtl) (across.value - across.maxValue).toFloat()
        else across.value.toFloat()

    fun yPx(): Float = if (scrollsV) down.value.toFloat() else fallbackYPx

    /** Converts a core horizontal scroll target (dp) to Compose's physical `[0, across.maxValue]` px. */
    fun toPhysicalXPx(coreXDp: Float): Int =
        if (isRtl) (across.maxValue + (coreXDp * density).roundToInt()).coerceIn(0, across.maxValue)
        else (coreXDp * density).roundToInt().coerceIn(0, across.maxValue)

    /** Brings the container to ([x], [y]) dp at once. A finger or a fling goes on from there. */
    fun moveTo(x: Float, y: Float) {
        originX += x - placeX
        originY += y - placeY
        placeX = x
        placeY = y
        show()
    }

    /** Whether people have scrolled since the runtime was told. [placeX] and [placeY] are where they are then. */
    fun takeStep(): Boolean {
        show()
        val isStep = (scrollsH && across.value != seenAcross) || (scrollsV && down.value != seenDown)
        if (scrollsH && isStep) {
            seenAcross = across.value
            placeX = xPx() / density
        }
        if (scrollsV && isStep) {
            seenDown = down.value
            placeY = yPx() / density
        }
        return isStep
    }

    fun beginGesture() {
        originX = placeX
        originY = placeY
    }

    /** Ends a fling, because the app has asked for another place. A finger that holds the container keeps it. */
    fun endFling() {
        end(across)
        end(down)
    }

    // The fling ends in this call, not in the next frame.
    private fun end(state: ScrollState) {
        if (state.isScrollInProgress) scope.launch(start = CoroutineStart.UNDISPATCHED) { state.stopScroll() }
    }

    /** Shows the place as far as the content goes, which can have grown since, and on top of it what people did. */
    private fun show() {
        if (scrollsH) seenAcross = across.show(toPhysicalXPx(placeX), seenAcross)
        if (scrollsV) seenDown = down.show((placeY * density).roundToInt().coerceIn(0, down.maxValue), seenDown)
    }

    private fun ScrollState.show(place: Int, seen: Int): Int {
        // Compose has already pulled the container back to the end of content that got shorter.
        if (place != seen) dispatchRawDelta((place - minOf(seen, maxValue)).toFloat())
        return place
    }
}
