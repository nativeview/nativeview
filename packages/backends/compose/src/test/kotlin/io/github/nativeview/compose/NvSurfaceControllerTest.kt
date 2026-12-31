package io.github.nativeview.compose

import io.github.nativeview.host.BinReader
import io.github.nativeview.host.BinTag
import io.github.nativeview.host.BinWriter
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.HybridRuntime
import io.github.nativeview.host.Key64
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.nio.ByteBuffer

/** JVM double of `NativeRuntimeHost`: serves [TestScene] frames and records ABI v6 calls and `NV0V` v2 batches. */
class FakeRuntimeHost(var scene: TestScene) : NvRuntimeHost {
    var startStatus = NvRuntimeAbi.STATUS_OK
    var setPropsStatus = NvRuntimeAbi.STATUS_OK
    var setPropsChanged = true
    var restoreStateStatus = NvRuntimeAbi.STATUS_OK
    var hotPatchStatus = NvRuntimeAbi.STATUS_OK
    var hotPatchChanged = true
    var throwOnClosedStructural = false
    var renderCount = 0
    val started = ArrayList<NvSource>()
    val viewports = ArrayList<List<Float>>()
    val rings = ArrayList<EventRingReader>()
    val scrolls = ArrayList<Triple<Int, Float, Float>>()
    val propsHistory = ArrayList<ByteArray>()
    val hotPatches = ArrayList<ByteArray>()
    val hostCompletions = ArrayList<Triple<Long, Int, ByteArray?>>()
    val hostPushEvents = ArrayList<Triple<Int, Int, ByteArray?>>()
    val hostChannels = ArrayList<Triple<Int, Int, ByteArray?>>()
    val memoryPressureLevels = ArrayList<Int>()
    val reducedMotionHistory = ArrayList<Boolean>()
    var stateBytes: ByteArray? = byteArrayOf(1, 2, 3)
    var savedStateFiles = HashMap<String, Pair<Int, ByteArray>>()
    var savedFrame0Files = HashMap<String, Pair<Long, Long>>()
    var bootedFrame0Bytes: ByteArray? = null
    var measuredResult: SurfaceMeasure? = SurfaceMeasure(120f, 44f, 32f, 32f)
    var lastMeasureConstraints: FloatArray? = null
    var lastMeasureFlags: Int = 0
    var intrinsicListener: Runnable? = null
    var hostBridge: NvHostBridge? = null
    var measurer: NativeRuntime.TextMeasurer? = null
    val leafMeasurers = mutableMapOf<Key64, NativeRuntime.LeafMeasurer>()
    var closed = false
    var synchronous = true
    var rawPointerEnabled = false
    var rawOutcomeHandler: ((EventRingReader) -> Int)? = null
    var keyDispositionHandler: ((EventRingReader) -> Int)? = null
    /** What the app does with an event it hears of. */
    var onSend: ((EventRingReader) -> Unit)? = null
    var emittedListenerInstalled = false
        private set
    private var listener: ((SceneReader, NvResourceLookup) -> Unit)? = null
    private var emittedListener: ((ByteArray) -> Unit)? = null
    private val pendingEmitted = ArrayDeque<ByteArray>()

    fun enqueueEmitted(write: (EventRingWriter) -> Unit) {
        val ring = EventRingWriter(ByteBuffer.allocate(4096), 1)
        write(ring)
        pendingEmitted.addLast(ring.buffer().array().copyOf(ring.length()))
    }

    fun enqueueRawEmitted(raw: ByteArray) {
        pendingEmitted.addLast(raw)
    }

    private fun flushEmitted() {
        val cb = emittedListener ?: return
        while (pendingEmitted.isNotEmpty()) {
            cb(pendingEmitted.removeFirst())
        }
    }

    override fun setFrameListener(listener: (SceneReader, NvResourceLookup) -> Unit) {
        this.listener = listener
    }

    override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) {
        this.emittedListener = listener
        this.emittedListenerInstalled = listener != null
    }

    override fun start(source: NvSource): Int {
        started.add(source)
        if (startStatus == NvRuntimeAbi.STATUS_OK) synchronous = source is NvSource.App
        return startStatus
    }

    override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int {
        viewports.add(listOf(widthDp, heightDp, density))
        return NvRuntimeAbi.STATUS_OK
    }

    override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int {
        if (closed && throwOnClosedStructural && measurer != null) {
            throw IllegalStateException("setTextMeasurer on a closed surface")
        }
        this.measurer = measurer
        return NvRuntimeAbi.STATUS_OK
    }

    override fun setLeafMeasurer(tableKey: Key64, measurer: NativeRuntime.LeafMeasurer): Int {
        leafMeasurers[tableKey] = measurer
        return NvRuntimeAbi.STATUS_OK
    }

    /** Resources served to the frame listener by id. */
    val resources = HashMap<Int, NvResource>()
    private var frames = 0L

    /** Delivers [scene] as the next frame (consecutive frame ids, so captures chain). */
    override fun render(): Boolean {
        renderCount++
        scene.frameId = ++frames
        listener?.invoke(scene.reader()) { resources[it] }
        flushEmitted()
        return true
    }

    override val handlesRawPointer: Boolean get() = rawPointerEnabled

    override fun send(write: FrameHost.EventWriter): Int {
        val ring = EventRingWriter(ByteBuffer.allocate(4096), 1)
        write.write(ring)
        rings.add(EventRingReader().attach(ring.buffer().array().copyOf(ring.length())))
        onSend?.invoke(rings.last())
        flushEmitted()
        return 0
    }

    override fun sendEx(write: FrameHost.EventWriter, outDisposition: IntArray?): Int {
        val ring = EventRingWriter(ByteBuffer.allocate(4096), 1)
        write.write(ring)
        val reader = EventRingReader().attach(ring.buffer().array().copyOf(ring.length()))
        rings.add(reader)
        val outcome = rawOutcomeHandler?.invoke(reader) ?: 0
        val keyDisp = keyDispositionHandler?.invoke(reader) ?: NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH
        if (outDisposition != null && outDisposition.isNotEmpty()) {
            outDisposition[0] = keyDisp
            if (outDisposition.size >= 2) outDisposition[1] = outcome
        }
        flushEmitted()
        return 0
    }

    override fun scrollTo(nodeId: Int, xDp: Float, yDp: Float): Int {
        scrolls.add(Triple(nodeId, xDp, yDp))
        return NvRuntimeAbi.STATUS_OK
    }

    override fun hasScrolledTo(nodeId: Int, xDp: Float, yDp: Float): Boolean =
        scrolls.lastOrNull { it.first == nodeId } == Triple(nodeId, xDp, yDp)

    override fun <T : Any> readScene(read: (SceneReader) -> T?): T? = read(scene.reader())

    override fun pressHit(xDp: Float, yDp: Float): Long = Integer.toUnsignedLong(scene.hitTest(xDp, yDp))

    override fun notifyMemoryPressure(level: Int): Int {
        memoryPressureLevels.add(level)
        return if (level in NvAbi.MEMORY_PRESSURE_MODERATE..NvAbi.MEMORY_PRESSURE_CRITICAL) {
            NvRuntimeAbi.STATUS_OK
        } else {
            NvRuntimeAbi.STATUS_INVALID_ARG
        }
    }

    override fun setReducedMotion(reduced: Boolean): Int {
        reducedMotionHistory.add(reduced)
        return NvRuntimeAbi.STATUS_OK
    }

    override fun setProps(binMap: ByteArray, outChanged: BooleanArray?): Int {
        if (setPropsStatus != NvRuntimeAbi.STATUS_OK) return setPropsStatus
        propsHistory.add(binMap.copyOf())
        if (outChanged != null && outChanged.isNotEmpty()) outChanged[0] = setPropsChanged
        flushEmitted()
        return NvRuntimeAbi.STATUS_OK
    }

    override fun drainEmittedEvents(): ByteArray? =
        if (pendingEmitted.isEmpty()) null else pendingEmitted.removeFirst()

    override fun snapshotState(): ByteArray? = stateBytes?.copyOf()

    override fun restoreState(state: ByteArray): Int {
        if (restoreStateStatus != NvRuntimeAbi.STATUS_OK) return restoreStateStatus
        stateBytes = state.copyOf()
        return NvRuntimeAbi.STATUS_OK
    }

    override fun saveStateFile(path: String, schemaVersion: Int): Int {
        savedStateFiles[path] = schemaVersion to (stateBytes?.copyOf() ?: ByteArray(0))
        return NvRuntimeAbi.STATUS_OK
    }

    override fun restoreStateFile(path: String, schemaVersion: Int): Int {
        val saved = savedStateFiles[path] ?: return NvRuntimeAbi.STATUS_NOT_FOUND
        if (saved.first != schemaVersion) return NvRuntimeAbi.STATUS_NOT_FOUND
        stateBytes = saved.second.copyOf()
        return NvRuntimeAbi.STATUS_OK
    }

    override fun clearStateFile(path: String): Int {
        savedStateFiles.remove(path)
        return NvRuntimeAbi.STATUS_OK
    }

    override fun saveFrame0File(path: String, appBuildId: Long, envHash: Long): Int {
        savedFrame0Files[path] = appBuildId to envHash
        return NvRuntimeAbi.STATUS_OK
    }

    override fun bootFrame0File(path: String, appBuildId: Long, envHash: Long): Int {
        val saved = savedFrame0Files[path] ?: return NvRuntimeAbi.STATUS_NOT_FOUND
        return if (saved == (appBuildId to envHash)) NvRuntimeAbi.STATUS_OK else NvRuntimeAbi.STATUS_NOT_FOUND
    }

    override fun bootFrame0Bytes(envelope: ByteArray, appBuildId: Long, envHash: Long): Int {
        bootedFrame0Bytes = envelope.copyOf()
        return NvRuntimeAbi.STATUS_OK
    }

    override fun applyHotPatch(patch: ByteArray, outChanged: BooleanArray?): Int {
        if (hotPatchStatus != NvRuntimeAbi.STATUS_OK) return hotPatchStatus
        hotPatches.add(patch.copyOf())
        if (outChanged != null && outChanged.isNotEmpty()) outChanged[0] = hotPatchChanged
        flushEmitted()
        return NvRuntimeAbi.STATUS_OK
    }

    override fun measureSurface(
        minWidthDp: Float,
        minHeightDp: Float,
        maxWidthDp: Float,
        maxHeightDp: Float,
        flags: Int,
    ): SurfaceMeasure? {
        lastMeasureConstraints = floatArrayOf(minWidthDp, minHeightDp, maxWidthDp, maxHeightDp)
        lastMeasureFlags = flags
        return measuredResult
    }

    override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int {
        if (closed && throwOnClosedStructural) {
            throw IllegalStateException("setIntrinsicSizeInvalidatedListener on a closed surface")
        }
        intrinsicListener = listener
        return NvRuntimeAbi.STATUS_OK
    }

    override fun setHostCallbackBridge(bridge: NvHostBridge?): Int {
        if (closed && throwOnClosedStructural) {
            throw IllegalStateException("setHostCallbackBridge on a closed surface")
        }
        hostBridge = bridge
        return NvRuntimeAbi.STATUS_OK
    }

    override fun completeHostRequest(requestId: Long, hostStatus: Int, payload: ByteArray?): Int {
        hostCompletions.add(Triple(requestId, hostStatus, payload?.copyOf()))
        return NvRuntimeAbi.STATUS_OK
    }

    override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int {
        hostPushEvents.add(Triple(serviceId, eventId, payload?.copyOf()))
        return NvRuntimeAbi.STATUS_OK
    }

    override fun publishHostChannel(channelId: Int, flags: Int, payload: ByteArray?): Int {
        hostChannels.add(Triple(channelId, flags, payload?.copyOf()))
        return NvRuntimeAbi.STATUS_OK
    }

    override val dispatchIsSynchronous: Boolean get() = synchronous

    override val lastError: String get() = "app library missing"

    override fun close() {
        closed = true
    }
}

class NvSurfaceControllerTest {
    @Test
    fun nativeLeafSizingUsesTheLatestHostTextMeasurer() {
        val host = FakeRuntimeHost(TestScene())
        val key = Key64.of(0x5044_0003L)
        var currentTextMeasurer: () -> NativeRuntime.TextMeasurer? = { null }
        val leaf = NativeRuntime.LeafMeasurer { _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _ -> true }
        val registry = NvComposeComponentRegistry().register(object : NvComposeNativeViewComponent {
            override val tableKey: Key64 = key
            override fun capture(
                scene: SceneReader,
                table: io.github.nativeview.host.TableReader,
                nodeIndex: Int,
                resources: NvResourceLookup,
                prev: NvComponentSnapshot?,
                reusable: (Int) -> Boolean,
            ): NvComponentSnapshot? = null
            override fun createLeafMeasurer(textMeasurer: () -> NativeRuntime.TextMeasurer?): NativeRuntime.LeafMeasurer {
                currentTextMeasurer = textMeasurer
                return leaf
            }
        })
        NvSurfaceController(host, registry).use { controller ->
            assertEquals(leaf, host.leafMeasurers[key])
            assertNull(currentTextMeasurer())
            val textMeasurer = NativeRuntime.TextMeasurer { _, _, _, _, _ -> Unit }
            controller.setTextMeasurer(textMeasurer)
            assertEquals(textMeasurer, currentTextMeasurer())
            controller.setTextMeasurer(null)
            assertNull(currentTextMeasurer())
        }
    }

    private fun scene() = TestScene().node(2, 1, 0f, 0f, 100f, 40f).also {
        it.set(it.table(NvTables.Text.KEY, NvTables.Text.WORDS), 2, NvTables.Text.TEXT, "Hi")
    }

    @Test
    fun startRendersTheFirstFrame() {
        val host = FakeRuntimeHost(scene())
        val c = NvSurfaceController(host)
        assertTrue(c.start(NvSource.App("/data/app/libnv_app.so")))
        assertEquals(listOf<NvSource>(NvSource.App("/data/app/libnv_app.so")), host.started)
        assertEquals("Hi", c.scene.at(0x1000002).text)
        assertNull(c.error)
    }

    @Test
    fun failedStartReportsTheRuntimeError() {
        val host = FakeRuntimeHost(scene()).apply { startStatus = NvRuntimeAbi.STATUS_NOT_FOUND }
        val c = NvSurfaceController(host)
        assertFalse(c.start(NvSource.Paired("ws://pair.example.test:9000/nativeview-wire", "t")))
        assertEquals("start failed (6): app library missing", c.error)
        assertEquals(0L, c.scene.frameId)
        assertEquals(0, c.scene.size)
        assertTrue(c.dispatchIsSynchronous, "failed pair start keeps synchronous flag unchanged")
    }

    @Test
    fun dispatchIsSynchronousDelegatesToHost() {
        val host = FakeRuntimeHost(scene())
        val c = NvSurfaceController(host)
        assertTrue(c.dispatchIsSynchronous)
        assertTrue(c.start(NvSource.Paired("ws://pair.example.test:9000/nativeview-wire")))
        assertFalse(c.dispatchIsSynchronous)
        host.synchronous = true
        assertTrue(c.dispatchIsSynchronous, "delegates live to host rather than caching locally")
    }

    @Test
    fun inputBecomesRuntimeEvents() {
        val testTable = Key64.of(0x1122334455667788L)
        val testEventA = 0
        val testEventB = 1
        val host = FakeRuntimeHost(scene())
        val c = NvSurfaceController(host)
        c.press(0x1000002, 50f, 20f)
        c.sendTableEventText(testTable, testEventA, 0x1000003, "h\u00e9")
        c.sendTableEventText(testTable, testEventB, 0x1000003, "done")
        c.focusChanged(0x1000003, true)
        c.focusChanged(0x1000003, false)
        c.scrolled(0x1000004, 0f, 30f, 100f, 300f)
        c.scrolled(0xFF000005.toInt(), 0f, 1f, 100f, 300f)
        assertEquals(1, host.rings[0].count())
        assertTrue(host.rings[0].isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS))
        assertEquals(0x1000002, host.rings[0].node(0))
        assertEquals(50f to 20f, host.rings[0].payloadF32(0, 0) to host.rings[0].payloadF32(0, 1))
        assertEquals(1, host.rings[1].count())
        assertTrue(host.rings[1].isEvent(testTable, testEventA))
        assertEquals(0x1000003, host.rings[1].node(0))
        assertEquals(3, host.rings[1].bytesLen(0), "UTF-8 byte length")
        assertEquals("h\u00e9", host.rings[1].text(0))
        assertTrue(host.rings[2].isEvent(testTable, testEventB))
        assertEquals(0x1000003, host.rings[2].node(0))
        assertEquals("done", host.rings[2].text(0))
        assertTrue(host.rings[3].isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_FOCUS))
        assertEquals(0x1000003, host.rings[3].node(0))
        assertTrue(host.rings[4].isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_BLUR))
        assertEquals(0x1000003, host.rings[4].node(0))
        assertTrue(host.rings[5].isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SCROLL))
        assertEquals(0x1000004, host.rings[5].node(0))
        assertEquals(
            listOf(0f, 30f, 100f, 300f),
            List(4) { host.rings[5].payloadF32(0, it) },
        )
        assertEquals(
            listOf(Triple(0x1000004, 0f, 30f), Triple(0xFF000005.toInt(), 0f, 1f)), host.scrolls,
            "native scroll syncs runtime offsets with exact raw u32 ids (no float truncation)",
        )
    }

    @Test
    fun viewportChangesAreDeduplicatedAndInvalidOnesIgnored() {
        val host = FakeRuntimeHost(scene())
        val c = NvSurfaceController(host)
        c.setViewport(360f, 800f, 2f)
        c.setViewport(360f, 800f, 2f)
        c.setViewport(0f, 800f, 2f)
        c.setViewport(Float.NaN, 800f, 2f)
        c.setViewport(400f, 800f, 2f)
        assertEquals(listOf(listOf(360f, 800f, 2f), listOf(400f, 800f, 2f)), host.viewports)
    }

    @Test
    fun measurerAndCloseReachTheHost() {
        val host = FakeRuntimeHost(scene())
        val c = NvSurfaceController(host)
        val m = NativeRuntime.TextMeasurer { _, _, _, _, out -> out[0] = 1f; out[1] = 1f }
        c.setTextMeasurer(m)
        assertEquals(m, host.measurer)
        c.setTextMeasurer(null)
        assertNull(host.measurer)
        c.close()
        assertTrue(host.closed)
    }

    @Test
    fun abiV6PropsEventsStateFrame0HotPatchMeasureAndHostBridge() {
        val host = FakeRuntimeHost(scene())
        val c = NvSurfaceController(host)
        val seenEvents = ArrayList<NvEmittedEvent>()
        c.onEvent = { seenEvents.add(it) }

        val replyPayload = BinWriter().apply {
            val m = beginMap(1)
            writeMapKey("count")
            writeI64(7)
            end(m)
        }.toByteArray()
        host.enqueueEmitted { it.custom(0, 123L, "onCountChange", replyPayload) }

        assertTrue(c.setProps { w ->
            val m = w.beginMap(1)
            w.writeMapKey("initialCount")
            w.writeI64(7)
            w.end(m)
        })
        assertEquals(1, host.propsHistory.size)
        val r = BinReader(host.propsHistory[0])
        assertEquals(BinTag.MAP, r.peekTag())
        val m = r.beginMap()
        assertEquals(1, m.count)
        assertEquals("initialCount", r.readMapKey())
        assertEquals(7L, r.readI64())
        r.end(m)

        assertEquals(1, seenEvents.size)
        assertTrue(seenEvents[0].isCustom)
        assertEquals("onCountChange", seenEvents[0].name)
        val evReader = seenEvents[0].payloadReader()
        val evMark = evReader.beginMap()
        assertEquals("count", evReader.readMapKey())
        assertEquals(7L, evReader.readI64())
        evReader.end(evMark)

        assertArrayEquals(byteArrayOf(1, 2, 3), c.snapshotState())
        assertTrue(c.restoreState(byteArrayOf(9, 8)))
        assertArrayEquals(byteArrayOf(9, 8), c.snapshotState())
        assertTrue(c.saveStateFile("/tmp/state.nv", 1))
        assertTrue(c.restoreState(byteArrayOf(0)))
        assertTrue(c.restoreStateFile("/tmp/state.nv", 1))
        assertArrayEquals(byteArrayOf(9, 8), c.snapshotState())
        assertTrue(c.clearStateFile("/tmp/state.nv"))
        assertFalse(c.restoreStateFile("/tmp/state.nv", 1))

        assertTrue(c.saveFrame0File("/tmp/f0.nv02", 42L, 99L))
        assertTrue(c.bootFrame0File("/tmp/f0.nv02", 42L, 99L))
        assertFalse(c.bootFrame0File("/tmp/f0.nv02", 43L, 99L))
        assertTrue(c.bootFrame0Bytes(byteArrayOf(4, 5, 6), 42L, 99L))
        assertArrayEquals(byteArrayOf(4, 5, 6), host.bootedFrame0Bytes)

        assertTrue(c.applyHotPatch("NV_HOT_PATCH\u0000\u0000\u0000".toByteArray(Charsets.US_ASCII)))
        assertEquals(1, host.hotPatches.size)

        val measured = c.measureSurface(0f, 0f, 320f, Float.POSITIVE_INFINITY, NvRuntimeAbi.MEASURE_FLAG_DRY_RUN)
        assertNotNull(measured)
        assertEquals(120f, measured!!.width)
        assertEquals(44f, measured.height)
        assertTrue(measured.hasFirstBaseline())
        assertEquals(32f, measured.firstBaseline)

        var invalidated = 0
        val listener = Runnable { invalidated++ }
        assertEquals(NvRuntimeAbi.STATUS_OK, c.setIntrinsicSizeInvalidatedListener(listener))
        host.intrinsicListener?.run()
        assertEquals(1, invalidated)

        val bridge = object : NvHostBridge {
            override fun invoke(
                serviceId: Int,
                methodId: Int,
                requestId: Long,
                request: ByteArray,
                outPayload: Array<ByteArray?>,
            ): Int = HybridRuntime.HostStatus.OK.code

            override fun publishChannel(channelId: Int, flags: Int, payload: ByteArray): Int =
                HybridRuntime.HostStatus.OK.code
        }
        assertEquals(NvRuntimeAbi.STATUS_OK, c.setHostBridge(bridge))
        assertEquals(bridge, host.hostBridge)
        assertEquals(NvRuntimeAbi.STATUS_OK, c.completeHostRequest(10L, HybridRuntime.HostStatus.OK.code, byteArrayOf(7)))
        assertEquals(NvRuntimeAbi.STATUS_OK, c.pushHostEvent(0x0010, 1, byteArrayOf(8)))
        assertEquals(NvRuntimeAbi.STATUS_OK, c.publishHostChannel(42, 1, byteArrayOf(9)))
        assertEquals(1, host.hostCompletions.size)
        assertEquals(0x0010, host.hostPushEvents.last().first)
        assertEquals(1, host.hostChannels.size)
    }

    @Test
    fun manualDrainEmittedEventsWorksWhenOnEventIsNullAndTogglesDynamically() {
        val host = FakeRuntimeHost(scene())
        val c = NvSurfaceController(host)
        assertFalse(host.emittedListenerInstalled, "no host emitted listener installed while onEvent == null")

        host.enqueueEmitted { it.custom(0, 10L, "queuedWhileManual", byteArrayOf(1, 2)) }
        c.render()
        c.setProps(ByteArray(0))
        c.press(0x1000002, 1f, 1f)

        val drained = c.drainEmittedEvents()
        assertNotNull(drained, "manual drainEmittedEvents returns batch when onEvent == null")
        val reader = EventRingReader().attach(drained!!)
        assertEquals(1, reader.count())
        assertEquals("queuedWhileManual", reader.customName(0))
        assertArrayEquals(byteArrayOf(1, 2), reader.customData(0))
        assertNull(c.drainEmittedEvents())

        // Installing onEvent wires the host listener dynamically
        val seen = ArrayList<String>()
        c.onEvent = { seen.add(it.name) }
        assertTrue(host.emittedListenerInstalled)
        host.enqueueEmitted { it.custom(0, 11L, "viaListener", null) }
        c.render()
        assertEquals(listOf("viaListener"), seen)

        // Clearing onEvent detaches the host listener again so manual drain works again
        c.onEvent = null
        assertFalse(host.emittedListenerInstalled)
        host.enqueueEmitted { it.custom(0, 12L, "manualAgain", null) }
        c.render()
        val drained2 = c.drainEmittedEvents()
        assertNotNull(drained2)
        assertEquals("manualAgain", EventRingReader().attach(drained2!!).customName(0))
    }

    @Test
    fun errorPathsUnchangedMutationsMalformedBatchesAndClosedTeardownAreSafe() {
        val host = FakeRuntimeHost(scene())
        val c = NvSurfaceController(host)
        val seen = ArrayList<NvEmittedEvent>()
        c.onEvent = { seen.add(it) }

        // Malformed NV0V batches (empty, bad magic, truncated) are silently dropped without throwing
        host.enqueueRawEmitted(ByteArray(0))
        host.enqueueRawEmitted(byteArrayOf(0x01, 0x02, 0x03, 0x04))
        host.enqueueRawEmitted(byteArrayOf(0x4E, 0x56, 0x30, 0x56, 2, 0, 1, 0, 0, 0, 0, 0, 0, 0))
        c.render()
        assertTrue(seen.isEmpty(), "malformed NV0V batches never deliver events")

        // setProps / restoreState / applyHotPatch error paths report error and skip render()
        val rendersBefore = host.renderCount
        host.setPropsStatus = NvRuntimeAbi.STATUS_INVALID_ARG
        assertFalse(c.setProps(ByteArray(0)))
        assertTrue(c.error?.startsWith("setProps failed (") == true)
        assertEquals(rendersBefore, host.renderCount)
        host.setPropsStatus = NvRuntimeAbi.STATUS_OK

        host.restoreStateStatus = NvRuntimeAbi.STATUS_IO
        assertFalse(c.restoreState(byteArrayOf(1)))
        assertTrue(c.error?.startsWith("restoreState failed (") == true)
        assertEquals(rendersBefore, host.renderCount)
        host.restoreStateStatus = NvRuntimeAbi.STATUS_OK

        host.hotPatchStatus = NvRuntimeAbi.STATUS_UNSUPPORTED
        assertFalse(c.applyHotPatch(byteArrayOf(1)))
        assertTrue(c.error?.startsWith("applyHotPatch failed (") == true)
        assertEquals(rendersBefore, host.renderCount)
        host.hotPatchStatus = NvRuntimeAbi.STATUS_OK

        // changed == false skips host.render() in setProps and applyHotPatch
        host.setPropsChanged = false
        assertTrue(c.setProps(ByteArray(0)))
        assertNull(c.error)
        assertEquals(rendersBefore, host.renderCount, "unchanged setProps skips render()")

        host.hotPatchChanged = false
        assertTrue(c.applyHotPatch(byteArrayOf(1, 2)))
        assertNull(c.error)
        assertEquals(rendersBefore, host.renderCount, "unchanged applyHotPatch skips render()")

        // changed == true triggers host.render()
        host.setPropsChanged = true
        assertTrue(c.setProps(ByteArray(0)))
        assertEquals(rendersBefore + 1, host.renderCount)
        host.hotPatchChanged = true
        assertTrue(c.applyHotPatch(byteArrayOf(1, 2)))
        assertEquals(rendersBefore + 2, host.renderCount)

        // Null-clearing teardown calls after close() are safe no-ops even when host throws on closed surfaces
        host.throwOnClosedStructural = true
        c.close()
        assertTrue(host.closed)
        assertFalse(host.emittedListenerInstalled)
        c.setTextMeasurer(null)
        assertEquals(NvRuntimeAbi.STATUS_OK, c.setHostBridge(null))
        assertEquals(NvRuntimeAbi.STATUS_OK, c.setIntrinsicSizeInvalidatedListener(null))
    }

    @Test
    fun memoryPressureForwardsToHostAndRegisteredComponents() {
        val host = FakeRuntimeHost(TestScene())
        val received = ArrayList<Int>()
        val registry = NvComposeComponentRegistry().register(object : NvComposePaintComponent {
            override val tableKey: Key64 = Key64.of(0x5044_0002L)
            override fun capture(
                scene: SceneReader,
                table: io.github.nativeview.host.TableReader,
                nodeIndex: Int,
                resources: NvResourceLookup,
                prev: NvComponentSnapshot?,
                reusable: (Int) -> Boolean,
            ): NvComponentSnapshot? = null
            override fun createPainter(): NvComposeComponentPainter =
                object : NvComposeComponentPainter {
                    override fun draw(
                        scope: androidx.compose.ui.graphics.drawscope.DrawScope,
                        snapshot: NvComponentSnapshot,
                    ) = Unit
                }
            override fun onMemoryPressure(level: Int) {
                received.add(level)
            }
        })
        val c = NvSurfaceController(host, registry)
        assertEquals(NvRuntimeAbi.STATUS_OK, c.onTrimMemory(0))
        assertTrue(host.memoryPressureLevels.isEmpty())
        assertTrue(received.isEmpty())

        assertEquals(NvRuntimeAbi.STATUS_OK, c.onTrimMemory(15))
        assertEquals(NvRuntimeAbi.STATUS_OK, c.onTrimMemory(40))
        assertEquals(NvRuntimeAbi.STATUS_OK, c.notifyMemoryPressure(NvAbi.MEMORY_PRESSURE_MODERATE))
        assertEquals(
            listOf(
                NvAbi.MEMORY_PRESSURE_CRITICAL,
                NvAbi.MEMORY_PRESSURE_BACKGROUND,
                NvAbi.MEMORY_PRESSURE_MODERATE,
            ),
            host.memoryPressureLevels,
        )
        assertEquals(host.memoryPressureLevels, received)

        c.close()
        assertEquals(NvRuntimeAbi.STATUS_INVALID_ARG, c.notifyMemoryPressure(NvAbi.MEMORY_PRESSURE_CRITICAL))
        assertEquals(3, received.size)
    }

    @Test
    fun liveFontScaleInvalidationBumpsEpochRefreshesMeasurerAndRenders() {
        val host = FakeRuntimeHost(TestScene())
        val controller = NvSurfaceController(host)
        val measurer = object : NativeRuntime.TextMeasurer {
            override fun measure(text: String, fontSize: Float, fontWeight: Int, maxWidth: Float, out: FloatArray) {
                out[0] = 10f; out[1] = 10f
            }
        }
        controller.setTextMeasurer(measurer)
        val epoch0 = controller.fontScaleEpoch
        val renders0 = host.renderCount
        assertEquals(1f, controller.fontScale, 1e-4f)

        // Verify NvTextStyle.toCompose scales fontSize monotonically with live fontScale.
        val baseDensity = androidx.compose.ui.unit.Density(density = 1f, fontScale = 1f)
        val style1x = NvTextStyle(fontSize = 16f).toCompose(baseDensity, controller.fontScale)

        controller.onFontScaleChanged(1.5f)
        assertEquals(epoch0 + 1, controller.fontScaleEpoch)
        assertEquals(1.5f, controller.fontScale, 1e-4f)
        val textScales = host.hostPushEvents
            .filter { it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_TEXT_SCALE }
            .map { ByteBuffer.wrap(it.third!!).order(java.nio.ByteOrder.LITTLE_ENDIAN).float }
        assertEquals(listOf(1.5f), textScales)
        assertTrue(host.measurer === measurer)
        assertTrue(host.renderCount > renders0)
        val style15x = NvTextStyle(fontSize = 16f).toCompose(baseDensity, controller.fontScale)
        assertTrue(
            style15x.fontSize.value > style1x.fontSize.value * 1.4f,
            "Compose resolved fontSize helper still scales when passed explicitly (was ${style1x.fontSize.value}, now ${style15x.fontSize.value})",
        )

        val renders1 = host.renderCount
        controller.onFontScaleChanged(1.5f)
        controller.onFontScaleChanged(0f)
        controller.onFontScaleChanged(Float.NaN)
        assertEquals(epoch0 + 1, controller.fontScaleEpoch)
        assertEquals(renders1, host.renderCount)
        controller.close()
    }
}
