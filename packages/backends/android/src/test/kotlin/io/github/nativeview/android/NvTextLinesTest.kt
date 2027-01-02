package io.github.nativeview.android

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.text.Spanned
import android.text.style.StrikethroughSpan
import android.text.style.UnderlineSpan
import android.widget.TextView
import io.github.nativeview.host.PackedSceneBuilder.RunSpec
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables.Values.TextDecoration
import io.github.nativeview.host.generated.NvTables.Values.TextDecorationStyle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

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
        textColor: Int = 0xFF000000.toInt(), background: Int = 0,
    ) = RunSpec(text, 3, textColor, background, 20f, 0f, 0f, "", 400, 0, 0, 0, 0)
        .withDecoration(lines, style, color, thickness, offset)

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

    private fun loadSharedCases(): List<List<String>> {
        var dir: File? = File(System.getProperty("user.dir") ?: ".").canonicalFile
        while (dir != null && !File(dir, "packages/core/text/fixtures/text_lines_cases.tsv").isFile) {
            dir = dir.parentFile
        }
        val file = File(requireNotNull(dir) { "repo root not found" }, "packages/core/text/fixtures/text_lines_cases.tsv")
        return file.readLines().filter { it.isNotEmpty() && !it.startsWith("#") }.map { it.split('\t') }.also {
            assertTrue("shared fixture cases loaded", it.size >= 9)
        }
    }

    private fun xSpans(bmp: Bitmap, yRange: IntRange, pred: (Int) -> Boolean): List<IntRange> {
        val cols = BooleanArray(bmp.width) { x -> yRange.any { y -> pred(bmp.getPixel(x, y)) } }
        val out = ArrayList<IntRange>()
        var x = 0
        while (x < cols.size) {
            if (!cols[x]) { x++; continue }
            var e = x + 1
            while (e < cols.size && cols[e]) e++
            if (e - x >= 2) out += (x until e)
            x = e
        }
        return out
    }

    @Test
    fun sharedCasesBidiBgZOrderOffsetAndZeroAllocDraw() {
        val red = 0xFF0000FF.toInt() // packed 0xAABBGGRR
        val isRed = { p: Int -> Color.red(p) > 200 && Color.green(p) < 60 && Color.blue(p) < 60 && Color.alpha(p) > 200 }
        val isBlue = { p: Int -> Color.blue(p) > 200 && Color.red(p) < 60 && Color.green(p) < 60 && Color.alpha(p) > 200 }
        val isWhite = { p: Int -> Color.red(p) > 200 && Color.green(p) > 200 && Color.blue(p) > 200 && Color.alpha(p) > 200 }

        for (c in loadSharedCases()) {
            when (c[0]) {
                "bidi_single_rtl" -> {
                    val view = text(
                        run(c[1], 0, 0, null, auto, auto),
                        run(c[2], TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, red, 3f, 3f),
                        run(c[3], 0, 0, null, auto, auto),
                        width = 260f,
                    )
                    val bmp = draw(view)
                    val redRows = (0 until view.height).filter { y -> (0 until view.width).count { x -> isRed(bmp.getPixel(x, y)) } > 2 }
                    assertTrue("bidi_single_rtl has red underline rows", redRows.isNotEmpty())
                    val spans = xSpans(bmp, redRows.first()..redRows.last(), isRed)
                    assertEquals("bidi_single_rtl: 1 visual interval", c[11].toInt(), spans.size)
                    val lay = view.layout
                    val expectedLo = minOf(lay.getSecondaryHorizontal(4), lay.getSecondaryHorizontal(5)) + view.totalPaddingLeft
                    val expectedHi = maxOf(lay.getSecondaryHorizontal(4), lay.getSecondaryHorizontal(5)) + view.totalPaddingLeft
                    assertEquals("bidi_single_rtl left: got $spans vs [$expectedLo, $expectedHi]", expectedLo, spans[0].first.toFloat(), 2.5f)
                    assertEquals("bidi_single_rtl right: got $spans vs [$expectedLo, $expectedHi]", expectedHi, spans[0].last.toFloat(), 2.5f)
                }
                "bidi_split_prefix" -> {
                    val view = text(
                        run(c[2], TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, red, 3f, 3f),
                        run(c[3], 0, 0, null, auto, auto),
                        width = 260f,
                    )
                    val bmp = draw(view)
                    val redRows = (0 until view.height).filter { y -> (0 until view.width).count { x -> isRed(bmp.getPixel(x, y)) } > 2 }
                    assertTrue("bidi_split_prefix has red underline rows", redRows.isNotEmpty())
                    val spans = xSpans(bmp, redRows.first()..redRows.last(), isRed)
                    assertEquals("bidi_split_prefix: 2 disjoint visual intervals, got $spans", c[11].toInt(), spans.size)
                    assertTrue("undecorated gap over 'גב': $spans", spans[1].first - spans[0].last >= 6)
                }
                "bg_z_order" -> {
                    val view = text(
                        run("MMMM", TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, red, 4f, -6f,
                            textColor = white, background = blue),
                        width = 200f,
                    )
                    val bmp = draw(view)
                    val redRows = (0 until view.height).filter { y -> (0 until view.width).count { x -> isRed(bmp.getPixel(x, y)) } > 6 }
                    assertEquals("bg_z_order: red underline shows 4 rows", 4, redRows.size)
                    val mid = redRows[redRows.size / 2]
                    val whitePx = (0 until view.width).count { x -> isWhite(bmp.getPixel(x, mid)) }
                    val bluePx = (0 until view.height).sumOf { y -> (0 until view.width).count { x -> isBlue(bmp.getPixel(x, y)) } }
                    assertTrue("bg_z_order: blue background visible ($bluePx)", bluePx > 20)
                    assertTrue("bg_z_order: white glyphs must paint over red underline (whitePx=$whitePx)", whitePx > 4)
                }
                "double_zero_hairline" -> {
                    val view = text(run("nnnn", TextDecoration.UNDERLINE, TextDecorationStyle.DOUBLE, red, 0f, 4f))
                    val rr = rows(view, isRed)
                    assertEquals("double zero hairline at 1x has 2 rows: $rr", 2, rr.size)
                    assertTrue("double zero hairline leaves a gap: $rr", rr[1] - rr[0] >= 2)
                }
                "offset_keeps_strike_solid" -> {
                    val view = text(run("word", TextDecoration.UNDERLINE or TextDecoration.LINE_THROUGH,
                        TextDecorationStyle.SOLID, null, auto, 3f))
                    val sp = view.text as Spanned
                    assertEquals("underline uses custom path", 0, sp.getSpans(0, sp.length, UnderlineSpan::class.java).size)
                    assertEquals("line-through stays on native StrikethroughSpan", 1,
                        sp.getSpans(0, sp.length, StrikethroughSpan::class.java).size)
                }
            }
        }

        // Steady-state onDraw must not call Spanned.getSpans (which allocates a new array each call).
        val view = text(run("nnnn", TextDecoration.UNDERLINE, TextDecorationStyle.SOLID, red, 3f, 4f))
        val original = view.text as Spanned
        var getSpansCalls = 0
        val counting = object : Spanned by original {
            override fun <T : Any?> getSpans(start: Int, end: Int, type: Class<T>?): Array<T> {
                if (type?.simpleName == "Span") getSpansCalls++
                return original.getSpans(start, end, type)
            }
            override fun toString(): String = original.toString()
        }
        view.setText(counting, TextView.BufferType.SPANNABLE)
        layout(view, 240, 80)
        getSpansCalls = 0
        draw(view)
        draw(view)
        assertEquals("steady-state onDraw must not allocate via Spanned.getSpans", 0, getSpansCalls)
    }
}
