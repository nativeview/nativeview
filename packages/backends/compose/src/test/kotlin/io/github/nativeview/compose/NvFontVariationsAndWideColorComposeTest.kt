package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.FontSettings
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer

/** Robolectric Compose rendering test for `Typography::font_variations` and `BackgroundFill::WideSolid`. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvFontVariationsAndWideColorComposeTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun rendersVariableFontTextAndWideSolidBackgroundInNvSurface() {
        val fv = FontSettings.of(
            intArrayOf(FontSettings.TAG_WGHT, FontSettings.TAG_OPSZ),
            floatArrayOf(700f, 24f),
        )
        val p3 = BackgroundFill.wideSolid(BackgroundFill.ColorSpace.DISPLAY_P3, 0.95f, 0.1f, 0.2f, 1f)
        val s = TestScene()
            .node(2, 1, 0f, 0f, 240f, 80f)
            .node(3, 2, 12f, 16f, 200f, 36f)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s.set(vis, 2, NvTables.Visual.BACKGROUND_FILL, 101)
            .set(vis, 2, NvTables.Visual.BORDER_RADIUS, 12f)
        val typo = s.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
        s.set(typo, 2, NvTables.Typography.FONT_VARIATIONS, 102)
        val txt = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s.set(txt, 3, NvTables.Text.TEXT, "Wide P3 Variable")

        val host = FakeRuntimeHost(s)
        host.resources[101] = NvResource(BackgroundFill.KIND, ByteBuffer.wrap(p3.encode()))
        host.resources[102] = NvResource(FontSettings.VARIATIONS_KIND, ByteBuffer.wrap(fv.encode()))

        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(240.dp, 80.dp)) }

        compose.onNodeWithText("Wide P3 Variable").assertIsDisplayed()
        val boxNode = controller.scene[s.id(2)]
        val textNode = controller.scene[s.id(3)]
        assertNotNull(boxNode)
        assertNotNull(textNode)
        assertEquals(p3, boxNode!!.box.backgroundFill)
        assertEquals(fv, textNode!!.textStyle.fontVariations)
    }

    @Test
    fun cachesVariableFontFamilyAndPreservesPerRunBoldItalicAndVariationResets() {
        val fvA = FontSettings.of(intArrayOf(FontSettings.TAG_WGHT), floatArrayOf(350f))
        val fvB = FontSettings.of(intArrayOf(FontSettings.TAG_WGHT, FontSettings.TAG_OPSZ), floatArrayOf(800f, 20f))
        val settingsA = composeFontVariationSettings(fvA)
        val f1 = composeFontFamily("sans-serif", androidx.compose.ui.text.font.FontWeight.Normal, androidx.compose.ui.text.font.FontStyle.Normal, settingsA)
        val f2 = composeFontFamily("sans-serif", androidx.compose.ui.text.font.FontWeight.Normal, androidx.compose.ui.text.font.FontStyle.Normal, settingsA)
        assertTrue("identical variable FontFamily hits cache", f1 === f2)

        val runs = listOf(
            NvTextRun("Base ", 0xFF000000.toInt(), 0, 16f, 400, false, 0f, 0, false, fontVariations = fvA, fontVariationsResId = 10),
            NvTextRun("Bold ", 0xFF000000.toInt(), 0, 16f, 700, true, 0f, 0, false, fontVariations = fvA, fontVariationsResId = 10),
            NvTextRun("Heavy ", 0xFF000000.toInt(), 0, 16f, 400, false, 0f, 0, false, fontVariations = fvB, fontVariationsResId = 11),
            NvTextRun("Reset", 0xFF000000.toInt(), 0, 16f, 400, false, 0f, 0, false, fontVariations = null, fontVariationsResId = 0),
        )
        val annotated = runs.toAnnotatedString(androidx.compose.ui.unit.Density(1f), 1f, "sans-serif", fvA)
        assertEquals(4, annotated.spanStyles.size)
        val baseFam = annotated.spanStyles[0].item.fontFamily
        val boldItalicFam = annotated.spanStyles[1].item.fontFamily
        val heavyFam = annotated.spanStyles[2].item.fontFamily
        val resetFam = annotated.spanStyles[3].item.fontFamily
        assertNotNull("inline bold+italic run inside variable paragraph gets matching FontFamily (#9)", boldItalicFam)
        assertTrue("bold+italic run uses distinct FontFamily from normal run", baseFam !== boldItalicFam)
        assertTrue("override run uses distinct FontFamily from base run (#12)", baseFam !== heavyFam)
        assertTrue("explicit reset run drops variable FontFamily (#12)", resetFam !== baseFam && resetFam != null)
    }

    @Test
    fun baselineShiftDividesByActualAscentInsteadOfFontSize() {
        val paint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply {
            textSize = 20f
            typeface = io.github.nativeview.android.internal.NvTextMeasurer.typeface(400, false, null)
        }
        val ascent = -paint.ascent()
        assertTrue("ascent must be positive in Robolectric native graphics", ascent > 0f)
        val shift = 6f
        val bs = baselineShiftOf(shift, 20f, 400, false, null)
        assertNotNull(bs)
        // Compose's BaselineShiftSpan applies ceil(textPaint.ascent() * multiplier); verify exact shift!
        val appliedPx = kotlin.math.ceil(paint.ascent() * bs!!.multiplier)
        assertEquals(-shift, appliedPx, 1f)
        assertEquals(shift / ascent, bs.multiplier, 1e-4f)
    }

    @Test
    fun placeholderRunsBuildInlineContentWithoutGiantFontSize() {
        val runs = listOf(
            NvTextRun("Press ", 0xFF000000.toInt(), 0, 16f, 400, false, 0f, 0, false),
            NvTextRun("\uFFFC", 0, 0, 16f, 400, false, 0f, 0, false, placeholder = true, placeholderWidth = 64f, placeholderHeight = 24f, placeholderAlign = 0),
            NvTextRun(" now", 0xFF000000.toInt(), 0, 16f, 400, false, 0f, 0, false),
        )
        val density = androidx.compose.ui.unit.Density(1f)
        val annotated = runs.toAnnotatedString(density, 1f)
        val inlineContent = composeInlineContentForRuns(runs, density, 1f)
        assertEquals(1, inlineContent.size)
        val ph = inlineContent["${INLINE_PLACEHOLDER_PREFIX}1"]!!.placeholder
        assertEquals(64f, ph.width.value, 0.01f)
        assertEquals(24f, ph.height.value, 0.01f)
        assertTrue("annotated string carries inline content tag", annotated.getStringAnnotations(0, annotated.length).any { it.item == "${INLINE_PLACEHOLDER_PREFIX}1" })
    }

    @Test
    fun composeMeasurerReportsWrappedPlaceholderRectsAndHandlesZeroWidthPlaceholder() {
        var measurer: NvComposeTextMeasurer? = null
        compose.setContent {
            val tm = androidx.compose.ui.text.rememberTextMeasurer()
            val d = androidx.compose.ui.platform.LocalDensity.current
            measurer = NvComposeTextMeasurer(tm, d, 1f)
        }
        compose.waitForIdle()
        val m = measurer!!
        val phText = "Press \uFFFC to open command palette \uFFFC and \uFFFC end".toByteArray(Charsets.UTF_8)
        val textBuf = java.nio.ByteBuffer.allocateDirect(phText.size).apply { put(phText); flip() }
        val runSz = io.github.nativeview.host.generated.NvRuntimeAbi.SIZEOF_TEXT_RUN
        val runsBuf = java.nio.ByteBuffer.allocateDirect(runSz * 7).order(java.nio.ByteOrder.LITTLE_ENDIAN)
        fun putRun(idx: Int, off: Int, len: Int, nid: Int, fs: Float, lh: Float, unit: Int, flags: Int) {
            val b = idx * runSz
            runsBuf.putInt(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_OFF, off)
            runsBuf.putInt(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_LEN, len)
            runsBuf.putInt(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_NODE_ID, nid)
            runsBuf.putFloat(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_SIZE, fs)
            runsBuf.putFloat(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT, lh)
            runsBuf.putShort(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_WEIGHT, 400)
            runsBuf.put(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT_UNIT, unit.toByte())
            runsBuf.put(b + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_RUN_FLAGS, flags.toByte())
        }
        putRun(0, 0, 6, 1, 16f, 0f, 2, 0)
        putRun(1, 6, 3, 10, 56f, 22f, 2, 1)
        putRun(2, 9, 25, 1, 16f, 0f, 2, 0)
        putRun(3, 34, 3, 11, 48f, 20f, 2, 1)
        putRun(4, 37, 5, 1, 16f, 0f, 2, 0)
        putRun(5, 42, 3, 12, 0f, 16f, 0, 1)
        putRun(6, 45, 4, 1, 16f, 0f, 2, 0)
        val pv = io.github.nativeview.host.ParagraphView()
        pv.attach(textBuf, 0, phText.size, runsBuf, 7, null, 0, null, 0, 0, 0, 0, 0, 0, 0)
        val outSize = FloatArray(2)
        val outIds = IntArray(4)
        val outRects = FloatArray(16)
        val n = m.layoutParagraphPlaceholdersView(pv, 160f, outSize, outIds, outRects)
        pv.detach()
        assertEquals(3, n)
        assertEquals(10, outIds[0]); assertEquals(11, outIds[1]); assertEquals(12, outIds[2])
        assertEquals(56f, outRects[2], 1f); assertEquals(48f, outRects[6], 1f); assertEquals(0f, outRects[10], 1f)
        assertTrue("second placeholder wraps onto lower line", outRects[5] > outRects[1])
        assertTrue("0-width placeholder keeps positive paragraph size", outSize[0] > 40f && outSize[1] > 20f)
    }
}
