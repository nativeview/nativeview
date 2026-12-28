package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.NvFilterEffects
import io.github.nativeview.host.generated.NvFilterListView
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer
import java.nio.ByteOrder

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvBackdropFilterComposeTest {
    @get:Rule
    val rule = createComposeRule()

    private fun blurResource(sigma: Float): ByteBuffer {
        val buf = ByteBuffer.allocate((4 + 22) * 4).order(ByteOrder.LITTLE_ENDIAN)
        buf.putInt(0)
        buf.putInt(1)
        buf.putInt(4)
        buf.putInt(0)
        buf.putInt(NvRuntimeAbi.FILTER_STAGE_BLUR)
        buf.putInt(java.lang.Float.floatToRawIntBits(sigma))
        repeat(19) { buf.putInt(0) }
        buf.putInt(0)
        buf.flip()
        return buf
    }

    private fun makeScene(frameId: Long, backdropResId: Int = 77): TestScene {
        val scene = TestScene(frameId = frameId)
        scene.node(2, 1, 0f, 0f, 200f, 120f)
            .node(3, 1, 40f, 20f, 120f, 80f)
        val visual = scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        scene.set(visual, 1, NvTables.Visual.BACKGROUND, 0xFFFFFFFF.toInt())
        scene.set(visual, 2, NvTables.Visual.BACKGROUND, 0xFFDC2626.toInt())
        scene.set(visual, 3, NvTables.Visual.BACKGROUND, 0x40FFFFFF)
            .set(visual, 3, NvTables.Visual.BORDER_RADIUS, 12f)
            .set(visual, 3, NvTables.Visual.BACKDROP_FILTER, backdropResId)
        val debug = scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        scene.set(debug, 3, NvTables.DebugId.TEST_ID, "glass-panel")
        return scene
    }

    @Test
    fun capturesBackdropFilterRebuildsOnDirtyResourceAndRendersGraphicsLayer() {
        NvFilterEffects.clearCache()
        var sigma = 8f
        val lookup = NvResourceLookup { id ->
            if (id == 77) NvResource(NvFilterListView.KIND, blurResource(sigma)) else null
        }

        val state = capture(makeScene(frameId = 1L), lookup)
        val glass = state.at(0x1000003)
        assertEquals(77, glass.box.backdropFilterResId)
        assertNotNull(glass.box.backdropFilter)
        assertEquals(1, glass.box.backdropFilter!!.stageCount)
        assertEquals(8f, glass.box.backdropFilter!!.stageF(0, 0), 1e-4f)
        assertTrue(NvBackdropFilter.isActive(glass.box))
        assertTrue(NvBackdropFilter.anyInSubtree(state, state.rootChildren))

        // Rewriting resource 77 in place must rebuild clean node 3.
        sigma = 16f
        val dirtyResScene = makeScene(frameId = 2L).also {
            it.dirty = IntArray(0)
            it.dirtyResources.add(77)
        }
        capture(dirtyResScene, lookup, state)
        assertEquals(16f, state.at(0x1000003).box.backdropFilter!!.stageF(0, 0), 1e-4f)

        // Mount into live Compose NvSurface and verify GraphicsLayer + cached RenderEffect execute cleanly.
        val host = FakeRuntimeHost(makeScene(frameId = 1L)).also {
            it.resources[77] = NvResource(NvFilterListView.KIND, blurResource(sigma))
        }
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        rule.setContent {
            NvSurface(controller = controller, modifier = Modifier.size(200.dp, 120.dp))
        }
        rule.waitForIdle()
        rule.onNodeWithTag("glass-panel").assertExists()

        // Removing backdrop_filter clears the stage chain cleanly.
        val clearedScene = makeScene(frameId = 3L, backdropResId = 0).also {
            it.dirty = intArrayOf(3)
        }
        capture(clearedScene, lookup, state)
        assertNull(state.at(0x1000003).box.backdropFilter)
        assertFalse(NvBackdropFilter.isActive(state.at(0x1000003).box))
    }

    @Test
    fun backdropFilterRendersInsideScrollContainer() {
        NvFilterEffects.clearCache()
        val scene = TestScene(frameId = 1L)
        scene.node(2, 1, 0f, 0f, 200f, 120f)
            .node(3, 2, 0f, 0f, 200f, 240f)
            .node(4, 2, 20f, 20f, 120f, 60f)
        val scroll = scene.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        scene.set(scroll, 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        val visual = scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        scene.set(visual, 3, NvTables.Visual.BACKGROUND, 0xFF2563EB.toInt())
        scene.set(visual, 4, NvTables.Visual.BACKGROUND, 0x40FFFFFF)
            .set(visual, 4, NvTables.Visual.BACKDROP_FILTER, 77)
        val debug = scene.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
        scene.set(debug, 4, NvTables.DebugId.TEST_ID, "scroll-glass")

        val host = FakeRuntimeHost(scene).also {
            it.resources[77] = NvResource(NvFilterListView.KIND, blurResource(8f))
        }
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        rule.setContent {
            NvSurface(controller = controller, modifier = Modifier.size(200.dp, 120.dp))
        }
        rule.waitForIdle()
        rule.onNodeWithTag("scroll-glass").assertExists()
    }
}
