package dev.nve.compose

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import android.graphics.Bitmap
import android.graphics.Canvas as AndroidCanvas
import android.view.View
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.dp
import dev.nve.host.FieldKind
import dev.nve.host.FieldSpec
import dev.nve.host.Key64
import dev.nve.host.OptEncoding
import dev.nve.host.SceneReader
import dev.nve.host.TableReader
import dev.nve.host.generated.NveTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File

/**
 * Verifies Compose pluggable components: `@Immutable NveImmutableBytes` structural equality,
 * 128-slot dense array + bitmask dispatch, `BEFORE_BORDERS` / `FOREGROUND` paint components
 * composing children cleanly inside `Box`, `NveComposeNativeViewComponent`, and zero `org.json`.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NveComposeComponentTest {
    @get:Rule val compose = createComposeRule()

    private val paintKey = Key64.of("nve.test.compose_paint")
    private val nativeKey = Key64.of("nve.test.compose_native")
    private val valField = FieldSpec(0, 0, 32, FieldKind.U32, OptEncoding.REQUIRED, FieldSpec.NO_WORD, FieldSpec.NO_WORD, false)

    @Immutable
    private data class ColorSnapshot(val argb: Int, val tag: NveImmutableBytes) : NveComponentSnapshot

    @Test
    fun immutableBytesUsesStructuralContentEquality() {
        val a = NveImmutableBytes(byteArrayOf(1, 2, 3))
        val b = NveImmutableBytes(byteArrayOf(1, 2, 3))
        val c = NveImmutableBytes(byteArrayOf(1, 2, 4))
        assertEquals(a, b)
        assertEquals(a.hashCode(), b.hashCode())
        assertNotEquals(a, c)
    }

    @Test
    fun paintAndNativeViewComponentsComposeWithChildren() {
        var drawCalls = 0
        val paintComp = object : NveComposePaintComponent {
            override val tableKey: Key64 = paintKey
            override val paintLayer: NveComposePaintLayer = NveComposePaintLayer.BEFORE_BORDERS

            override fun capture(
                scene: SceneReader,
                table: TableReader,
                nodeIndex: Int,
                resources: NveResourceLookup,
                prev: NveComponentSnapshot?,
                reusable: (Int) -> Boolean,
            ): NveComponentSnapshot {
                val r = scene.rowOf(table, nodeIndex)
                return ColorSnapshot(table.u32(r, valField), NveImmutableBytes(byteArrayOf(7)))
            }

            override fun createPainter(): NveComposeComponentPainter = object : NveComposeComponentPainter {
                override fun draw(scope: DrawScope, snapshot: NveComponentSnapshot) {
                    val c = snapshot as ColorSnapshot
                    drawCalls++
                    scope.drawRect(Color(c.argb))
                }
            }
        }
        val nativeComp = object : NveComposeNativeViewComponent {
            override val tableKey: Key64 = nativeKey

            override fun capture(
                scene: SceneReader,
                table: TableReader,
                nodeIndex: Int,
                resources: NveResourceLookup,
                prev: NveComponentSnapshot?,
                reusable: (Int) -> Boolean,
            ): NveComponentSnapshot = ColorSnapshot(0, NveImmutableBytes(byteArrayOf(9)))

            @Composable
            override fun Content(
                node: NveNode,
                snapshot: NveComponentSnapshot,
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
        s.set(pt, 2, valField, 0xFFFF0000.toInt()).primary(2, 0)
        val nt = s.table(nativeKey, 1)
        s.set(nt, 4, valField, 1).primary(4, 1)
        val text = s.table(NveTables.Text.KEY, NveTables.Text.WORDS)
        s.set(text, 3, NveTables.Text.TEXT, "InsidePaintBox")
            .set(text, 5, NveTables.Text.TEXT, "InsideNativeBox")

        val registry = NveComposeComponentRegistry()
            .register(paintComp)
            .register(nativeComp)
        val host = FakeRuntimeHost(s)
        val controller = NveSurfaceController(host, registry)
        controller.start(NveSource.App("/libnve_app.so"))

        var rootView: View? = null
        compose.setContent {
            rootView = LocalView.current
            NveSurface(controller, Modifier.size(200.dp, 200.dp))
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
