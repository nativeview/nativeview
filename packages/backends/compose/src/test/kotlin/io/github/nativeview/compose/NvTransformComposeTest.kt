package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * `nv.transform` in the Compose renderer: the host-conformance `paint/transform` scene (rotation,
 * a scaled parent carrying its child, translate + bottom-anchored `scaleY`) plus a sheared box
 * (`scale(2, 1) rotate(90deg)`, drawn through the exact matrix), checked pixel by pixel.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvTransformComposeTest {
    @get:Rule
    val compose = createComposeRule()

    private fun abgr(r: Int, g: Int, b: Int): Int = (0xFF shl 24) or (b shl 16) or (g shl 8) or r

    private fun TestScene.transform(
        index: Int, tx: Float = 0f, ty: Float = 0f, sx: Float = 1f, sy: Float = 1f, deg: Float = 0f, ox: Float = 0.5f, oy: Float = 0.5f,
    ) {
        val t = table(NvTables.Transform.KEY, NvTables.Transform.WORDS)
        set(t, index, NvTables.Transform.TRANSLATE_X, tx).set(t, index, NvTables.Transform.TRANSLATE_Y, ty)
        set(t, index, NvTables.Transform.SCALE_X, sx).set(t, index, NvTables.Transform.SCALE_Y, sy)
        set(t, index, NvTables.Transform.ROTATE_DEG, deg)
        set(t, index, NvTables.Transform.ORIGIN_X, ox).set(t, index, NvTables.Transform.ORIGIN_Y, oy)
    }

    @Test
    fun paintsTheReferenceMatrix() {
        val s = TestScene()
            .node(2, 1, 0f, 0f, 320f, 240f)
            .node(3, 2, 40f, 40f, 80f, 40f)
            .node(4, 2, 200f, 40f, 40f, 40f)
            .node(5, 4, 220f, 60f, 10f, 10f)
            .node(6, 2, 40f, 150f, 40f, 40f)
            .node(7, 2, 260f, 150f, 40f, 20f)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(240, 240, 240))
            .set(vis, 3, NvTables.Visual.BACKGROUND, abgr(220, 38, 38))
            .set(vis, 4, NvTables.Visual.BACKGROUND, abgr(22, 163, 74))
            .set(vis, 5, NvTables.Visual.BACKGROUND, abgr(255, 255, 255))
            .set(vis, 6, NvTables.Visual.BACKGROUND, abgr(37, 99, 235))
            .set(vis, 7, NvTables.Visual.BACKGROUND, abgr(0, 0, 0))
        for (i in 2..7) s.set(vis, i, NvTables.Visual.OPACITY, 1f)
        s.transform(3, deg = 90f)
        s.transform(4, sx = 2f, sy = 2f, ox = 0f, oy = 0f)
        s.transform(6, tx = 100f, ty = 10f, sy = 0.5f, oy = 1f)
        s.transform(7, sx = 2f, sy = 1f, deg = 90f, ox = 0f, oy = 0f)
        val controller = NvSurfaceController(FakeRuntimeHost(s))
        controller.start(NvSource.App("/libnv_app.so"))
        var hostView: android.view.View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(320.dp, 240.dp))
        }
        compose.waitForIdle()
        assertNull("identity nodes carry no transform", controller.scene[s.id(2)]!!.transform)
        assertEquals(NvTransform(0f, 0f, 1f, 1f, 90f, 0.5f, 0.5f), controller.scene[s.id(3)]!!.transform)

        // `captureToImage` times out under Robolectric (robolectric#8071); draw the view instead.
        val density = hostView!!.resources.displayMetrics.density
        val bmp = android.graphics.Bitmap.createBitmap((320 * density).toInt(), (240 * density).toInt(), android.graphics.Bitmap.Config.ARGB_8888)
        compose.runOnIdle { hostView!!.draw(android.graphics.Canvas(bmp)) }
        fun px(x: Int, y: Int): Triple<Int, Int, Int> {
            val c = bmp.getPixel((x * density).toInt(), (y * density).toInt())
            return Triple(android.graphics.Color.red(c), android.graphics.Color.green(c), android.graphics.Color.blue(c))
        }
        val red = Triple(220, 38, 38); val green = Triple(22, 163, 74); val white = Triple(255, 255, 255)
        val blue = Triple(37, 99, 235); val bg = Triple(240, 240, 240); val black = Triple(0, 0, 0)
        val checks = listOf(
            Triple(80, 30, red), Triple(80, 90, red), Triple(50, 60, bg), Triple(110, 60, bg),
            Triple(270, 110, green), Triple(225, 65, green), Triple(250, 90, white),
            Triple(160, 190, blue), Triple(160, 175, bg), Triple(60, 170, bg),
            // scale(2, 1) rotate(90deg) about (260, 150): local (x, y) -> (-2y, x), so the 40 x 20
            // box paints 220..260 x 150..190 (its unsheared box, 260..300 x 150..170, stays clear).
            Triple(240, 170, black), Triple(225, 185, black), Triple(280, 160, bg),
        )
        val wrong = checks.filter { (x, y, want) -> px(x, y) != want }.map { (x, y, want) -> "($x, $y) = ${px(x, y)}, want $want" }
        assertTrue(wrong.joinToString("\n"), wrong.isEmpty())
    }
}
