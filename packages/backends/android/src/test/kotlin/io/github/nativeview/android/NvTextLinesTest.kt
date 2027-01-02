package io.github.nativeview.android

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.text.Spanned
import android.text.style.UnderlineSpan
import android.widget.TextView
import io.github.nativeview.host.PackedSceneBuilder.RunSpec
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables.Values.TextDecoration
import io.github.nativeview.host.generated.NvTables.Values.TextDecorationStyle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The color, thickness and offset of lines of text, in the pixels of a `TextView` (Robolectric). */
class NvTextLinesTest : RendererTestBase() {
    private val auto = Float.NaN
    private val blue = 0xFFFF0000.toInt() // packed: alpha, blue, green, red
    private val white = 0xFFFFFFFF.toInt()
    private var frame = 0L

    private fun text(vararg runs: RunSpec, width: Float = 240f): TextView {
        val s = TestScene(frameId = ++frame, epoch = 7).node(2, 1, 0f, 0f, width, 80f).node(3, 2, 0f, 0f, 0f, 0f).inline(3)
            .paragraph(2, *runs)
        s.dirty = intArrayOf(2)
        apply(s)
        return (view(s, 2) as TextView).also { layout(it, width.toInt(), 80) }
    }

    private fun run(
        text: String, lines: Int, style: Int, color: Int?, thickness: Float, offset: Float,
        textColor: Int = 0xFF000000.toInt(),
    ) = RunSpec.simple(text, 3, textColor, 20f, 400).withDecoration(lines, style, color, thickness, offset)

    private fun draw(view: TextView): Bitmap =
        Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888).also { view.draw(Canvas(it)) }

    /** Rows with a pixel that [wanted] accepts. */
    private fun rows(view: TextView, wanted: (Int) -> Boolean): List<Int> {
        val bitmap = draw(view)
        return (0 until view.height).filter { y -> (0 until view.width).any { x -> wanted(bitmap.getPixel(x, y)) } }
    }

    private fun blueRows(view: TextView) = rows(view) { Color.blue(it) > 200 && Color.red(it) < 60 && Color.alpha(it) > 200 }

    @Test
    fun anUnderlineHasItsOwnColorThicknessAndOffset() {
        val view = text(run("nnn", TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, blue, 4f, 6f))
        val baseline = view.layout.getLineBaseline(0) + view.totalPaddingTop
        assertEquals((baseline + 6 until baseline + 10).toList(), blueRows(view))
        val spans = view.text as Spanned
        assertEquals("the system draws no second line", 0, spans.getSpans(0, spans.length, UnderlineSpan::class.java).size)
    }

    @Test
    fun negativeOffsetDrawsBehindGlyphsAndLineThroughAbove() {
        for ((line, expectCovered) in listOf(TextDecoration.UNDERLINE to true, TextDecoration.LINE_THROUGH to false)) {
            val view = text(run("MMMM", line, TextDecorationStyle.SOLID, blue, 4f, -8f, textColor = white))
            val bitmap = draw(view)
            val lineRows = (0 until view.height).filter { y ->
                (0 until view.width).count { x ->
                    val p = bitmap.getPixel(x, y)
                    Color.blue(p) > 200 && Color.red(p) < 60 && Color.alpha(p) > 200
                } > 8
            }
            assertEquals("line $line shows 4 rows", 4, lineRows.size)
            val mid = lineRows[lineRows.size / 2]
            val whitePx = (0 until view.width).count { x ->
                val p = bitmap.getPixel(x, mid)
                Color.red(p) > 200 && Color.green(p) > 200 && Color.blue(p) > 200 && Color.alpha(p) > 200
            }
            assertEquals("line $line whitePx=$whitePx", expectCovered, whitePx > 4)
        }
    }

    @Test
    fun zeroThicknessDrawsOnePixelHairline() {
        val view = text(run("nnn", TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, blue, 0f, 4f))
        assertEquals(1, blueRows(view).size)
    }

    @Test
    fun aLineWithoutAColorFollowsTheTextAndTransparentTextStillShowsColoredLine() {
        val view = text(RunSpec.simple("nnn", 3, blue, 20f, 400).withDecoration(TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, null, 3f, 8f))
        val baseline = view.layout.getLineBaseline(0) + view.totalPaddingTop
        assertEquals((baseline + 8 until baseline + 11).toList(), blueRows(view).filter { it > baseline + 2 })

        val clearText = text(run("nnn", TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, blue, 3f, 4f, textColor = 0))
        assertEquals(3, blueRows(clearText).size)

        val clearLine = text(run("nnn", TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, 0, 3f, 4f))
        assertTrue(blueRows(clearLine).isEmpty())

        val hidden = text(
            run("nnn", TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, blue, 3f, 4f)
                .withFlags(NvRuntimeAbi.TEXT_RUN_FLAG_HIDDEN)
        )
        assertTrue(blueRows(hidden).isEmpty())
    }

    @Test
    fun aDoubleLineStartsAtTheOffsetAndDoubleLineThroughIgnoresOffset() {
        val view = text(run("nnn", TextDecoration.UNDERLINE, TextDecorationStyle.DOUBLE, blue, 2f, 4f))
        val baseline = view.layout.getLineBaseline(0) + view.totalPaddingTop
        assertEquals(listOf(4, 5, 7, 8).map { baseline + it }, blueRows(view))

        val dAuto = blueRows(text(run("nnn", TextDecoration.LINE_THROUGH, TextDecorationStyle.DOUBLE, blue, auto, auto)))
        val dOff = blueRows(text(run("nnn", TextDecoration.LINE_THROUGH, TextDecorationStyle.DOUBLE, blue, auto, 5f)))
        assertEquals(dAuto, dOff)
    }

    @Test
    fun aStrikeThroughKeepsItsMiddle() {
        val thin = blueRows(text(run("nnn", TextDecoration.LINE_THROUGH, TextDecorationStyle.SOLID, blue, 1f, 9f)))
        val thick = blueRows(text(run("nnn", TextDecoration.LINE_THROUGH, TextDecorationStyle.SOLID, blue, 5f, auto)))
        assertEquals(1, thin.size)
        assertEquals(5, thick.size)
        assertEquals(thin.average(), thick.average(), 1.0)
    }

    @Test
    fun everyWrappedLineGetsARuleAndNestedLinkInsideUnderlinedTextHasItsOwn() {
        val view = text(
            RunSpec.simple("plain ", 3, 0xFF000000.toInt(), 20f, 400),
            run("nnnn nnnn nnnn", TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, blue, 2f, 3f), width = 80f,
        )
        val layout = view.layout
        assertTrue("wraps", layout.lineCount >= 2)
        val expected = (0 until layout.lineCount)
            .filter { layout.getLineEnd(it) > 6 }
            .map { layout.getLineBaseline(it) + view.totalPaddingTop }.flatMap { listOf(it + 3, it + 4) }
            .filter { it < view.height }
        assertEquals(expected, blueRows(view))

        val nested = text(
            run("read ", TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, null, auto, auto),
            run("link", TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, blue, 4f, 4f),
            run(" now", TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, null, auto, auto),
        )
        assertEquals(4, blueRows(nested).size)
    }

    @Test
    fun aChangedColorIsDrawnAndARemovedLineIsGone() {
        assertTrue(blueRows(text(run("nnn", TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, blue, 2f, 4f))).isNotEmpty())
        val green = text(run("nnn", TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, 0xFF00FF00.toInt(), 2f, 4f))
        assertTrue(blueRows(green).isEmpty())
        assertEquals(2, rows(green) { Color.green(it) > 200 && Color.red(it) < 60 && Color.alpha(it) > 200 }.size)
        val none = text(RunSpec.simple("nnn", 3, 0xFF000000.toInt(), 20f, 400))
        assertTrue(rows(none) { Color.green(it) > 200 && Color.alpha(it) > 200 }.isEmpty())
    }
}
