package io.github.nativeview.compose

import android.content.ComponentCallbacks2
import android.content.res.Configuration
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import io.github.nativeview.android.NvAndroidFrameScheduler
import io.github.nativeview.host.*
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import java.util.concurrent.Executor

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
    val configuration = LocalConfiguration.current
    val hostView = LocalView.current
    val density = LocalDensity.current.density.let { if (it > 0f) it else 1f }
    val controller = remember(surfaceId, components, hostFactory) {
        val metrics = context.resources.displayMetrics
        val wDp = if (metrics.widthPixels > 0) metrics.widthPixels / density else 412f
        val hDp = if (metrics.heightPixels > 0) metrics.heightPixels / density else 915f
        val main = Handler(Looper.getMainLooper())
        val executor = Executor { main.post(it) }
        val scheduler = NvAndroidFrameScheduler(main, context).apply { attachFrameRateTarget(hostView) }
        val host = hostFactory?.invoke(surfaceId, wDp, hDp, density, executor)
            ?: NativeRuntimeHost(surfaceId, wDp, hDp, density, executor, scheduler)
        NvSurfaceController(host, components).also { it.appearance.sync(context, configuration) }
    }
    DisposableEffect(controller) {
        val appContext = context.applicationContext ?: context
        var lastFontScale = appContext.resources.configuration.fontScale
        val callbacks = object : ComponentCallbacks2 {
            override fun onTrimMemory(level: Int) {
                controller.onTrimMemory(level)
            }

            override fun onConfigurationChanged(newConfig: Configuration) {
                val next = newConfig.fontScale
                if (next.isFinite() && next > 0f && kotlin.math.abs(next - lastFontScale) > 1e-4f) {
                    lastFontScale = next
                    controller.onFontScaleChanged(next)
                }
            }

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

    /** Optional hook invoked immediately after a frame is released (`inFrame == false`). */
    fun setAfterFrameListener(listener: (() -> Unit)?) {}

    /** Receives raw `NV0V` v2 batches drained after renders, event dispatches, prop updates, and hot patches. */
    fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?)

    fun start(source: NvSource): Int

    /** Detaches any locally attached app from the surface. */
    fun detachApp(): Int = NvRuntimeAbi.STATUS_OK

    /** Disconnects any active `nv pair` session on the surface. */
    fun unpair(): Int = NvRuntimeAbi.STATUS_OK

    /** Raw C-ABI `NvRuntimeHandle` pointer on the owner thread (`0L` for fakes or closed hosts). */
    fun rawRuntimeHandle(): Long = 0L

    fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int

    fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int

    /** Installs a component’s intrinsic sizing callback for the lifetime of this surface. */
    fun setLeafMeasurer(tableKey: Key64, measurer: NativeRuntime.LeafMeasurer): Int = NvRuntimeAbi.STATUS_OK

    /** Ticks and delivers a changed frame; `true` when one was delivered. */
    fun render(): Boolean

    /**
     * Writes events with [write] and dispatches them (rendering a changed frame); inside a frame
     * callback the batch is deferred until the frame is released.
     */
    override fun send(write: FrameHost.EventWriter): Int

    /** `true` when [sendEx] runs core raw-pointer resolution (native runtime). */
    val handlesRawPointer: Boolean get() = false

    fun setGestureSettings(
        touchSlopDp: Float,
        mouseDragSlopPx: Float,
        longPressMs: Int,
        doubleTapMs: Int,
        minFlingDpS: Float,
    ): Int = NvRuntimeAbi.STATUS_OK

    fun setReducedMotion(reduced: Boolean): Int = NvRuntimeAbi.STATUS_OK

    /** A native scroll has brought [nodeId] to `(xDp, yDp)` ([FrameHost.scrollTo]). */
    fun scrollTo(nodeId: Int, xDp: Float, yDp: Float): Int

    /** Whether a frame that has [nodeId] at `(xDp, yDp)` only repeats the last [scrollTo] ([FrameHost.hasScrolledTo]). */
    fun hasScrolledTo(nodeId: Int, xDp: Float, yDp: Float): Boolean = false

    /** What [read] finds in the scene that is on the screen, between two frames ([FrameHost.readScene]). */
    fun <T : Any> readScene(read: (SceneReader) -> T?): T? = null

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

    fun saveFrame0File(path: String, appBuildId: Long, envHash: Long): Int

    fun bootFrame0File(path: String, appBuildId: Long, envHash: Long): Int

    fun bootFrame0Bytes(envelope: ByteArray, appBuildId: Long, envHash: Long): Int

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
    init { loadLibrary() }

    private val surface = RuntimeSurface(surfaceId, widthDp, heightDp, density, ownerThread, frameScheduler)

    private var afterFrameListener: (() -> Unit)? = null

    override fun setFrameListener(listener: (SceneReader, NvResourceLookup) -> Unit) {
        surface.setFrameConsumer(object : RuntimeSurface.FrameConsumer {
            override fun onFrame(scene: SceneReader, sf: RuntimeSurface) {
                listener(scene) { id ->
                    sf.resource(id)?.let { NvResource(sf.resourceKind(), it) }
                }
            }

            override fun afterFrame(sf: RuntimeSurface) {
                afterFrameListener?.invoke()
            }
        })
    }

    override fun setAfterFrameListener(listener: (() -> Unit)?) {
        afterFrameListener = listener
    }

    override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) {
        surface.setEmittedEventConsumer(listener?.let { cb -> RuntimeSurface.EmittedEventConsumer { cb(it) } })
    }

    override fun start(source: NvSource): Int = when (source) {
        is NvSource.App -> surface.attachApp(source.soPath, source.carryState)
        is NvSource.Paired -> surface.pair(source.uri, source.token)
    }

    override fun detachApp(): Int = surface.detachApp()

    override fun unpair(): Int = surface.unpair()

    override fun rawRuntimeHandle(): Long = surface.rawRuntimeHandle()

    override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int =
        surface.setViewport(widthDp, heightDp, density)

    override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int = surface.setTextMeasurer(measurer)

    override fun setLeafMeasurer(tableKey: Key64, measurer: NativeRuntime.LeafMeasurer): Int =
        surface.setLeafMeasurer(tableKey, measurer)

    override fun render(): Boolean = surface.render()

    override fun send(write: FrameHost.EventWriter): Int = surface.send(write)

    override fun sendEx(write: FrameHost.EventWriter, outDisposition: IntArray?): Int =
        surface.sendEx(write, outDisposition)

    override val handlesRawPointer: Boolean get() = surface.handlesRawPointer()

    override fun setGestureSettings(
        touchSlopDp: Float,
        mouseDragSlopPx: Float,
        longPressMs: Int,
        doubleTapMs: Int,
        minFlingDpS: Float,
    ): Int = surface.setGestureSettings(touchSlopDp, mouseDragSlopPx, longPressMs, doubleTapMs, minFlingDpS)

    override fun setReducedMotion(reduced: Boolean): Int = surface.setReducedMotion(reduced)

    override fun scrollTo(nodeId: Int, xDp: Float, yDp: Float): Int = surface.scrollTo(nodeId, xDp, yDp)

    override fun hasScrolledTo(nodeId: Int, xDp: Float, yDp: Float): Boolean = surface.hasScrolledTo(nodeId, xDp, yDp)

    override fun <T : Any> readScene(read: (SceneReader) -> T?): T? = surface.readScene { read(it) }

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
        /** Hosts that register services before creating their first surface need JNI first. */
        fun loadLibrary() = System.loadLibrary("nv_android_shell")
    }
}
