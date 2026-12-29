package io.github.nativeview.android

import android.view.View
import android.widget.FrameLayout
import io.github.nativeview.host.generated.NvTables
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** `NvSceneRenderer` + `NvViewStyle` on real Android Views (Robolectric). */

/** Shared Robolectric fixture: one renderer on a `FrameLayout`, a recording host, and the standard scene. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
abstract class RendererTestBase {
    protected val context: android.content.Context = RuntimeEnvironment.getApplication()
    protected val root = FrameLayout(context)
    internal val renderer = NvSceneRenderer(context, root, 1f)
    internal val host = FakeFrameHost()

    /** Root(1) → column(2) → [title(3), input(4), label(5), scroll(6) → [row(7)], box(8)]. */
    protected fun scene(frameId: Long, epoch: Int = 0, axes: Int = NvTables.Values.ScrollAxes.VERTICAL): TestScene {
        val s = TestScene(frameId = frameId, epoch = epoch)
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 10f, 10f, 200f, 30f)
            .node(4, 2, 10f, 50f, 200f, 40f)
            .node(5, 2, 10f, 100f, 200f, 30f)
            .node(6, 2, 10f, 150f, 200f, 80f)
            .node(7, 6, 10f, 150f, 200f, 300f)
            .node(8, 2, 10f, 240f, 64f, 64f)
        val text = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        s.set(text, 3, NvTables.Text.TEXT, "Title").set(text, 5, NvTables.Text.TEXT, "Label").set(text, 7, NvTables.Text.TEXT, "Row")
        val scroll = s.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS)
        s.set(scroll, 6, NvTables.Scroll.AXES, axes)
        return s
    }

    protected fun apply(s: TestScene) = renderer.apply(s.reader(), host)

    protected fun view(s: TestScene, index: Int): View = renderer.viewOf(s.id(index))!!


    protected fun layout(v: View, w: Int, h: Int) {
        v.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        v.layout(0, 0, w, h)
    }
}
