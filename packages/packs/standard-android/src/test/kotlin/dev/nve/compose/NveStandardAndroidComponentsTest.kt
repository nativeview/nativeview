package dev.nve.compose

import android.widget.FrameLayout
import dev.nve.android.NveAndroidPaintView
import dev.nve.android.NveSceneRenderer
import dev.nve.android.TestResourceHost
import dev.nve.android.TestScene
import dev.nve.modules.canvas.NveCanvasAndroidComponent
import dev.nve.modules.canvas.compose.NveCanvasComposeComponent
import dev.nve.modules.canvas.generated.NveCanvasTables
import dev.nve.modules.svg.NveSvgAndroidComponent
import dev.nve.modules.svg.compose.NveSvgComposeComponent
import dev.nve.modules.svg.generated.NveSvgTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NveStandardAndroidComponentsTest {
    @Test
    fun standardPackRegistersAndResolvesSvgAndCanvasForComposeAndAndroidViews() {
        val compose = NveStandardAndroidComponents.composeRegistry()
        val android = NveStandardAndroidComponents.androidRegistry()
        assertEquals(2, compose.size)
        assertEquals(2, android.size())

        val scene = TestScene(frameId = 1, epoch = 1)
            .node(2, 1, 0f, 0f, 40f, 40f)
            .node(3, 1, 50f, 0f, 40f, 40f)
        val svgTbl = scene.table(NveSvgTables.Svg.KEY, NveSvgTables.Svg.WORDS)
        val canvasTbl = scene.table(NveCanvasTables.Canvas.KEY, NveCanvasTables.Canvas.WORDS)
        scene.set(svgTbl, 2, NveSvgTables.Svg.PICTURE, 0).primary(2, 0)
            .set(canvasTbl, 3, NveCanvasTables.Canvas.DRAW_LIST, 0).primary(3, 1)

        // Compose registry resolves both NveSvgTables.Svg.KEY and NveCanvasTables.Canvas.KEY.
        val state = NveSceneState()
        NveSceneCapture.capture(scene.reader(), { null }, state, compose)
        val svgNode = state[scene.id(2)]!!
        val canvasNode = state[scene.id(3)]!!
        assertEquals(0, svgNode.componentSlot)
        assertEquals(1, canvasNode.componentSlot)
        assertTrue(compose.componentAtSlot(svgNode.componentSlot) is NveSvgComposeComponent)
        assertTrue(compose.componentAtSlot(canvasNode.componentSlot) is NveCanvasComposeComponent)

        // Android Views registry resolves both NveSvgTables.Svg.KEY and NveCanvasTables.Canvas.KEY.
        val context = RuntimeEnvironment.getApplication()
        val renderer = NveSceneRenderer(context, FrameLayout(context), 1f, android)
        renderer.apply(scene.reader(), TestResourceHost())
        val svgView = renderer.viewOf(scene.id(2)) as NveAndroidPaintView
        val canvasView = renderer.viewOf(scene.id(3)) as NveAndroidPaintView
        assertTrue(svgView.component() is NveSvgAndroidComponent)
        assertTrue(canvasView.component() is NveCanvasAndroidComponent)
    }
}
