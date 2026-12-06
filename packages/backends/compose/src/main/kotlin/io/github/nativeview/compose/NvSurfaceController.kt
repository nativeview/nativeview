package io.github.nativeview.compose

import android.content.ComponentCallbacks2
import android.content.res.Configuration
import android.os.Handler
import android.os.Looper
import android.view.KeyEvent
import io.github.nativeview.android.NvAndroidFrameScheduler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import io.github.nativeview.host.AndroidKeys
import androidx.compose.ui.platform.LocalDensity
import io.github.nativeview.host.BinCodecException
import io.github.nativeview.host.BinReader
import io.github.nativeview.host.BinWriter
import io.github.nativeview.host.CloseBatch
import io.github.nativeview.host.CloseKeyPress
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventSink
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.FrameScheduler
import io.github.nativeview.host.Key64
import io.github.nativeview.host.KeySend
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.OverlaySlab
import io.github.nativeview.host.RuntimeSurface
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import java.util.concurrent.Executor

/** Thin raw callback bridge for `NV_IFACE_HOST = 5` (passthrough to [NativeRuntime.HostCallbackBridge]). */
typealias NvHostBridge = NativeRuntime.HostCallbackBridge

/** One outbound event drained from an attached app via `NvComponentApi::drain_emitted_events`. */
class NvEmittedEvent(
    val tableBits: Long,
    val eventId: Int,
    val nodeId: Int,
    val timestampUs: Long,
    val flags: Int,
    val name: String,
    val payloadBytes: ByteArray,
) {
    /** `true` when this event is a named `nv.custom` event (`TABLE_CUSTOM` + `EVENT_FLAG_CUSTOM_NAMED`). */
    val isCustom: Boolean
        get() = tableBits == NvAbi.TABLE_CUSTOM.value() && (flags and NvAbi.EVENT_FLAG_CUSTOM_NAMED) != 0

    /** Opens a bounds-checked [BinReader] over [payloadBytes]. */
    fun payloadReader(): BinReader = BinReader(payloadBytes)
}

/** What a surface shows: a local app `.so` (hot-reloadable) or a paired `nv pair` server. */
sealed interface NvSource {
    /** [carryState]: a hot reload restoring the running app's state into the new module. */
    data class App(val soPath: String, val carryState: Boolean = false) : NvSource

    data class Paired(val uri: String, val token: String = "") : NvSource
}

/** The runtime behind a [NvSurfaceController]: [NativeRuntimeHost] in apps, fakes in JVM tests. */
interface NvRuntimeHost : AutoCloseable, EventSink {
    /** Receives every new frame while it is acquired (resources readable only during the call). */
    fun setFrameListener(listener: (SceneReader, NvResourceLookup) -> Unit)

    /** Receives raw `NV0V` v2 batches drained after renders, event dispatches, prop updates, and hot patches. */
    fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?)

    fun start(source: NvSource): Int

    fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int

    fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int

    /** Ticks and delivers a changed frame; `true` when one was delivered. */
    fun render(): Boolean

    /**
     * Writes events with [write] and dispatches them (rendering a changed frame); inside a frame
     * callback the batch is deferred until the frame is released.
     */
    override fun send(write: FrameHost.EventWriter): Int

    fun scrollBy(nodeId: Int, dxDp: Float, dyDp: Float): Int

    /**
     * Deepest painted raw `NodeId` at surface point ([xDp], [yDp]) (unsigned, `0`: nothing painted),
     * or [io.github.nativeview.host.FrameHost.PRESS_HIT_UNKNOWN]: the top-layer press hit.
     */
    fun pressHit(xDp: Float, yDp: Float): Long

    fun focusTraverse(
        currentFocused: Int,
        direction: Int,
        flags: Int,
        outTarget: IntArray,
        outFlags: IntArray,
    ): Int {
        if (outTarget.isNotEmpty()) outTarget[0] = 0
        if (outFlags.isNotEmpty()) outFlags[0] = 0
        return NvRuntimeAbi.STATUS_UNSUPPORTED
    }

    /**
     * Forwards embedding-host props encoded as a single `BinWriter` `NvBinValue` map. When
     * [outChanged] is non-null (length >= 1), `outChanged[0]` receives whether the app changed.
     */
    fun setProps(binMap: ByteArray, outChanged: BooleanArray? = null): Int

    /** Manually drains outbound app events as an `NV0V` v2 byte array (`null` when empty/unsupported). */
    fun drainEmittedEvents(): ByteArray?

    /** Snapshots the attached app's state (`null` on error). */
    fun snapshotState(): ByteArray?

    /** Restores a state snapshot into the attached app. */
    fun restoreState(state: ByteArray): Int

    fun saveStateFile(path: String, schemaVersion: Int): Int

    fun restoreStateFile(path: String, schemaVersion: Int): Int

    fun clearStateFile(path: String): Int

    fun saveFrame0File(path: String, appBuildId: Long = 0L, envHash: Long = 0L): Int

    fun bootFrame0File(path: String, appBuildId: Long = 0L, envHash: Long = 0L): Int

    fun bootFrame0Bytes(envelope: ByteArray, appBuildId: Long = 0L, envHash: Long = 0L): Int

    /**
     * Applies a Tier-1 binary hot patch. When [outChanged] is non-null (length >= 1),
     * `outChanged[0]` receives whether the app changed.
     */
    fun applyHotPatch(patch: ByteArray, outChanged: BooleanArray? = null): Int

    fun measureSurface(
        minWidthDp: Float,
        minHeightDp: Float,
        maxWidthDp: Float,
        maxHeightDp: Float,
        flags: Int = NvRuntimeAbi.MEASURE_FLAG_DRY_RUN,
    ): SurfaceMeasure?

    fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int

    fun setHostCallbackBridge(bridge: NvHostBridge?): Int

    fun completeHostRequest(requestId: Long, hostStatus: Int, payload: ByteArray? = null): Int

    fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray? = null): Int

    fun publishHostChannel(channelId: Int, flags: Int = 0, payload: ByteArray? = null): Int

    fun notifyMemoryPressure(level: Int): Int = NvRuntimeAbi.STATUS_OK

    /** `true` when dispatched events render synchronously (local app); `false` while paired. */
    val dispatchIsSynchronous: Boolean

    val lastError: String
}

/** [NvRuntimeHost] over `libnv_android_shell` + `libnv_runtime` ([RuntimeSurface]). */
class NativeRuntimeHost(
    surfaceId: Int,
    widthDp: Float,
    heightDp: Float,
    density: Float,
    ownerThread: Executor,
    frameScheduler: FrameScheduler? = null,
) : NvRuntimeHost {
    private val surface = RuntimeSurface(surfaceId, widthDp, heightDp, density, ownerThread, frameScheduler)

    override fun setFrameListener(listener: (SceneReader, NvResourceLookup) -> Unit) {
        surface.setFrameConsumer { scene, sf ->
            listener(scene) { id ->
                sf.resource(id)?.let { NvResource(sf.resourceKind(), it) }
            }
        }
    }

    override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) {
        surface.setEmittedEventConsumer(listener?.let { cb -> RuntimeSurface.EmittedEventConsumer { cb(it) } })
    }

    override fun start(source: NvSource): Int = when (source) {
        is NvSource.App -> surface.attachApp(source.soPath, source.carryState)
        is NvSource.Paired -> surface.pair(source.uri, source.token)
    }

    override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int =
        surface.setViewport(widthDp, heightDp, density)

    override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int = surface.setTextMeasurer(measurer)

    override fun render(): Boolean = surface.render()

    override fun send(write: FrameHost.EventWriter): Int = surface.send(write)

    override fun scrollBy(nodeId: Int, dxDp: Float, dyDp: Float): Int = surface.scrollBy(nodeId, dxDp, dyDp)

    override fun pressHit(xDp: Float, yDp: Float): Long = surface.pressHit(xDp, yDp)

    override fun focusTraverse(
        currentFocused: Int,
        direction: Int,
        flags: Int,
        outTarget: IntArray,
        outFlags: IntArray,
    ): Int = surface.focusTraverse(currentFocused, direction, flags, outTarget, outFlags)

    override fun setProps(binMap: ByteArray, outChanged: BooleanArray?): Int = surface.setProps(binMap, outChanged)

    override fun drainEmittedEvents(): ByteArray? = surface.drainEmittedEvents()

    override fun snapshotState(): ByteArray? = surface.snapshotState()

    override fun restoreState(state: ByteArray): Int = surface.restoreState(state)

    override fun saveStateFile(path: String, schemaVersion: Int): Int = surface.saveStateFile(path, schemaVersion)

    override fun restoreStateFile(path: String, schemaVersion: Int): Int =
        surface.restoreStateFile(path, schemaVersion)

    override fun clearStateFile(path: String): Int = surface.clearStateFile(path)

    override fun saveFrame0File(path: String, appBuildId: Long, envHash: Long): Int =
        surface.saveFrame0File(path, appBuildId, envHash)

    override fun bootFrame0File(path: String, appBuildId: Long, envHash: Long): Int =
        surface.bootFrame0File(path, appBuildId, envHash)

    override fun bootFrame0Bytes(envelope: ByteArray, appBuildId: Long, envHash: Long): Int =
        surface.bootFrame0Bytes(envelope, appBuildId, envHash)

    override fun applyHotPatch(patch: ByteArray, outChanged: BooleanArray?): Int = surface.applyHotPatch(patch, outChanged)

    override fun measureSurface(
        minWidthDp: Float,
        minHeightDp: Float,
        maxWidthDp: Float,
        maxHeightDp: Float,
        flags: Int,
    ): SurfaceMeasure? = surface.measureSurface(minWidthDp, minHeightDp, maxWidthDp, maxHeightDp, flags)

    override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int =
        surface.setIntrinsicSizeInvalidatedListener(listener)

    override fun setHostCallbackBridge(bridge: NvHostBridge?): Int = surface.setHostCallbackBridge(bridge)

    override fun completeHostRequest(requestId: Long, hostStatus: Int, payload: ByteArray?): Int =
        surface.hostIngress().completeHostRequest(requestId, hostStatus, payload)

    override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int =
        surface.hostIngress().pushHostEvent(serviceId, eventId, payload)

    override fun publishHostChannel(channelId: Int, flags: Int, payload: ByteArray?): Int =
        surface.hostIngress().publishHostChannel(channelId, flags, payload)

    override fun notifyMemoryPressure(level: Int): Int = surface.notifyMemoryPressure(level)

    override val dispatchIsSynchronous: Boolean get() = surface.dispatchesSynchronously()

    override val lastError: String get() = surface.lastError()

    override fun close() = surface.close()

    companion object {
        init {
            System.loadLibrary("nv_android_shell")
        }
    }
}

/**
 * Remembers and manages a [NvSurfaceController] bound to [source], closing its native runtime
 * surface automatically when leaving composition.
 */
@Composable
fun rememberNvSurfaceController(
    source: NvSource,
    surfaceId: Int = 1,
    hostFactory: ((surfaceId: Int, widthDp: Float, heightDp: Float, density: Float, ownerThread: Executor) -> NvRuntimeHost)? = null,
    components: NvComposeComponentRegistry = NvComposeComponentRegistry.EMPTY,
): NvSurfaceController {
    val context = LocalContext.current
    val density = LocalDensity.current.density.let { if (it > 0f) it else 1f }
    val controller = remember(surfaceId, components, hostFactory) {
        val metrics = context.resources.displayMetrics
        val wDp = if (metrics.widthPixels > 0) metrics.widthPixels / density else 412f
        val hDp = if (metrics.heightPixels > 0) metrics.heightPixels / density else 915f
        val main = Handler(Looper.getMainLooper())
        val executor = Executor { main.post(it) }
        val host = hostFactory?.invoke(surfaceId, wDp, hDp, density, executor)
            ?: NativeRuntimeHost(surfaceId, wDp, hDp, density, executor, NvAndroidFrameScheduler(main))
        NvSurfaceController(host, components)
    }
    DisposableEffect(controller) {
        val appContext = context.applicationContext ?: context
        val callbacks = object : ComponentCallbacks2 {
            override fun onTrimMemory(level: Int) {
                controller.onTrimMemory(level)
            }

            override fun onConfigurationChanged(newConfig: Configuration) {}

            @Deprecated("Deprecated in Java")
            override fun onLowMemory() {
                controller.notifyMemoryPressure(NvAbi.MEMORY_PRESSURE_CRITICAL)
            }
        }
        appContext.registerComponentCallbacks(callbacks)
        onDispose {
            appContext.unregisterComponentCallbacks(callbacks)
            controller.close()
        }
    }
    LaunchedEffect(controller, source) {
        controller.start(source)
    }
    return controller
}

/**
 * Compose-facing state of one runtime surface: the [NvSceneState] (one per-node observable slot
 * each, updated in O(changed)) plus input, Runtime ABI v6 props/events/state/Frame-0/hot-patch,
 * measurement, and thin host-bridge entry points. Use on the main thread (except cross-thread host
 * completion/push/channel helpers).
 */
class NvSurfaceController(
    private val host: NvRuntimeHost,
    val components: NvComposeComponentRegistry = NvComposeComponentRegistry.EMPTY,
) : AutoCloseable {
    val scene = NvSceneState()

    /**
     * `true` while a local app renders: a dispatched event's frame is applied before
     * [textChanged] returns, so a controlled field can show the app's verdict at once. `false`
     * while paired: the echo arrives later (or never), so fields keep the user's typing.
     * Delegated to [NvRuntimeHost.dispatchIsSynchronous] (`RuntimeSurface.dispatchesSynchronously`).
     */
    val dispatchIsSynchronous: Boolean get() = host.dispatchIsSynchronous

    /** Last start / runtime failure, `null` while healthy. */
    var error: String? by mutableStateOf(null)
        private set

    private val emittedBatchCallback: (ByteArray) -> Unit = { batch -> dispatchEmittedBatch(batch) }
    private val eventRingReader = EventRingReader()
    private val changedOut = BooleanArray(1)
    private var dispatchDepth = 0
    private var closed = false

    /**
     * Listener receiving each outbound event drained from the attached app after renders and
     * dispatches. Wired to [NvRuntimeHost.setEmittedEventListener] only while non-null so manual
     * [drainEmittedEvents] receives queued events when [onEvent] is `null`.
     */
    var onEvent: ((NvEmittedEvent) -> Unit)? = null
        set(value) {
            val hadListener = field != null
            field = value
            val hasListener = value != null
            if (hadListener != hasListener && !closed) {
                host.setEmittedEventListener(if (hasListener) emittedBatchCallback else null)
            }
        }

    private var lastViewport = FloatArray(3)
    private val scratchWriter = BinWriter()

    init {
        host.setFrameListener { reader, resources ->
            NvSceneCapture.capture(reader, resources, scene, components)
            if (focusedNodeId != 0) {
                val idx = reader.resolve(focusedNodeId)
                if (idx < 0 || reader.facts().focusableAt(idx) == 0) {
                    focusedNodeId = 0
                }
            }
        }
    }

    private fun dispatchEmittedBatch(batchBytes: ByteArray) {
        val listener = onEvent ?: return
        if (batchBytes.isEmpty()) return
        val reader = if (dispatchDepth == 0) eventRingReader else EventRingReader()
        dispatchDepth++
        try {
            try {
                reader.attach(batchBytes)
            } catch (_: BinCodecException) {
                return
            }
            for (i in 0 until reader.count()) {
                val tableBits = reader.tableBits(i)
                val flags = reader.flags(i)
                val custom = tableBits == NvAbi.TABLE_CUSTOM.value() && (flags and NvAbi.EVENT_FLAG_CUSTOM_NAMED) != 0
                val ev = NvEmittedEvent(
                    tableBits = tableBits,
                    eventId = reader.event(i),
                    nodeId = reader.node(i),
                    timestampUs = reader.timestamp(i),
                    flags = flags,
                    name = if (custom) reader.customName(i) else "",
                    payloadBytes = if (custom) reader.customData(i) else reader.bytes(i),
                )
                listener(ev)
            }
        } finally {
            dispatchDepth--
        }
    }

    /** Attaches the app or pairing session and renders the first frame; `false` (with [error]) on failure. */
    fun start(source: NvSource): Boolean {
        val st = host.start(source)
        if (st != NvRuntimeAbi.STATUS_OK) {
            error = "start failed ($st): ${host.lastError}"
            return false
        }
        error = null
        host.render()
        return true
    }

    fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?) {
        if (measurer == null && closed) return
        host.setTextMeasurer(measurer)
        host.render()
    }

    fun setViewport(widthDp: Float, heightDp: Float, density: Float) {
        if (!(widthDp > 0f && heightDp > 0f)) return
        if (lastViewport[0] == widthDp && lastViewport[1] == heightDp && lastViewport[2] == density) return
        lastViewport = floatArrayOf(widthDp, heightDp, density)
        host.setViewport(widthDp, heightDp, density)
        host.render()
    }

    /** Forwards embedding-host props encoded as a single `BinWriter` `NvBinValue` map and renders when changed. */
    fun setProps(binMap: ByteArray): Boolean {
        changedOut[0] = false
        val st = host.setProps(binMap, changedOut)
        if (st != NvRuntimeAbi.STATUS_OK) {
            error = "setProps failed ($st): ${host.lastError}"
            return false
        }
        error = null
        if (changedOut[0]) host.render()
        return true
    }

    /** Encodes a `BinWriter` `NvBinValue` map and forwards it via [setProps]. */
    fun setProps(encode: (BinWriter) -> Unit): Boolean {
        scratchWriter.clear()
        encode(scratchWriter)
        return setProps(scratchWriter.toByteArray())
    }

    fun press(nodeId: Int, xDp: Float, yDp: Float) {
        host.send { it.press(nodeId, now(), xDp, yDp) }
    }

    /** Dispatches a module-defined table event carrying a validated UTF-8 text payload. */
    fun sendTableEventText(
        tableKey: Key64,
        eventId: Int,
        nodeId: Int,
        text: String,
        flags: Int = 0,
        p0: Int = 0,
        p1: Int = 0,
        p2: Int = 0,
        p3: Int = 0,
        p4: Int = 0,
        p5: Int = 0,
    ): Int = host.send { it.tableEventText(tableKey, eventId, nodeId, now(), flags, p0, p1, p2, p3, p4, p5, text) }

    fun focusChanged(nodeId: Int, focused: Boolean) {
        if (focused) focusedNodeId = nodeId else if (focusedNodeId == nodeId) focusedNodeId = 0
        host.send { if (focused) it.focus(nodeId, now()) else it.blur(nodeId, now()) }
    }

    /**
     * Sends a named `nv.custom` event (e.g. imperative exported commands, `nv.native_component`
     * events) to the runtime with caller [flags] (e.g. `NvAbi.EVENT_FLAG_NO_BUBBLE`).
     */
    fun dispatchCustom(name: String, payload: ByteArray? = null, nodeId: Int = 0, flags: Int = 0): Int =
        host.send { it.custom(nodeId, now(), name, payload, flags) }

    /**
     * Forwards Android key [code] (`KEYCODE_BACK` / `KEYCODE_ESCAPE`) as its plain W3C key event
     * (`GoBack` / `Escape`, [AndroidKeys]) to the focused node. The runtime closes the
     * `close_target` overlay itself; hosts never send `close` for it. Returns whether the host
     * consumes the event: decided on the press's first DOWN from the `close_target` fact and
     * kept for its repeats and UP ([CloseKeyPress]).
     */
    fun forwardCloseKey(code: Int, down: Boolean, repeat: Boolean = false): Boolean {
        val kind = if (down) NvAbi.INTERACTION_EVENT_KEY_DOWN else NvAbi.INTERACTION_EVENT_KEY_UP
        val key = AndroidKeys.key(code, 0)
        val consumed: Boolean
        if (down) {
            consumed = closeKeyPress.down(key, repeat, scene.closeTarget)
        } else {
            val up = closeKeyPress.up(key)
            if (up and CloseKeyPress.UP_FORWARD == 0) return false // an UP without a recorded DOWN is dropped
            consumed = up and CloseKeyPress.UP_CONSUMED != 0
        }
        val flags = if (repeat) NvAbi.EVENT_FLAG_MOD_REPEAT else 0
        keySend.send(host, kind, focusedNodeId, now(), key, AndroidKeys.code(code), flags, code)
        return consumed
    }
    private val closeKeyPress = CloseKeyPress()
    private val keySend = KeySend()

    /**
     * Resolves a primary press at surface [xDp], [yDp] on pointer DOWN against the open overlays
     * with the shared [OverlaySlab.pressOutcome] on the runtime's press hit (the deepest painted node) (the "hide popovers
     * until" rule, anchor exclusion included): a light dismiss sends `close` to every dismissed
     * overlay in one batch. The modal barrier itself is the modal scrim, which swallows the gesture.
     */
    fun pressTopLayer(xDp: Float, yDp: Float) {
        val slab = scene.overlaySlab ?: return
        closes.clear()
        val press = slab.pressOutcome(xDp, yDp, host.pressHit(xDp, yDp), closes)
        if (OverlaySlab.pressKind(press) == OverlaySlab.PRESS_LIGHT_DISMISS) closes.dispatchClose(host, now())
    }
    /**
     * Advances focus via the runtime's unified `FocusTraversalPolicy` (honoring `NO_WRAP` outside
     * modals so hardware Tab can exit an embedded surface, and trapping unconditionally inside
     * modals). Returns `true` when focus moved or an active modal trapped Tab.
     */
    fun traverseFocus(reverse: Boolean): Boolean {
        val dir = if (reverse) NvRuntimeAbi.FOCUS_DIR_PREV else NvRuntimeAbi.FOCUS_DIR_NEXT
        val flags = NvRuntimeAbi.FOCUS_TRAVERSE_NO_WRAP or NvRuntimeAbi.FOCUS_TRAVERSE_SCROLL_INTO_VIEW
        focusTargetOut[0] = 0
        focusFlagsOut[0] = 0
        val st = host.focusTraverse(focusedNodeId, dir, flags, focusTargetOut, focusFlagsOut)
        if (st != NvRuntimeAbi.STATUS_OK) return false
        val target = focusTargetOut[0]
        val outFlags = focusFlagsOut[0]
        val trapped = (outFlags and NvRuntimeAbi.FOCUS_TRAVERSE_OUT_TRAPPED) != 0
        if ((outFlags and NvRuntimeAbi.FOCUS_TRAVERSE_OUT_SCROLLED) != 0) {
            render()
        }
        if (target == 0) {
            if (!trapped && focusedNodeId != 0) {
                val prev = focusedNodeId
                focusedNodeId = 0
                host.send { it.blur(prev, now()) }
            }
            return trapped
        }
        if (target != focusedNodeId) {
            val prev = focusedNodeId
            focusedNodeId = target
            host.send {
                val ts = now()
                if (prev != 0) it.blur(prev, ts)
                it.focus(target, ts)
            }
        }
        return true
    }

    /** Clears tracked focus without emitting an extra blur (e.g. when Compose clears focus on modal open). */
    internal fun clearFocusedNode() {
        focusedNodeId = 0
    }

    /** The overlays one press light-dismisses, front to back (reused). */
    private val closes = CloseBatch()
    private val focusTargetOut = IntArray(1)
    private val focusFlagsOut = IntArray(1)
    var focusedNodeId: Int = 0
        private set

    /** Encodes a `BinWriter` payload and sends a named `nv.custom` event to the runtime. */
    fun dispatchCustom(name: String, nodeId: Int = 0, encode: (BinWriter) -> Unit): Int {
        scratchWriter.clear()
        encode(scratchWriter)
        return dispatchCustom(name, scratchWriter.toByteArray(), nodeId)
    }

    /** Native scroll moved by `(dx, dy)` to `(x, y)`: syncs runtime hit testing and tells the app. */
    fun scrolled(nodeId: Int, dxDp: Float, dyDp: Float, xDp: Float, yDp: Float, contentWDp: Float, contentHDp: Float) {
        host.scrollBy(nodeId, dxDp, dyDp)
        host.send { it.scroll(nodeId, now(), xDp, yDp, contentWDp, contentHDp) }
    }

    /** Manually drains outbound app events as an `NV0V` v2 byte array (`null` when empty/unsupported). */
    fun drainEmittedEvents(): ByteArray? = host.drainEmittedEvents()

    /** Snapshots the attached app's state (`null` when unavailable/unsupported). */
    fun snapshotState(): ByteArray? = host.snapshotState()

    /** Restores a state snapshot and renders on success. */
    fun restoreState(state: ByteArray): Boolean {
        val st = host.restoreState(state)
        if (st != NvRuntimeAbi.STATUS_OK) {
            error = "restoreState failed ($st): ${host.lastError}"
            return false
        }
        error = null
        host.render()
        return true
    }

    fun saveStateFile(path: String, schemaVersion: Int): Boolean =
        host.saveStateFile(path, schemaVersion) == NvRuntimeAbi.STATUS_OK

    fun restoreStateFile(path: String, schemaVersion: Int): Boolean {
        val st = host.restoreStateFile(path, schemaVersion)
        if (st != NvRuntimeAbi.STATUS_OK) return false
        host.render()
        return true
    }

    fun clearStateFile(path: String): Boolean = host.clearStateFile(path) == NvRuntimeAbi.STATUS_OK

    fun saveFrame0File(path: String, appBuildId: Long = 0L, envHash: Long = 0L): Boolean =
        host.saveFrame0File(path, appBuildId, envHash) == NvRuntimeAbi.STATUS_OK

    fun bootFrame0File(path: String, appBuildId: Long = 0L, envHash: Long = 0L): Boolean {
        val st = host.bootFrame0File(path, appBuildId, envHash)
        if (st != NvRuntimeAbi.STATUS_OK) return false
        error = null
        host.render()
        return true
    }

    fun bootFrame0Bytes(envelope: ByteArray, appBuildId: Long = 0L, envHash: Long = 0L): Boolean {
        val st = host.bootFrame0Bytes(envelope, appBuildId, envHash)
        if (st != NvRuntimeAbi.STATUS_OK) return false
        error = null
        host.render()
        return true
    }

    /** Applies one Tier-1 binary hot patch and renders when changed. */
    fun applyHotPatch(patch: ByteArray): Boolean {
        changedOut[0] = false
        val st = host.applyHotPatch(patch, changedOut)
        if (st != NvRuntimeAbi.STATUS_OK) {
            error = "applyHotPatch failed ($st): ${host.lastError}"
            return false
        }
        error = null
        if (changedOut[0]) host.render()
        return true
    }

    /** Measures the surface under constraints (`MEASURE_FLAG_DRY_RUN` by default) without mutating committed rects. */
    fun measureSurface(
        minWidthDp: Float = 0f,
        minHeightDp: Float = 0f,
        maxWidthDp: Float = Float.POSITIVE_INFINITY,
        maxHeightDp: Float = Float.POSITIVE_INFINITY,
        flags: Int = NvRuntimeAbi.MEASURE_FLAG_DRY_RUN,
    ): SurfaceMeasure? =
        host.measureSurface(minWidthDp, minHeightDp, maxWidthDp, maxHeightDp, flags)

    fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int {
        if (listener == null && closed) return NvRuntimeAbi.STATUS_OK
        return host.setIntrinsicSizeInvalidatedListener(listener)
    }

    fun setHostBridge(bridge: NvHostBridge?): Int {
        if (bridge == null && closed) return NvRuntimeAbi.STATUS_OK
        return host.setHostCallbackBridge(bridge)
    }

    fun completeHostRequest(requestId: Long, hostStatus: Int, payload: ByteArray? = null): Int =
        host.completeHostRequest(requestId, hostStatus, payload)

    fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray? = null): Int =
        host.pushHostEvent(serviceId, eventId, payload)

    fun publishHostChannel(channelId: Int, flags: Int = 0, payload: ByteArray? = null): Int =
        host.publishHostChannel(channelId, flags, payload)

    /** Broadcasts an `NvAbi.MEMORY_PRESSURE_*` signal to the Rust runtime hub and every registered Compose component. */
    fun notifyMemoryPressure(level: Int): Int {
        if (closed) return NvRuntimeAbi.STATUS_INVALID_ARG
        val status = host.notifyMemoryPressure(level)
        if (level in NvAbi.MEMORY_PRESSURE_MODERATE..NvAbi.MEMORY_PRESSURE_CRITICAL) {
            components.notifyMemoryPressure(level)
        }
        return status
    }

    /** Maps an Android `ComponentCallbacks2.TRIM_MEMORY_*` level and forwards it via [notifyMemoryPressure]. */
    fun onTrimMemory(androidTrimLevel: Int): Int {
        val mapped = RuntimeSurface.mapTrimMemoryLevel(androidTrimLevel)
        return if (mapped != 0) notifyMemoryPressure(mapped) else NvRuntimeAbi.STATUS_OK
    }

    /** Wake-driven or explicit re-render (e.g. after resuming). */
    fun render(): Boolean = host.render()

    override fun close() {
        if (closed) return
        onEvent = null
        closed = true
        host.close()
    }

    private fun now(): Long = System.nanoTime() / 1000L
}
