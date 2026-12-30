package io.github.nativeview.android

import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import java.nio.ByteBuffer
import java.util.function.Function

/** Records what the renderer sends (validated `NV0V` v2 batches) and serves resources by id. */
class FakeFrameHost : FrameHost {
    val rings = ArrayList<EventRingReader>()
    val resources = HashMap<Int, ByteBuffer>()
    val resourceKinds = HashMap<Int, Key64>()
    val resourceCalls = ArrayList<Int>()
    /** What [readScene] reads: the scene on the screen. */
    var scene: TestScene? = null
    /** Where the runtime has every container that [scrollBy] moved. */
    val offsets = HashMap<Int, Pair<Float, Float>>()
    private var kind = Key64.ZERO
    var synchronous = false
    /** Runs inside [send] with the recorded events: a local app's frame in answer. */
    var answer: ((EventRingReader) -> Unit)? = null
    /** What [sendEx] says that the app did with a key. */
    var disposition: Int = NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH

    override fun send(writer: FrameHost.EventWriter): Int {
        val ring = EventRingWriter(ByteBuffer.allocate(1024), 1)
        writer.write(ring)
        val events = EventRingReader().attach(ring.buffer().array().copyOf(ring.length()))
        rings.add(events)
        answer?.invoke(events)
        return 0
    }

    override fun sendEx(writer: FrameHost.EventWriter, outDisposition: IntArray?): Int {
        val status = send(writer)
        if (outDisposition != null && outDisposition.isNotEmpty()) outDisposition[0] = disposition
        return status
    }

    override fun dispatchesSynchronously(): Boolean = synchronous

    override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int {
        val (x, y) = offsets[nodeId] ?: (0f to 0f)
        offsets[nodeId] = x + dx to y + dy
        return 0
    }

    override fun pressHit(x: Float, y: Float): Long = 0L

    override fun <T> readScene(read: Function<SceneReader, T>): T? = scene?.let { read.apply(it.reader()) }

    override fun resource(id: Int): ByteBuffer? {
        resourceCalls.add(id)
        kind = resourceKinds[id] ?: Key64.ZERO
        return resources[id]?.duplicate()
    }

    override fun resourceKind(): Key64 = kind

    /** `(x, y)` of every scroll event sent. */
    fun scrolls(): List<Pair<Float, Float>> =
        rings.filter { it.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SCROLL) }
            .map { it.payloadF32(0, 0) to it.payloadF32(0, 1) }
}
