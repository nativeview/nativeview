package io.github.nativeview.modules.textinput.compose

import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvHostBridge
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvRuntimeHost
import io.github.nativeview.compose.NvSource
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvRuntimeAbi
import java.nio.ByteBuffer

/** A runtime that shows [scene] and records what the surface sends. */
internal class FakeRuntimeHost(var scene: TestScene) : NvRuntimeHost {
    private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
    val rings = ArrayList<EventRingReader>()
    var synchronous = true
    var nextFrame = 1L
    var onSend: ((EventRingReader) -> Unit)? = null

    override fun setFrameListener(listener: (SceneReader, NvResourceLookup) -> Unit) {
        this.listener = listener
    }

    override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) {}

    override fun start(source: NvSource): Int {
        synchronous = source is NvSource.App
        return 0
    }

    override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int = 0
    override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int = 0

    override fun render(): Boolean {
        scene.frameId = nextFrame++
        listener?.invoke(scene.reader(), NvResourceLookup { null })
        return true
    }

    override fun send(write: FrameHost.EventWriter): Int {
        val w = EventRingWriter(ByteBuffer.allocate(1024), 1)
        write.write(w)
        val reader = EventRingReader().attach(w.buffer().array().copyOf(w.length()))
        rings.add(reader)
        onSend?.invoke(reader)
        return 0
    }

    var next: Int? = null
    var prevent: ((EventRingReader) -> Boolean)? = null

    override fun focusTraverse(
        currentFocused: Int, direction: Int, flags: Int, outTarget: IntArray, outFlags: IntArray,
    ): Int {
        outTarget[0] = next ?: return NvRuntimeAbi.STATUS_UNSUPPORTED
        return NvRuntimeAbi.STATUS_OK
    }

    override fun sendEx(writer: FrameHost.EventWriter, outDisposition: IntArray?): Int {
        val index = rings.size
        val status = send(writer)
        outDisposition?.set(0, if (prevent?.invoke(rings[index]) == true)
            NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT else NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH)
        return status
    }

    override fun scrollBy(nodeId: Int, dxDp: Float, dyDp: Float): Int = 0
    override fun pressHit(xDp: Float, yDp: Float): Long = 0L
    override fun setProps(binMap: ByteArray, outChanged: BooleanArray?): Int = 0
    override fun drainEmittedEvents(): ByteArray? = null
    override fun snapshotState(): ByteArray? = null
    override fun restoreState(state: ByteArray): Int = 0
    override fun saveStateFile(path: String, schemaVersion: Int): Int = 0
    override fun restoreStateFile(path: String, schemaVersion: Int): Int = 0
    override fun clearStateFile(path: String): Int = 0
    override fun saveFrame0File(path: String, appBuildId: Long, envHash: Long): Int = 0
    override fun bootFrame0File(path: String, appBuildId: Long, envHash: Long): Int = 0
    override fun bootFrame0Bytes(envelope: ByteArray, appBuildId: Long, envHash: Long): Int = 0
    override fun applyHotPatch(patch: ByteArray, outChanged: BooleanArray?): Int = 0
    override fun measureSurface(minWidthDp: Float, minHeightDp: Float, maxWidthDp: Float, maxHeightDp: Float, flags: Int): SurfaceMeasure? = null
    override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int = 0
    override fun setHostCallbackBridge(bridge: NvHostBridge?): Int = 0
    override fun completeHostRequest(requestId: Long, hostStatus: Int, payload: ByteArray?): Int = 0
    override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int = 0
    override fun publishHostChannel(channelId: Int, flags: Int, payload: ByteArray?): Int = 0
    override val dispatchIsSynchronous: Boolean get() = synchronous
    override val lastError: String = ""
    override fun close() {}
}
