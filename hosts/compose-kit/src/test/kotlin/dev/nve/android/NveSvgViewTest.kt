package dev.nve.android

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.FrameLayout
import dev.nve.compose.SvgFixture
import dev.nve.compose.TestScene
import dev.nve.host.FrameHost
import dev.nve.host.Key64
import dev.nve.host.SvgPicture
import dev.nve.host.DrawList
import dev.nve.host.generated.NveModuleTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer

/** `nve.svg` on Android Views: [NveSvgView] pixels and its `NveSceneRenderer` binding (Robolectric). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NveSvgViewTest {
    private val context: android.content.Context = RuntimeEnvironment.getApplication()

    private class Resources : FrameHost {
        val bytes = HashMap<Int, ByteBuffer>()
        val kinds = HashMap<Int, Key64>()
        val calls = ArrayList<Int>()
        private var kind = Key64.ZERO
        override fun send(writer: FrameHost.EventWriter): Int = 0
        override fun dispatchesSynchronously(): Boolean = false
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = 0
        override fun hitTest(x: Float, y: Float): Int = 0
        override fun resource(id: Int): ByteBuffer? {
            calls.add(id)
            kind = kinds[id] ?: Key64.ZERO
            return bytes[id]?.duplicate()
        }
        override fun resourceKind(): Key64 = kind
    }

    private fun sample(v: View, w: Int, h: Int): (Int, Int) -> Int {
        v.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        v.layout(0, 0, w, h)
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        v.draw(Canvas(bmp))
        return { x, y -> bmp.getPixel(x, y) }
    }

    @Test
    fun paintsTheSharedFixtureThroughAndroidGraphicsPaths() {
        val view = NveSvgView(context)
        view.setPicture(ByteBuffer.wrap(SvgFixture.picture))
        SvgFixture.check("android 100x100", pixel = sample(view, 100, 100))
        SvgFixture.check("android 200x100", offsetX = 50, pixel = sample(view, 200, 100))
        view.setTint(true, SvgFixture.packTint(10, 120, 200))
        SvgFixture.check("android tint", tintArgb = 0xFF0A78C8.toInt(), pixel = sample(view, 100, 100))
        view.setPicture(ByteBuffer.wrap(SvgFixture.picture.copyOf().also { it[28] = 77 }))
        assertEquals("a malformed picture paints nothing", 0, sample(view, 100, 100)(15, 15))
    }

    @Test
    fun rendererBindsSvgRowsTintsAndDirtyResources() {
        val root = FrameLayout(context)
        val renderer = NveSceneRenderer(context, root, 1f)
        val host = Resources()
        host.bytes[12] = ByteBuffer.wrap(SvgFixture.picture)
        host.kinds[12] = SvgPicture.KIND
        fun scene(frameId: Long, tint: Int? = null) = TestScene(frameId = frameId, epoch = 1)
            .node(2, 1, 0f, 0f, 100f, 100f)
            .also {
                val t = it.table(NveModuleTables.Svg.KEY, NveModuleTables.Svg.WORDS)
                it.set(t, 2, NveModuleTables.Svg.PICTURE, 12)
                if (tint != null) it.set(t, 2, NveModuleTables.Svg.TINT, tint)
            }
        val first = scene(1)
        renderer.apply(first.reader(), host)
        val view = renderer.viewOf(first.id(2))
        assertTrue("an nve.svg row realizes NveSvgView", view is NveSvgView)
        SvgFixture.check("renderer", pixel = sample(view!!, 100, 100))

        renderer.apply(scene(2, SvgFixture.packTint(200, 30, 90)).also { it.dirty = intArrayOf(2) }.reader(), host)
        SvgFixture.check("renderer tint", tintArgb = 0xFFC81E5A.toInt(), pixel = sample(view, 100, 100))

        val calls = host.calls.size
        host.bytes[12] = ByteBuffer.wrap(SvgFixture.picture.copyOf().also { it[28] = 77 })
        renderer.apply(scene(3).also { it.dirty = intArrayOf(); it.dirtyResources.add(12) }.reader(), host)
        assertEquals("a dirty picture is re-read once", calls + 1, host.calls.size)
        assertEquals("redefined (malformed) bytes paint nothing", 0, sample(view, 100, 100)(15, 15))

        host.bytes[12] = ByteBuffer.wrap(SvgFixture.picture)
        host.kinds[12] = DrawList.KIND
        renderer.apply(scene(4).also { it.dirty = intArrayOf(); it.dirtyResources.add(12) }.reader(), host)
        assertEquals("a foreign resource kind clears the view", 0, sample(view, 100, 100)(15, 15))
    }
}
