package io.github.nativeview.android

import android.widget.TextView
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.RuntimeSurface
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import java.nio.ByteBuffer
import java.util.function.Function

internal class FakeSurfaceBackend : SurfaceBackend {
    var activeFrameListener: SurfaceBackend.FrameListener? = null
    var emittedConsumer: RuntimeSurface.EmittedEventConsumer? = null
    var intrinsicListener: Runnable? = null
    var activeTextMeasurer: NativeRuntime.TextMeasurer? = null
    var attachedPath: String? = null
    var attachedSymbol: String? = null
    var attachedCarryState: Boolean = false
    var pairedUri: String? = null
    var pairedToken: String? = null
    var paired: Boolean = false
    var closed: Boolean = false
    var renderCalls: Int = 0
    var lastViewport: FloatArray? = null
    var lastProps: ByteArray? = null
    var propsChangedResult: Boolean = true
    var propsStatus: Int = NvRuntimeAbi.STATUS_OK
    var nextMeasure: SurfaceMeasure? = SurfaceMeasure(120f, 44f, Float.NaN, Float.NaN)
    var measureStatus: Int = NvRuntimeAbi.STATUS_OK
    var lastMeasureArgs: FloatArray? = null
    var lastMeasureFlags: Int = 0
    var nextScene: TestScene? = null
    var sceneChanged = true
    var error: String = ""
    var inFrame: Boolean = false
    var closeDeferred: Boolean = false
    var refuseCloseOffThread: Boolean = false
    val sentRings = ArrayList<EventRingReader>()
    var onSendHook: (() -> Unit)? = null
    var rawPointerEnabled: Boolean = false
    var rawOutcomeHandler: ((EventRingReader) -> Int)? = null
    var focusTraverseCalls: Int = 0
    var lastFocusTraverseFlags: Int = 0
    var focusTraverseHandler: ((Int, Int, Int) -> Pair<Int, Int>)? = null
    val memoryPressureLevels = ArrayList<Int>()
    val reducedMotionHistory = ArrayList<Boolean>()

    override fun setReducedMotion(reduced: Boolean): Int {
        reducedMotionHistory.add(reduced)
        return NvRuntimeAbi.STATUS_OK
    }

    override fun setFrameListener(listener: SurfaceBackend.FrameListener?) {
        activeFrameListener = listener
    }

    override fun setEmittedEventConsumer(consumer: RuntimeSurface.EmittedEventConsumer?) {
        emittedConsumer = consumer
    }

    override fun attachApp(libraryPath: String?, carryState: Boolean): Int {
        attachedPath = libraryPath
        attachedSymbol = "nv_get_interface"
        attachedCarryState = carryState
        paired = false
        return NvRuntimeAbi.STATUS_OK
    }

    override fun attachAppSymbol(libraryPath: String?, symbolName: String?, carryState: Boolean): Int {
        attachedPath = libraryPath
        attachedSymbol = symbolName
        attachedCarryState = carryState
        paired = false
        return NvRuntimeAbi.STATUS_OK
    }

    override fun detachApp(): Int {
        attachedPath = null
        attachedSymbol = null
        return NvRuntimeAbi.STATUS_OK
    }

    override fun pair(uri: String?, token: String?): Int {
        pairedUri = uri
        pairedToken = token
        paired = true
        return NvRuntimeAbi.STATUS_OK
    }

    override fun unpair(): Int {
        paired = false
        return NvRuntimeAbi.STATUS_OK
    }

    override fun isPaired(): Boolean = paired

    override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int {
        lastViewport = floatArrayOf(widthDp, heightDp, density)
        return NvRuntimeAbi.STATUS_OK
    }

    override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int {
        if (inFrame) throw IllegalStateException("setTextMeasurer inside onFrame")
        activeTextMeasurer = measurer
        return NvRuntimeAbi.STATUS_OK
    }

    override fun setProps(binMap: ByteArray?, outChanged: BooleanArray?): Int {
        lastProps = binMap?.copyOf()
        if (outChanged != null && outChanged.isNotEmpty()) {
            outChanged[0] = propsStatus == NvRuntimeAbi.STATUS_OK && propsChangedResult
        }
        return propsStatus
    }

    override fun drainEmittedEvents(): ByteArray? = null

    override fun measureSurface(
        minWidthDp: Float,
        minHeightDp: Float,
        maxWidthDp: Float,
        maxHeightDp: Float,
        flags: Int,
        outMeasure: FloatArray,
    ): Int {
        lastMeasureArgs = floatArrayOf(minWidthDp, minHeightDp, maxWidthDp, maxHeightDp)
        lastMeasureFlags = flags
        if (measureStatus != NvRuntimeAbi.STATUS_OK) return measureStatus
        val m = nextMeasure ?: return NvRuntimeAbi.STATUS_UNSUPPORTED
        outMeasure[0] = m.width
        outMeasure[1] = m.height
        outMeasure[2] = m.firstBaseline
        outMeasure[3] = m.lastBaseline
        return NvRuntimeAbi.STATUS_OK
    }

    override fun measureSurface(
        minWidthDp: Float,
        minHeightDp: Float,
        maxWidthDp: Float,
        maxHeightDp: Float,
        flags: Int,
    ): SurfaceMeasure? {
        lastMeasureArgs = floatArrayOf(minWidthDp, minHeightDp, maxWidthDp, maxHeightDp)
        lastMeasureFlags = flags
        return nextMeasure
    }

    override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int {
        if (inFrame) throw IllegalStateException("setIntrinsicSizeInvalidatedListener inside onFrame")
        intrinsicListener = listener
        return NvRuntimeAbi.STATUS_OK
    }

    val hostEvents = ArrayList<Triple<Int, Int, ByteArray?>>()

    override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int {
        hostEvents.add(Triple(serviceId, eventId, payload?.copyOf()))
        return NvRuntimeAbi.STATUS_OK
    }

    override fun notifyMemoryPressure(level: Int): Int {
        memoryPressureLevels.add(level)
        return if (level in NvAbi.MEMORY_PRESSURE_MODERATE..NvAbi.MEMORY_PRESSURE_CRITICAL) {
            NvRuntimeAbi.STATUS_OK
        } else {
            NvRuntimeAbi.STATUS_INVALID_ARG
        }
    }

    override fun render(): Boolean {
        renderCalls++
        val s = nextScene ?: return false
        if (!sceneChanged && activeFrameListener?.needsFrame() != true) return false
        inFrame = true
        try {
            activeFrameListener?.onFrame(s.reader(), this)
        } finally {
            inFrame = false
            if (closeDeferred) {
                closeDeferred = false
                closed = true
            }
        }
        return true
    }

    override fun lastError(): String = error
    override fun runtimeSurface(): RuntimeSurface? = null
    override fun dispatchesSynchronously(): Boolean = !paired
    override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = NvRuntimeAbi.STATUS_OK
    override fun pressHit(x: Float, y: Float): Long = Integer.toUnsignedLong(nextScene?.hitTest(x, y) ?: 0)
    override fun <T : Any?> readScene(read: Function<SceneReader, T>): T? = if (inFrame) null else nextScene?.let { read.apply(it.reader()) }
    override fun focusTraverse(
        currentNodeId: Int,
        direction: Int,
        flags: Int,
        outTarget: IntArray,
        outFlags: IntArray,
    ): Int {
        focusTraverseCalls++
        lastFocusTraverseFlags = flags
        val res = focusTraverseHandler?.invoke(currentNodeId, direction, flags) ?: (0 to 0)
        outTarget[0] = res.first
        outFlags[0] = res.second
        return NvRuntimeAbi.STATUS_OK
    }
    override fun resource(id: Int): ByteBuffer? = null
    override fun resourceKind(): Key64 = Key64.ZERO

    override fun handlesRawPointer(): Boolean = rawPointerEnabled

    override fun send(writer: FrameHost.EventWriter): Int {
        val ring = EventRingWriter(ByteBuffer.allocate(1024), 1)
        writer.write(ring)
        sentRings.add(EventRingReader().attach(ring.buffer().array().copyOf(ring.length())))
        onSendHook?.invoke()
        return NvRuntimeAbi.STATUS_OK
    }

    override fun sendEx(writer: FrameHost.EventWriter, outDisposition: IntArray?): Int {
        val ring = EventRingWriter(ByteBuffer.allocate(1024), 1)
        writer.write(ring)
        val reader = EventRingReader().attach(ring.buffer().array().copyOf(ring.length()))
        sentRings.add(reader)
        val outcome = rawOutcomeHandler?.invoke(reader) ?: 0
        if (outDisposition != null && outDisposition.size >= 2) {
            outDisposition[0] = NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH
            outDisposition[1] = outcome
        }
        onSendHook?.invoke()
        return NvRuntimeAbi.STATUS_OK
    }

    override fun close() {
        if (refuseCloseOffThread) throw IllegalStateException("close must run on owner thread")
        if (inFrame) {
            closeDeferred = true
            return
        }
        closed = true
    }
}

internal fun findTextView(root: android.view.View, label: String): TextView? {
    if (root is TextView && root.text.toString() == label) return root
    if (root is android.view.ViewGroup) {
        for (i in 0 until root.childCount) {
            val found = findTextView(root.getChildAt(i), label)
            if (found != null) return found
        }
    }
    return null
}
