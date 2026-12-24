package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.colorspace.ColorSpaces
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
        assertEquals(ColorSpaces.DisplayP3, nvResolveBoxFill(boxNode!!.box)!!.colorSpace)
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
}
