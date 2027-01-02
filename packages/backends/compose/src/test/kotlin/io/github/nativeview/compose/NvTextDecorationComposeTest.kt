package io.github.nativeview.compose

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.view.View
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.generated.NvTables.Values.TextDecoration
import io.github.nativeview.host.generated.NvTables.Values.TextDecorationStyle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvTextDecorationComposeTest {
    @get:Rule
    val compose = createComposeRule()

    /** An underline runs under its word, also when the paragraph has the other direction. */
    @Test
    fun styledUnderlinesCoverTheWordInBothDirections() {
        val text = "underline"
        val run = NvTextRun(
            text, 0xFF000000.toInt(), 0, 16f, 400, false, 0f, TextDecoration.UNDERLINE, false,
            decorationStyle = TextDecorationStyle.DOUBLE,
        )
        val node = NvNode(
            1, NvNodeKind.TEXT, 0f, 0f, 200f, 40f, NvBox(), NvSemantics(), pressable = false, children = emptyList(),
            text = text, runs = listOf(run),
        )
        val layouts = ArrayList<TextLayoutResult>()
        lateinit var view: View
        compose.setContent {
            view = LocalView.current
            val measurer = rememberTextMeasurer()
            layouts.clear()
            for (direction in listOf(TextDirection.Ltr, TextDirection.Rtl)) {
                layouts += measurer.measure(text, TextStyle(fontSize = 16.sp, textDirection = direction), constraints = Constraints.fixedWidth(200))
            }
            Box {
                Box(Modifier.size(200.dp, 40.dp).nvStyledTextDecorations(node, layouts[0], 1f, NvDecoStrokeCache()))
                Box(Modifier.size(200.dp, 90.dp)) {
                    Box(Modifier.size(200.dp, 40.dp).nvStyledTextDecorations(node, layouts[1], 1f, NvDecoStrokeCache()))
                }
            }
        }
        compose.waitForIdle()
        val bitmap = Bitmap.createBitmap(200, 90, Bitmap.Config.ARGB_8888)
        compose.runOnIdle { view.draw(Canvas(bitmap)) }
        val inked = (0 until 200).filter { x -> (0 until 40).any { y -> Color.alpha(bitmap.getPixel(x, y)) > 100 } }
        val word = layouts[0].getLineRight(0)
        assertEquals("left to right", 0f, inked.first().toFloat(), 1.5f)
        assertEquals("right to left ends at the other side", 199f, inked.last().toFloat(), 1.5f)
        assertEquals("both have the width of the word", 2 * word, inked.size.toFloat(), 4f)
    }

    /** A blank line inside an underlined run has no letters, so it gets no line. */
    @Test
    fun aBlankLineStaysEmpty() {
        val text = "long first line\n\nend"
        val run = NvTextRun(
            text, 0xFF000000.toInt(), 0, 16f, 400, false, 0f, TextDecoration.UNDERLINE, false,
            decorationStyle = TextDecorationStyle.DOUBLE,
        )
        val node = NvNode(
            1, NvNodeKind.TEXT, 0f, 0f, 200f, 90f, NvBox(), NvSemantics(), pressable = false, children = emptyList(),
            text = text, runs = listOf(run),
        )
        lateinit var layout: TextLayoutResult
        lateinit var view: View
        compose.setContent {
            view = LocalView.current
            layout = rememberTextMeasurer().measure(text, TextStyle(fontSize = 16.sp), constraints = Constraints.fixedWidth(200))
            Box(Modifier.size(200.dp, 90.dp).nvStyledTextDecorations(node, layout, 1f, NvDecoStrokeCache()))
        }
        compose.waitForIdle()
        val bitmap = Bitmap.createBitmap(200, 90, Bitmap.Config.ARGB_8888)
        compose.runOnIdle { view.draw(Canvas(bitmap)) }
        fun inked(line: Int): Int = (layout.getLineTop(line).toInt() + 4 until layout.getLineBottom(line).toInt() + 2)
            .sumOf { y -> (0 until 200).count { x -> Color.alpha(bitmap.getPixel(x, y)) > 100 } }
        assertEquals("three lines", 3, layout.lineCount)
        assertEquals("nothing under the blank line", 0, inked(1))
        assertTrue("lines under both words", inked(0) > 0 && inked(2) > 0)
    }

    private data class RowSpec(
        val style: Int,
        val lines: Int,
        val own: NvTextLine,
        val scale: Float = 1f,
        val textColor: Int = 0xFF000000.toInt(),
        val hidden: Boolean = false,
    )

    private fun measureRows(specs: List<RowSpec>): List<Pair<Int, Map<Int, Int>>> {
        var current by mutableStateOf(specs.first())
        lateinit var layout: TextLayoutResult
        lateinit var view: View
        compose.setContent {
            view = LocalView.current
            val spec = current
            val run = NvTextRun("nnn", spec.textColor, 0, 16f, 400, false, 0f, spec.lines, spec.hidden, decorationStyle = spec.style, decorationLine = spec.own)
            val node = NvNode(
                1, NvNodeKind.TEXT, 0f, 0f, 200f, 90f, NvBox(), NvSemantics(), pressable = false, children = emptyList(),
                text = "nnn", runs = listOf(run),
            )
            layout = rememberTextMeasurer().measure("nnn", TextStyle(fontSize = (16f * spec.scale).sp), constraints = Constraints.fixedWidth(200))
            Box(Modifier.size(200.dp, 90.dp).nvStyledTextDecorations(node, layout, spec.scale, NvDecoStrokeCache()))
        }
        return specs.map { spec ->
            compose.runOnIdle { current = spec }
            compose.waitForIdle()
            val bitmap = Bitmap.createBitmap(200, 90, Bitmap.Config.ARGB_8888)
            compose.runOnIdle { view.draw(Canvas(bitmap)) }
            val baseline = Math.round(layout.getLineBaseline(0))
            baseline to (0 until 90).associate { y -> y - baseline to bitmap.getPixel(2, y) }.filterValues { Color.alpha(it) > 200 }
        }
    }

    /** Color, thickness and offset are in points, so they grow with the density and the text scale. */
    @Test
    fun aLineHasItsOwnColorThicknessAndOffset() {
        val (_, rows) = measureRows(
            listOf(RowSpec(TextDecorationStyle.SOLID, TextDecoration.UNDERLINE, NvTextLine(0xFFFF0000.toInt(), 2f, 3f), scale = 2f)),
        ).single()
        assertEquals(listOf(6, 7, 8, 9), rows.keys.toList())
        assertTrue(rows.values.all { it == Color.BLUE })
    }

    /** Zero thickness draws a 1px hairline; hidden runs and transparent decoration colors draw nothing; transparent text keeps colored line. */
    @Test
    fun hairlineTransparentAndHiddenBehavior() {
        val results = measureRows(
            listOf(
                RowSpec(TextDecorationStyle.SOLID, TextDecoration.UNDERLINE, NvTextLine(0xFFFF0000.toInt(), 0f, 3f), scale = 2f),
                RowSpec(TextDecorationStyle.SOLID, TextDecoration.UNDERLINE, NvTextLine(0xFFFF0000.toInt(), 2f, 3f), textColor = 0),
                RowSpec(TextDecorationStyle.SOLID, TextDecoration.UNDERLINE, NvTextLine(0, 2f, 3f)),
                RowSpec(TextDecorationStyle.SOLID, TextDecoration.UNDERLINE, NvTextLine(0xFFFF0000.toInt(), 2f, 3f), hidden = true),
            ),
        )
        assertEquals(1, results[0].second.size)
        assertEquals(listOf(3, 4), results[1].second.keys.toList())
        assertTrue(results[2].second.isEmpty())
        assertTrue(results[3].second.isEmpty())
    }

    /** Negative offset lies behind the glyphs while line-through lies above them. */
    @Test
    fun negativeOffsetBehindGlyphsAndLineThroughAbove() {
        var lineKind by mutableStateOf(TextDecoration.UNDERLINE)
        lateinit var layout: TextLayoutResult
        lateinit var view: View
        compose.setContent {
            view = LocalView.current
            val run = NvTextRun("MMMM", 0xFFFFFFFF.toInt(), 0, 20f, 400, false, 0f, lineKind, false,
                decorationStyle = TextDecorationStyle.SOLID, decorationLine = NvTextLine(0xFFFF0000.toInt(), 4f, -8f))
            val node = NvNode(
                1, NvNodeKind.TEXT, 0f, 0f, 200f, 90f, NvBox(), NvSemantics(), pressable = false, children = emptyList(),
                text = "MMMM", runs = listOf(run),
            )
            val style = TextStyle(fontSize = 20.sp, color = androidx.compose.ui.graphics.Color.White)
            layout = rememberTextMeasurer().measure("MMMM", style, constraints = Constraints.fixedWidth(200))
            BasicText("MMMM", Modifier.size(200.dp, 90.dp).nvStyledTextDecorations(node, layout, 1f, NvDecoStrokeCache()), style = style)
        }
        for ((line, expectCovered) in listOf(TextDecoration.UNDERLINE to true, TextDecoration.LINE_THROUGH to false)) {
            compose.runOnIdle { lineKind = line }
            compose.waitForIdle()
            val bitmap = Bitmap.createBitmap(200, 90, Bitmap.Config.ARGB_8888)
            compose.runOnIdle { view.draw(Canvas(bitmap)) }
            val blueRows = (0 until 90).filter { y ->
                (0 until 200).count { x ->
                    val p = bitmap.getPixel(x, y)
                    Color.blue(p) > 200 && Color.red(p) < 60 && Color.alpha(p) > 200
                } > 8
            }
            assertEquals("line $line shows 4 rows", 4, blueRows.size)
            val mid = blueRows[blueRows.size / 2]
            val whitePx = (0 until 200).count { x ->
                val p = bitmap.getPixel(x, mid)
                Color.red(p) > 200 && Color.green(p) > 200 && Color.blue(p) > 200 && Color.alpha(p) > 200
            }
            assertEquals("line $line whitePx=$whitePx", expectCovered, whitePx > 4)
        }
    }

    /** Without a color of its own a line has the color of its text. */
    @Test
    fun aLineWithoutAColorFollowsTheText() {
        val (_, rows) = measureRows(
            listOf(RowSpec(TextDecorationStyle.SOLID, TextDecoration.UNDERLINE, NvTextLine(null, 3f, 4f))),
        ).single()
        assertEquals(listOf(4, 5, 6), rows.keys.toList())
        assertTrue(rows.values.all { it == Color.BLACK })
    }

    /** The first of two lines stands at the offset, one point before the second; double line-through ignores offset. */
    @Test
    fun aDoubleLineStartsAtTheOffsetAndDoubleLineThroughIgnoresOffset() {
        val results = measureRows(
            listOf(
                RowSpec(TextDecorationStyle.DOUBLE, TextDecoration.UNDERLINE, NvTextLine(null, 2f, 4f)),
                RowSpec(TextDecorationStyle.DOUBLE, TextDecoration.LINE_THROUGH, NvTextLine(0xFFFF0000.toInt())),
                RowSpec(TextDecorationStyle.DOUBLE, TextDecoration.LINE_THROUGH, NvTextLine(0xFFFF0000.toInt(), underlineOffset = 5f)),
            ),
        )
        assertEquals(listOf(4, 5, 7, 8), results[0].second.keys.toList())
        assertEquals(results[1].second, results[2].second)
    }

    /** End-to-end NvLeafText: nested link keeps its own underline color inside underlined text, and dynamic updates recolor/clear lines. */
    @Test
    fun nestedLinkAndDynamicRuleUpdateThroughNvLeafText() {
        var linkLine by mutableStateOf(NvTextLine(Rgba.pack(255, 0, 0, 255), 2f, 3f))
        var linkLines by mutableStateOf(TextDecoration.UNDERLINE)
        lateinit var view: View
        compose.setContent {
            view = LocalView.current
            val outerRun = NvTextRun("read ", Rgba.pack(0, 0, 0, 255), 0, 16f, 400, false, 0f, TextDecoration.UNDERLINE, false,
                decorationStyle = TextDecorationStyle.SOLID, decorationLine = NvTextLine(Rgba.pack(0, 255, 0, 255), 2f, 3f))
            val innerRun = NvTextRun("link", Rgba.pack(0, 0, 0, 255), 0, 16f, 400, false, 0f, linkLines, false,
                decorationStyle = TextDecorationStyle.SOLID, decorationLine = linkLine)
            val node = NvNode(
                1, NvNodeKind.TEXT, 0f, 0f, 200f, 50f, NvBox(), NvSemantics(), pressable = false, children = emptyList(),
                text = "read link", runs = listOf(outerRun, innerRun),
            )
            NvLeafText(node, Modifier.size(200.dp, 50.dp), visible = true, density = LocalDensity.current, fontScale = 1f)
        }
        fun drawAndCount(pred: (Int) -> Boolean): Int {
            compose.waitForIdle()
            val bmp = Bitmap.createBitmap(200, 50, Bitmap.Config.ARGB_8888)
            compose.runOnIdle { view.draw(Canvas(bmp)) }
            var n = 0
            for (y in 0 until 50) for (x in 0 until 200) if (pred(bmp.getPixel(x, y))) n++
            return n
        }
        val isGreen = { p: Int -> Color.green(p) > 200 && Color.red(p) < 40 && Color.blue(p) < 40 && Color.alpha(p) > 200 }
        val isRed = { p: Int -> Color.red(p) > 200 && Color.green(p) < 40 && Color.blue(p) < 40 && Color.alpha(p) > 200 }
        val isBlue = { p: Int -> Color.blue(p) > 200 && Color.red(p) < 40 && Color.green(p) < 40 && Color.alpha(p) > 200 }

        assertTrue("outer green underline present", drawAndCount(isGreen) > 10)
        assertTrue("nested red underline present", drawAndCount(isRed) > 10)
        assertEquals("no blue yet", 0, drawAndCount(isBlue))

        // Hover / rule update: link underline changes from red to blue
        compose.runOnIdle { linkLine = NvTextLine(Rgba.pack(0, 0, 255, 255), 2f, 3f) }
        assertEquals("red cleared on update", 0, drawAndCount(isRed))
        assertTrue("blue appears on update", drawAndCount(isBlue) > 10)

        // Rule update: remove link underline completely
        compose.runOnIdle { linkLines = 0 }
        assertEquals("blue cleared when decoration removed", 0, drawAndCount(isBlue))
        assertTrue("outer green underline still present", drawAndCount(isGreen) > 10)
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

    /** Shared fixture cases: BiDi disjoint visual intervals, inline background z-order, double zero hairline, per-bit offset. */
    @Test
    fun sharedCasesBidiBgZOrderAndPerBitOffset() {
        val cases = loadSharedCases()
        val red = Rgba.pack(255, 0, 0, 255)
        val blue = Rgba.pack(0, 0, 255, 255)
        val black = Rgba.pack(0, 0, 0, 255)
        val white = Rgba.pack(255, 255, 255, 255)
        val isRed = { p: Int -> Color.red(p) > 200 && Color.green(p) < 60 && Color.blue(p) < 60 && Color.alpha(p) > 200 }
        val isBlue = { p: Int -> Color.blue(p) > 200 && Color.red(p) < 60 && Color.green(p) < 60 && Color.alpha(p) > 200 }
        val isWhite = { p: Int -> Color.red(p) > 200 && Color.green(p) > 200 && Color.blue(p) > 200 && Color.alpha(p) > 200 }

        var activeRuns by mutableStateOf(listOf(NvTextRun("init", black, 0, 20f, 400, false, 0f, 0, false)))
        lateinit var view: View
        var lastLayout: TextLayoutResult? = null
        compose.setContent {
            view = LocalView.current
            val node = NvNode(
                1, NvNodeKind.TEXT, 0f, 0f, 260f, 70f, NvBox(), NvSemantics(), pressable = false, children = emptyList(),
                text = activeRuns.joinToString("") { it.text }, runs = activeRuns,
            )
            lastLayout = rememberTextMeasurer().measure(
                node.runs.toAnnotatedString(LocalDensity.current, 1f),
                TextStyle(fontSize = 20.sp),
                constraints = Constraints.fixedWidth(260),
            )
            NvLeafText(node, Modifier.size(260.dp, 70.dp), visible = true, density = LocalDensity.current, fontScale = 1f)
        }
        fun render(runs: List<NvTextRun>): Bitmap {
            compose.runOnIdle { activeRuns = runs }
            compose.waitForIdle()
            val bmp = Bitmap.createBitmap(260, 70, Bitmap.Config.ARGB_8888)
            compose.runOnIdle { view.draw(Canvas(bmp)) }
            return bmp
        }

        for (c in cases) {
            when (c[0]) {
                "bidi_single_rtl" -> {
                    val bmp = render(listOf(
                        NvTextRun(c[1], black, 0, 20f, 400, false, 0f, 0, false),
                        NvTextRun(c[2], black, 0, 20f, 400, false, 0f, TextDecoration.UNDERLINE, false,
                            decorationStyle = TextDecorationStyle.SOLID, decorationLine = NvTextLine(red, 3f, 3f)),
                        NvTextRun(c[3], black, 0, 20f, 400, false, 0f, 0, false),
                    ))
                    val redRows = (0 until 70).filter { y -> (0 until 260).count { x -> isRed(bmp.getPixel(x, y)) } > 2 }
                    assertTrue("bidi_single_rtl has red rows", redRows.isNotEmpty())
                    val spans = xSpans(bmp, redRows.first()..redRows.last(), isRed)
                    assertEquals("bidi_single_rtl: 1 interval", c[11].toInt(), spans.size)
                    val box = requireNotNull(lastLayout).getBoundingBox(4)
                    assertEquals("bidi_single_rtl left: $spans vs $box", box.left, spans[0].first.toFloat(), 2.5f)
                    assertEquals("bidi_single_rtl right: $spans vs $box", box.right, spans[0].last.toFloat(), 2.5f)
                }
                "bidi_split_prefix" -> {
                    val bmp = render(listOf(
                        NvTextRun(c[2], black, 0, 20f, 400, false, 0f, TextDecoration.UNDERLINE, false,
                            decorationStyle = TextDecorationStyle.SOLID, decorationLine = NvTextLine(red, 3f, 3f)),
                        NvTextRun(c[3], black, 0, 20f, 400, false, 0f, 0, false),
                    ))
                    val redRows = (0 until 70).filter { y -> (0 until 260).count { x -> isRed(bmp.getPixel(x, y)) } > 2 }
                    assertTrue("bidi_split_prefix has red rows", redRows.isNotEmpty())
                    val spans = xSpans(bmp, redRows.first()..redRows.last(), isRed)
                    assertEquals("bidi_split_prefix: 2 disjoint intervals, got $spans", c[11].toInt(), spans.size)
                    assertTrue("undecorated gap over 'גב': $spans", spans[1].first - spans[0].last >= 6)
                }
                "bg_z_order" -> {
                    val bmp = render(listOf(
                        NvTextRun("MMMM", white, blue, 20f, 400, false, 0f, TextDecoration.UNDERLINE, false,
                            decorationStyle = TextDecorationStyle.SOLID, decorationLine = NvTextLine(red, 4f, -6f)),
                    ))
                    val redRows = (0 until 70).filter { y -> (0 until 260).count { x -> isRed(bmp.getPixel(x, y)) } > 6 }
                    assertEquals("bg_z_order: red underline shows 4 rows", 4, redRows.size)
                    val mid = redRows[redRows.size / 2]
                    val whitePx = (0 until 260).count { x -> isWhite(bmp.getPixel(x, mid)) }
                    val bluePx = (0 until 70).sumOf { y -> (0 until 260).count { x -> isBlue(bmp.getPixel(x, y)) } }
                    assertTrue("bg_z_order: blue background visible ($bluePx)", bluePx > 20)
                    assertTrue("bg_z_order: white glyphs must paint over red underline (whitePx=$whitePx)", whitePx > 4)
                }
                "double_zero_hairline" -> {
                    val bmp = render(listOf(
                        NvTextRun("nnnn", black, 0, 20f, 400, false, 0f, TextDecoration.UNDERLINE, false,
                            decorationStyle = TextDecorationStyle.DOUBLE, decorationLine = NvTextLine(red, 0f, 4f)),
                    ))
                    val redRows = (0 until 70).filter { y -> (0 until 260).count { x -> isRed(bmp.getPixel(x, y)) } > 6 }
                    assertEquals("double_zero_hairline at 1x has 2 rows: $redRows", 2, redRows.size)
                    assertTrue("double_zero_hairline leaves a gap: $redRows", redRows[1] - redRows[0] >= 2)
                }
                "offset_keeps_strike_solid" -> {
                    val run = NvTextRun("word", black, 0, 20f, 400, false, 0f,
                        TextDecoration.UNDERLINE or TextDecoration.LINE_THROUGH, false,
                        decorationStyle = TextDecorationStyle.SOLID, decorationLine = NvTextLine(underlineOffset = 3f))
                    assertEquals("underline offset claims only underline, not line-through",
                        TextDecoration.UNDERLINE, run.customLines)
                }
            }
        }
    }
}
