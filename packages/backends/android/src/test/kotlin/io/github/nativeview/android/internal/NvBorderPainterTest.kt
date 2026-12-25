package io.github.nativeview.android.internal

import android.graphics.Paint
import io.github.nativeview.host.BoxBorders
import io.github.nativeview.host.generated.NvTables.Values.BorderStyle
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvBorderPainterTest {
    /** Different widths can round to the same pixels, yet the corners are drawn differently. */
    @Test
    fun sidesThatOnlyStopBeingEvenRepaint() {
        val borders = BoxBorders.Resolved()
        BoxBorders.resolve(1f, 0xFF0000FF.toInt(), BorderStyle.SOLID, null, false, borders)
        val painter = NvBorderPainter()
        painter.update(borders, 1f)
        assertFalse(painter.update(borders, 1f))
        borders.widths[0] = 1.1f
        assertFalse("the premise: the sides differ now", borders.isUniformBorder)
        assertTrue(painter.update(borders, 1f))
        assertFalse(painter.update(borders, 1f))
    }

    @Test
    fun aStrokeKeepsItsDashPattern() {
        val stroke = NvBorderPainter.Stroke()
        val first = stroke.set(BorderStyle.DASHED, 2f, 2f, 0, Paint.Join.MITER).pathEffect
        assertSame(first, stroke.set(BorderStyle.DASHED, 2f, 2f, 0, Paint.Join.MITER).pathEffect)
        assertNotSame(first, stroke.set(BorderStyle.DOTTED, 2f, 2f, 0, Paint.Join.MITER).pathEffect)
    }
}
