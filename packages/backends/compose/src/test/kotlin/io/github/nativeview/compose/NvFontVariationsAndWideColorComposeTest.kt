package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.colorspace.ColorSpaces
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.FontVariations
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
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
        val fv = FontVariations.of(
            intArrayOf(FontVariations.TAG_WGHT, FontVariations.TAG_OPSZ),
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
        host.resources[102] = NvResource(FontVariations.KIND, ByteBuffer.wrap(fv.encode()))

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
}
