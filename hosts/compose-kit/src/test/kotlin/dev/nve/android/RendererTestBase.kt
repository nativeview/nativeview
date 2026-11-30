package dev.nve.android

import android.view.View
import android.widget.FrameLayout
import dev.nve.compose.TestScene
import dev.nve.compose.isEvent
import dev.nve.host.EventRingReader
import dev.nve.host.EventRingWriter
import dev.nve.host.FrameHost
import dev.nve.host.ImageSource
import dev.nve.host.Key64
import dev.nve.host.generated.NveAbi
import dev.nve.host.generated.NveTables
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer

/** Records what the renderer sends (validated `NVEV` v2 batches) and serves resources by id. */
internal class FakeFrameHost : FrameHost {
    val rings = ArrayList<EventRingReader>()
    val resources = HashMap<Int, ByteBuffer>()
    val resourceKinds = HashMap<Int, Key64>()
    val resourceCalls = ArrayList<Int>()
    private var kind = Key64.ZERO
    var synchronous = false
    /** Runs inside [send] after the events are recorded: a local app's frame in answer. */
    var answer: (() -> Unit)? = null

    override fun send(writer: FrameHost.EventWriter): Int {
        val ring = EventRingWriter(ByteBuffer.allocate(1024), 1)
        writer.write(ring)
        rings.add(EventRingReader().attach(ring.buffer().array().copyOf(ring.length())))
        answer?.invoke()
        return 0
    }

    override fun dispatchesSynchronously(): Boolean = synchronous

    override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = 0
    override fun pressHit(x: Float, y: Float): Long = 0L

    override fun resource(id: Int): ByteBuffer? {
        resourceCalls.add(id)
        kind = resourceKinds[id] ?: ImageSource.KIND
        return resources[id]?.duplicate()
    }

    override fun resourceKind(): Key64 = kind

    /** `(x, y)` of every scroll event sent. */
    fun scrolls(): List<Pair<Float, Float>> =
        rings.filter { it.isEvent(NveAbi.TABLE_SCROLL, NveAbi.SCROLL_EVENT_SCROLL) }
            .map { it.payloadF32(0, 0) to it.payloadF32(0, 1) }
}

/** `NveSceneRenderer` + `NveViewStyle` on real Android Views (Robolectric). */

/** Shared Robolectric fixture: one renderer on a `FrameLayout`, a recording host, and the standard scene. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
abstract class RendererTestBase {
    protected val context: android.content.Context = RuntimeEnvironment.getApplication()
    protected val root = FrameLayout(context)
    internal val renderer = NveSceneRenderer(context, root, 1f)
    internal val host = FakeFrameHost()

    /** Root(1) → column(2) → [title(3), input(4), label(5), scroll(6) → [row(7)], image(8)]. */
    protected fun scene(frameId: Long, epoch: Int = 0, axes: Int = NveTables.Values.ScrollAxes.VERTICAL): TestScene {
        val s = TestScene(frameId = frameId, epoch = epoch)
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 10f, 10f, 200f, 30f)
            .node(4, 2, 10f, 50f, 200f, 40f)
            .node(5, 2, 10f, 100f, 200f, 30f)
            .node(6, 2, 10f, 150f, 200f, 80f)
            .node(7, 6, 10f, 150f, 200f, 300f)
            .node(8, 2, 10f, 240f, 64f, 64f)
        val text = s.table(NveTables.Text.KEY, NveTables.Text.WORDS)
        s.set(text, 3, NveTables.Text.TEXT, "Title").set(text, 5, NveTables.Text.TEXT, "Label").set(text, 7, NveTables.Text.TEXT, "Row")
        val input = s.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
        s.set(input, 4, NveTables.TextInput.VALUE, "draft")
        val scroll = s.table(NveTables.Scroll.KEY, NveTables.Scroll.WORDS)
        s.set(scroll, 6, NveTables.Scroll.AXES, axes)
        val image = s.table(NveTables.Image.KEY, NveTables.Image.WORDS)
        s.set(image, 8, NveTables.Image.SRC, 9)
        return s
    }

    protected fun apply(s: TestScene) = renderer.apply(s.reader(), host)

    protected fun view(s: TestScene, index: Int): View = renderer.viewOf(s.id(index))!!


    protected fun layout(v: View, w: Int, h: Int) {
        v.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        v.layout(0, 0, w, h)
    }
}
