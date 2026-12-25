package io.github.nativeview.compose

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.view.View
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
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
}
