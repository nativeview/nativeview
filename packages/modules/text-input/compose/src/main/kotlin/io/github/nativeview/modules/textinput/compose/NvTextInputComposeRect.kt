package io.github.nativeview.modules.textinput.compose

import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.style.ResolvedTextDirection
import io.github.nativeview.modules.textinput.NvTextInputSelection
import io.github.nativeview.modules.textinput.NvTextInputSelectionRect

/**
 * Pure Compose caret/selection bounding-rect geometry helpers for [NvTextInputComposeComponent]:
 * internal `BasicTextField` scroll-offset tracking, strictly half-open `[lineStart, lineEnd)`
 * multi-line intersections, and mixed-BiDi visual fragment unions.
 */
internal object NvTextInputComposeRect {
    /**
     * Mirrors Compose `TextFieldScrollerPosition.update` so caret/range coordinates account for
     * `BasicTextField`'s internal horizontal (single-line) or vertical (multiline) scroll offset.
     */
    fun updateScrollOffsetPx(
        currentScrollPx: Float,
        layout: TextLayoutResult,
        cursorOffset: Int,
        viewportWidthPx: Float,
        viewportHeightPx: Float,
        singleLine: Boolean,
    ): Float {
        val len = layout.layoutInput.text.length
        val safeCursor = cursorOffset.coerceIn(0, len)
        val cursor = layout.getCursorRect(safeCursor)
        val viewportSpan = if (singleLine) viewportWidthPx else viewportHeightPx
        val contentSpan = if (singleLine) layout.size.width.toFloat() else layout.size.height.toFloat()
        val maxScroll = (contentSpan - viewportSpan).coerceAtLeast(0f)
        if (maxScroll <= 0f || viewportSpan <= 0f) return 0f
        var next = currentScrollPx.coerceIn(0f, maxScroll)
        val curStart = if (singleLine) cursor.left else cursor.top
        val curEnd = if (singleLine) cursor.right else cursor.bottom
        if (curEnd > next + viewportSpan) {
            next = curEnd - viewportSpan
        } else if (curStart < next) {
            next = curStart
        }
        return next.coerceIn(0f, maxScroll)
    }

    /**
     * Measures caret or selection range into surface dp coordinates and encodes the 6-word
     * `SelectionRect` payload into [outPayload]. Returns `false` if coordinates or layout are
     * unavailable.
     */
    fun measureInto(
        fieldCoords: LayoutCoordinates?,
        textCoords: LayoutCoordinates?,
        layout: TextLayoutResult?,
        text: String,
        selection: TextRange,
        composing: Boolean,
        masked: Boolean,
        density: Float,
        queryStart: Int,
        queryEnd: Int,
        queryGen: Int,
        outPayload: IntArray,
    ): Boolean {
        val fCoords = fieldCoords ?: return false
        val tCoords = textCoords ?: fCoords
        val tl = layout ?: return false
        if (!fCoords.isAttached || !tCoords.isAttached) return false
        // Defer measurement if `TextLayoutResult` still belongs to a prior text value.
        val layoutMatches = if (masked) tl.layoutInput.text.length == text.length else tl.layoutInput.text.text == text
        if (!layoutMatches) return false
        val invD = if (density > 0f && density.isFinite()) 1f / density else 1f
        val fieldPos = fCoords.positionInRoot()
        val fx = fieldPos.x * invD
        val fy = fieldPos.y * invD
        val fw = fCoords.size.width * invD
        val fh = fCoords.size.height * invD
        if (fw <= 0f || fh <= 0f) return false

        val textPos = tCoords.positionInRoot()
        // `textCoords` sits inside the real Compose `horizontalScroll`/`verticalScroll` container,
        // so `textPos` already reflects both alignment centering and manual/programmatic scroll.
        val tx = textPos.x * invD
        val ty = textPos.y * invD

        val len = text.length
        val lo16: Int
        val hi16: Int
        if (NvTextInputSelectionRect.isLiveQuery(queryStart, queryGen)) {
            lo16 = selection.min.coerceIn(0, len)
            hi16 = selection.max.coerceIn(0, len)
        } else {
            val a = NvTextInputSelection.utf8ByteToUtf16Offset(text, queryStart).coerceIn(0, len)
            val b = NvTextInputSelection.utf8ByteToUtf16Offset(text, queryEnd).coerceIn(0, len)
            lo16 = minOf(a, b)
            hi16 = maxOf(a, b)
        }
        val isRange = lo16 < hi16
        val rtl = len > 0 && tl.getBidiRunDirection(hi16.coerceIn(0, len - 1)) == ResolvedTextDirection.Rtl
        val c0 = tl.getCursorRect(lo16)
        var rx0 = tx + c0.left * invD
        var ry0 = ty + c0.top * invD
        var rx1 = tx + c0.right * invD
        var ry1 = ty + c0.bottom * invD

        if (isRange) {
            val l0 = tl.getLineForOffset(lo16)
            val l1 = tl.getLineForOffset(hi16)
            var minX = Float.POSITIVE_INFINITY
            var minY = Float.POSITIVE_INFINITY
            var maxX = Float.NEGATIVE_INFINITY
            var maxY = Float.NEGATIVE_INFINITY
            var charBudget = 512
            for (ln in l0..l1) {
                val ls = tl.getLineStart(ln)
                val le = tl.getLineEnd(ln)
                val a = maxOf(lo16, ls)
                val b = minOf(hi16, le)
                if (a >= b) continue // strictly half-open `[ls, le)` intersection
                if (a == ls && b == le && ln != l0 && ln != l1) {
                    minX = minOf(minX, tl.getLineLeft(ln))
                    maxX = maxOf(maxX, tl.getLineRight(ln))
                    minY = minOf(minY, tl.getLineTop(ln))
                    maxY = maxOf(maxY, tl.getLineBottom(ln))
                } else if (charBudget > 0 && (b - a) <= charBudget) {
                    charBudget -= (b - a)
                    var i = a
                    while (i < b) {
                        val box = tl.getBoundingBox(i)
                        minX = minOf(minX, box.left)
                        maxX = maxOf(maxX, box.right)
                        minY = minOf(minY, box.top)
                        maxY = maxOf(maxY, box.bottom)
                        i += if (i + 1 < b && Character.isHighSurrogate(text[i]) && Character.isLowSurrogate(text[i + 1])) 2 else 1
                    }
                } else {
                    minX = minOf(minX, tl.getLineLeft(ln))
                    maxX = maxOf(maxX, tl.getLineRight(ln))
                    minY = minOf(minY, tl.getLineTop(ln))
                    maxY = maxOf(maxY, tl.getLineBottom(ln))
                }
            }
            if (minX.isFinite()) {
                rx0 = tx + minX * invD
                ry0 = ty + minY * invD
                rx1 = tx + maxX * invD
                ry1 = ty + maxY * invD
            } else {
                val c1 = tl.getCursorRect(hi16)
                rx0 = minOf(rx0, tx + c1.left * invD)
                rx1 = maxOf(rx1, tx + c1.right * invD)
                ry0 = minOf(ry0, ty + c1.top * invD)
                ry1 = maxOf(ry1, ty + c1.bottom * invD)
            }
        }
        NvTextInputSelectionRect.finalizeAndEncode(
            rx0, ry0, rx1 - rx0, ry1 - ry0, fx, fy, fw, fh, isRange, rtl, composing, queryGen, outPayload,
        )
        return true
    }
}
