package io.github.nativeview.compose

import android.graphics.Bitmap
import android.graphics.Canvas as AndroidCanvas
import android.graphics.Color as AndroidColor
import android.view.View
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.FieldKind
import io.github.nativeview.host.FieldSpec
import io.github.nativeview.host.Key64
import io.github.nativeview.host.OptEncoding
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/**
 * Verifies Compose pluggable components: `@Immutable NvImmutableBytes` structural equality,
 * immutable `EMPTY` registry, `BEFORE_BORDERS` / `FOREGROUND` pixel stacking with borders & radius,
 * `dirtyOwners` / `detachedOwners` delta updates, mid-epoch registration fallback, recomposition
 * skip on equal snapshots, `NvComposeNativeViewComponent`, and zero `org.json`.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvComposeComponentTest {
    @get:Rule val compose = createComposeRule()

    private val paintKey = Key64.of("nv.test.compose_paint")
    private val fgPaintKey = Key64.of("nv.test.compose_fg_paint")
    private val nativeKey = Key64.of("nv.test.compose_native")
    private val valField = FieldSpec(0, 0, 32, FieldKind.U32, OptEncoding.REQUIRED, FieldSpec.NO_WORD, FieldSpec.NO_WORD, false)

    @Immutable
    private data class ColorSnapshot(val argb: Int, val tag: NvImmutableBytes) : NvComponentSnapshot

    private fun solidPaintComponent(
        key: Key64,
        layer: NvComposePaintLayer,
        onDraw: () -> Unit = {},
    ): NvComposePaintComponent = object : NvComposePaintComponent {
        override val tableKey: Key64 = key
        override val paintLayer: NvComposePaintLayer = layer

        override fun capture(
            scene: SceneReader,
            table: TableReader,
            nodeIndex: Int,
            resources: NvResourceLookup,
            prev: NvComponentSnapshot?,
            reusable: (Int) -> Boolean,
        ): NvComponentSnapshot {
            val r = scene.rowOf(table, nodeIndex)
            return ColorSnapshot(table.u32(r, valField), NvImmutableBytes(byteArrayOf(7)))
        }

        override fun createPainter(): NvComposeComponentPainter = object : NvComposeComponentPainter {
            override fun draw(scope: DrawScope, snapshot: NvComponentSnapshot) {
                val c = snapshot as ColorSnapshot
                onDraw()
                scope.drawRect(Color(c.argb))
            }
        }
    }

    @Test
    fun immutableBytesUsesStructuralContentEquality() {
        val a = NvImmutableBytes(byteArrayOf(1, 2, 3))
        val b = NvImmutableBytes(byteArrayOf(1, 2, 3))
        val c = NvImmutableBytes(byteArrayOf(1, 2, 4))
        assertEquals(a, b)
        assertEquals(a.hashCode(), b.hashCode())
        assertNotEquals(a, c)
    }

    @Test
    fun emptyRegistryIsImmutableAndBindIsSideEffectFree() {
        val comp = solidPaintComponent(paintKey, NvComposePaintLayer.BEFORE_BORDERS)
        assertThrows(UnsupportedOperationException::class.java) {
            NvComposeComponentRegistry.EMPTY.register(comp)
        }
        assertThrows(UnsupportedOperationException::class.java) {
            NvComposeComponentRegistry.EMPTY.registerAll(NvComposeComponentRegistry().register(comp))
        }
        val s = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 20f, 20f)
        assertFalse("EMPTY.bind returns false without mutating fields", NvComposeComponentRegistry.EMPTY.bind(s.reader()))
        assertTrue(NvComposeComponentRegistry.EMPTY.isEmpty)
        assertEquals(0, NvComposeComponentRegistry.EMPTY.size)
    }

    @Test
    fun paintLayersStackCorrectlyRelativeToBordersRadiusAndChildren() {
        val bgComp = solidPaintComponent(paintKey, NvComposePaintLayer.BEFORE_BORDERS)
        val fgComp = solidPaintComponent(fgPaintKey, NvComposePaintLayer.FOREGROUND)
        // Node 2 (0..40, 0..40): BEFORE_BORDERS RED + 4dp GREEN border + 8dp corner radius + BLUE child at (12..28).
        // Node 4 (50..90, 0..40): FOREGROUND YELLOW + 4dp GREEN border + BLUE child at (10..30).
        val s = TestScene(frameId = 1, epoch = 1)
            .node(2, 1, 0f, 0f, 40f, 40f)
            .node(3, 2, 12f, 12f, 16f, 16f)
            .node(4, 1, 50f, 0f, 40f, 40f)
            .node(5, 4, 10f, 10f, 20f, 20f)
        val visual = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s.set(visual, 1, NvTables.Visual.BACKGROUND, 0xFF000000.toInt()) // black root background
            .set(visual, 1, NvTables.Visual.OPACITY, 1f)
            .set(visual, 2, NvTables.Visual.BACKGROUND, 0xFF000000.toInt())
            .set(visual, 2, NvTables.Visual.BORDER_COLOR, 0xFF00FF00.toInt()) // green RGBA
            .set(visual, 2, NvTables.Visual.BORDER_WIDTH, 4f)
            .set(visual, 2, NvTables.Visual.BORDER_RADIUS, 8f)
            .set(visual, 2, NvTables.Visual.OPACITY, 1f)
            .set(visual, 3, NvTables.Visual.BACKGROUND, 0xFFFF0000.toInt()) // blue RGBA
            .set(visual, 3, NvTables.Visual.OPACITY, 1f)
            .set(visual, 4, NvTables.Visual.BACKGROUND, 0xFF000000.toInt())
            .set(visual, 4, NvTables.Visual.BORDER_COLOR, 0xFF00FF00.toInt()) // green RGBA
            .set(visual, 4, NvTables.Visual.BORDER_WIDTH, 4f)
            .set(visual, 4, NvTables.Visual.OPACITY, 1f)
            .set(visual, 5, NvTables.Visual.BACKGROUND, 0xFFFF0000.toInt()) // blue RGBA
            .set(visual, 5, NvTables.Visual.OPACITY, 1f)
        val pt = s.table(paintKey, 1)
        s.set(pt, 2, valField, AndroidColor.RED).primary(2, 1)
        val ft = s.table(fgPaintKey, 1)
        s.set(ft, 4, valField, AndroidColor.YELLOW).primary(4, 2)

        val registry = NvComposeComponentRegistry().register(bgComp).register(fgComp)
        val controller = NvSurfaceController(FakeRuntimeHost(s), registry)
        controller.start(NvSource.App("/libnv_app.so"))

        var rootView: View? = null
        compose.setContent {
            rootView = LocalView.current
            NvSurface(controller, Modifier.size(100.dp, 50.dp))
        }
        lateinit var bmp: Bitmap
        compose.runOnIdle {
            bmp = Bitmap.createBitmap(100, 50, Bitmap.Config.ARGB_8888)
            rootView!!.draw(AndroidCanvas(bmp))
        }
        assertEquals("rounded corner clips BEFORE_BORDERS paint to root black", AndroidColor.BLACK, bmp.getPixel(0, 0))
        assertEquals("border stroke paints over BEFORE_BORDERS", AndroidColor.GREEN, bmp.getPixel(1, 20))
        assertEquals("BEFORE_BORDERS paints inside border inset", AndroidColor.RED, bmp.getPixel(8, 20))
        assertEquals("child paints above BEFORE_BORDERS", AndroidColor.BLUE, bmp.getPixel(20, 20))
        assertEquals("FOREGROUND paints above border stroke", AndroidColor.YELLOW, bmp.getPixel(51, 20))
        assertEquals("FOREGROUND paints above child composable", AndroidColor.YELLOW, bmp.getPixel(70, 20))
    }

    @Test
    fun deltaDirtyAndDetachedOwnersAndMidEpochRebindWorkCleanly() {
        val comp = solidPaintComponent(paintKey, NvComposePaintLayer.BEFORE_BORDERS)
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()

        // Frame 1: node 2 has paint component with RED.
        val f1 = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f)
        val t1 = f1.table(paintKey, 1)
        f1.set(t1, 2, valField, AndroidColor.RED).primary(2, 0)
        NvSceneCapture.capture(f1.reader(), { null }, state, registry)
        assertEquals(AndroidColor.RED, (state.at(f1.id(2)).component as ColorSnapshot).argb)

        // Frame 2 (delta): table.dirtyOwners updates node 2 outside scene.dirtyIndices.
        val f2 = TestScene(frameId = 2, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf() }
        val t2 = f2.table(paintKey, 1)
        f2.set(t2, 2, valField, AndroidColor.CYAN).primary(2, 0)
        t2.dirtyOwners(f2.id(2))
        NvSceneCapture.capture(f2.reader(), { null }, state, registry)
        assertEquals(AndroidColor.CYAN, (state.at(f2.id(2)).component as ColorSnapshot).argb)

        // Frame 3 (delta): table.detachedOwners clears component on node 2 cleanly.
        val f3 = TestScene(frameId = 3, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf() }
        val t3 = f3.table(paintKey, 1)
        t3.detachedOwners(f3.id(2))
        NvSceneCapture.capture(f3.reader(), { null }, state, registry)
        assertEquals(-1, state.at(f3.id(2)).componentSlot)
        assertNull(state.at(f3.id(2)).component)

        // Frame 4 (mid-epoch new registration): registering fgPaintKey triggers full sync fallback.
        val fgComp = solidPaintComponent(fgPaintKey, NvComposePaintLayer.FOREGROUND)
        registry.register(fgComp)
        val f4 = TestScene(frameId = 4, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f).also { it.dirty = intArrayOf() }
        f4.table(paintKey, 1)
        val ft4 = f4.table(fgPaintKey, 1)
        f4.set(ft4, 2, valField, AndroidColor.MAGENTA).primary(2, 1)
        NvSceneCapture.capture(f4.reader(), { null }, state, registry)
        assertEquals(1, state.at(f4.id(2)).componentSlot)
        assertEquals(AndroidColor.MAGENTA, (state.at(f4.id(2)).component as ColorSnapshot).argb)
    }

    @Test
    fun equalComponentSnapshotSkipsRecomposition() {
        val comp = solidPaintComponent(paintKey, NvComposePaintLayer.BEFORE_BORDERS)
        val registry = NvComposeComponentRegistry().register(comp)

        fun buildFrame(frameId: Long, label: String, color: Int, dirty: IntArray? = null): TestScene {
            val s = TestScene(frameId = frameId, epoch = 1)
                .node(2, 1, 0f, 0f, 40f, 40f)
                .node(3, 1, 50f, 0f, 80f, 30f)
            val pt = s.table(paintKey, 1)
            s.set(pt, 2, valField, color).primary(2, 0)
            val text = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            s.set(text, 3, NvTables.Text.TEXT, label)
            if (dirty != null) s.dirty = dirty
            return s
        }

        val f1 = buildFrame(1, "v1", AndroidColor.RED)
        val host = FakeRuntimeHost(f1)
        val controller = NvSurfaceController(host, registry)
        controller.start(NvSource.App("/libnv_app.so"))

        val compositions = HashMap<Int, Int>()
        compose.setContent {
            CompositionLocalProvider(LocalNodeCompositions provides { id ->
                compositions[id] = (compositions[id] ?: 0) + 1
            }) {
                NvSurface(controller, Modifier.size(160.dp, 60.dp))
            }
        }
        compose.onNodeWithText("v1").assertIsDisplayed()
        val id2 = f1.id(2)
        val before = compositions[id2] ?: 0
        assertTrue("paint node composed initially", before >= 1)

        // Frame 2: node 2 is dirty but produces a structurally equal ColorSnapshot; node 3 text changes.
        val f2 = buildFrame(2, "v2", AndroidColor.RED, dirty = intArrayOf(2, 3))
        compose.runOnIdle {
            host.scene = f2
            host.render()
        }
        compose.onNodeWithText("v2").assertIsDisplayed()
        assertEquals("equal NvComponentSnapshot skips recomposition", before, compositions[id2])
    }

    @Test
    fun paintAndNativeViewComponentsComposeWithChildren() {
        var drawCalls = 0
        val paintComp = solidPaintComponent(paintKey, NvComposePaintLayer.BEFORE_BORDERS) { drawCalls++ }
        val nativeComp = object : NvComposeNativeViewComponent {
            override val tableKey: Key64 = nativeKey

            override fun capture(
                scene: SceneReader,
                table: TableReader,
                nodeIndex: Int,
                resources: NvResourceLookup,
                prev: NvComponentSnapshot?,
                reusable: (Int) -> Boolean,
            ): NvComponentSnapshot = ColorSnapshot(0, NvImmutableBytes(byteArrayOf(9)))

            @Composable
            override fun Content(
                node: NvNode,
                snapshot: NvComponentSnapshot,
                modifier: Modifier,
                children: @Composable () -> Unit,
            ) {
                Box(modifier) {
                    BasicText("NativeHostLabel")
                    children()
                }
            }
        }

        val s = TestScene(frameId = 1, epoch = 1)
            .node(2, 1, 0f, 0f, 100f, 100f)
            .node(3, 2, 10f, 10f, 80f, 30f)
            .node(4, 1, 0f, 120f, 100f, 60f)
            .node(5, 4, 0f, 20f, 80f, 30f)
        val pt = s.table(paintKey, 1)
        s.set(pt, 2, valField, AndroidColor.RED).primary(2, 0)
        val nt = s.table(nativeKey, 1)
        s.set(nt, 4, valField, 1).primary(4, 1)
        val text = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s.set(text, 3, NvTables.Text.TEXT, "InsidePaintBox")
            .set(text, 5, NvTables.Text.TEXT, "InsideNativeBox")

        val registry = NvComposeComponentRegistry()
            .register(paintComp)
            .register(nativeComp)
        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host, registry)
        controller.start(NvSource.App("/libnv_app.so"))

        var rootView: View? = null
        compose.setContent {
            rootView = LocalView.current
            NvSurface(controller, Modifier.size(200.dp, 200.dp))
        }
        compose.onNodeWithText("InsidePaintBox").assertIsDisplayed()
        compose.onNodeWithText("NativeHostLabel").assertIsDisplayed()
        compose.onNodeWithText("InsideNativeBox").assertIsDisplayed()
        compose.runOnIdle {
            val bmp = Bitmap.createBitmap(200, 200, Bitmap.Config.ARGB_8888)
            rootView!!.draw(AndroidCanvas(bmp))
        }
        assertTrue("paint component drew at least once", drawCalls >= 1)
    }

    @Test
    fun composeBackendSourcesContainZeroOrgJsonUsage() {
        val kotlinFiles = File("src/main/kotlin").walkTopDown().filter { it.isFile && it.extension == "kt" }.toList()
        assertFalse(kotlinFiles.isEmpty())
        for (file in kotlinFiles) assertFalse(file.path, file.readText().contains("org.json"))
    }
}
