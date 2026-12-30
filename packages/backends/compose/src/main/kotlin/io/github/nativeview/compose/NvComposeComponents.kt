package io.github.nativeview.compose

import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.RememberObserver
import androidx.compose.runtime.Stable
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.drawscope.DrawScope
import io.github.nativeview.android.NvAndroidComponent
import io.github.nativeview.host.Key64
import io.github.nativeview.host.LeafMeasure
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SlotRegistry
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.WindowEvents
import io.github.nativeview.host.generated.NvAbi
import java.nio.ByteBuffer

/**
 * Compose-immutable byte wrapper with structural [equals] / [hashCode] (`contentEquals`),
 * keeping [NvComponentSnapshot] implementations and [NvNode] Compose-stable without copying.
 */
@Immutable
class NvImmutableBytes(val bytes: ByteArray) {
    val size: Int get() = bytes.size

    fun isEmpty(): Boolean = bytes.isEmpty()

    fun toByteBuffer(): ByteBuffer = ByteBuffer.wrap(bytes)

    override fun equals(other: Any?): Boolean =
        this === other || (other is NvImmutableBytes && bytes.contentEquals(other.bytes))

    override fun hashCode(): Int = bytes.contentHashCode()
}

/**
 * Immutable per-node snapshot captured inside [NvSceneCapture] while the JNI [SceneReader] is
 * acquired. Implementations MUST be `@Immutable` with structural `equals`/`hashCode` so unchanged
 * component nodes skip recomposition.
 */
@Immutable
interface NvComponentSnapshot {
    /** Resource id tracked by [NvSceneState] for `dirty_resources` re-capture (`0`: none). */
    val resourceId: Int get() = 0

    /** Secondary resource id tracked by [NvSceneState] for `dirty_resources` re-capture (`0`: none). */
    val secondaryResourceId: Int get() = 0
}

/** Paint layer of an [NvComposePaintComponent] inside a node's `Box`. */
enum class NvComposePaintLayer {
    /** Painted after background fill, behind border stroke and child composables (`drawBehind`). */
    BEFORE_BORDERS,

    /** Painted above border stroke and child composables (`drawWithContent` after `drawContent()`). */
    FOREGROUND,
}

/** Base contract for pluggable Compose components registered into [NvComposeComponentRegistry]. */
sealed interface NvComposeComponent {
    /** Published word-table key this component owns (e.g. `NvSvgTables.Svg.KEY`). */
    val tableKey: Key64

    /** True when captured snapshots depend on inherited `nv.typography` and must re-capture on `Typography` deltas. */
    val watchesTypography: Boolean get() = false

    /** True when captured snapshots depend on direct children and must re-capture on child deltas. */
    val watchesChildren: Boolean get() = false

    /**
     * Captures an immutable [NvComponentSnapshot] for node [nodeIndex] while [scene] is acquired.
     * [prev] is the node's previous snapshot when the same component owned it; unchanged resources
     * passing [reusable] can be reused without re-copying bytes.
     */
    fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot?

    /** Trims non-essential cached resources in response to `NvAbi.MEMORY_PRESSURE_*`. */
    fun onMemoryPressure(level: Int) {}
}

/** Per-node reusable painter remembered in composition for an [NvComposePaintComponent]. */
interface NvComposeComponentPainter {
    fun setReducedMotion(reduced: Boolean) {}
    fun draw(scope: DrawScope, snapshot: NvComponentSnapshot)
}

/** Custom-paint Compose component drawn inside the node's `Box` (`drawBehind` / `drawWithContent`). */
interface NvComposePaintComponent : NvComposeComponent {
    val paintLayer: NvComposePaintLayer get() = NvComposePaintLayer.BEFORE_BORDERS

    fun createPainter(): NvComposeComponentPainter
}

/**
 * A runtime leaf measurer reading each callback into one reused [LeafMeasure.Input] (owner thread)
 * and sizing it with [measure] (content box in dp into `outWh`).
 */
fun nvLeafMeasurer(measure: (LeafMeasure.Input, FloatArray) -> Boolean): NativeRuntime.LeafMeasurer {
    val input = LeafMeasure.Input()
    return NativeRuntime.LeafMeasurer { nodeId, flags, knownW, knownH, availW, availH,
        availWKind, availHKind, padX, padY, borderW, aspectRatio, fontSize, fontWeight, rowWords, textSlab, outWh ->
        input.set(nodeId, flags, knownW, knownH, availW, availH, availWKind, availHKind,
            padX, padY, borderW, aspectRatio, fontSize, fontWeight, rowWords, textSlab)
        measure(input, outWh)
    }
}

/** Native-view Compose component (e.g. interactive text inputs, `AndroidView`-backed video, webview, camera leaves). */
interface NvComposeNativeViewComponent : NvComposeComponent {
    /**
     * The Android Views leaf of the same table, whose intrinsic sizing
     * ([NvAndroidComponent.measureLeaf]) this leaf shares, so a control measures the same on both
     * Android toolkits. `null`: no shared sizing.
     */
    val sizedLike: NvAndroidComponent? get() = null

    /**
     * Optional intrinsic size callback for child-free controls, created once per surface. Defaults
     * to [sizedLike]'s measurer; without one a native leaf the app does not size measures 0 x 0.
     */
    fun createLeafMeasurer(textMeasurer: () -> NativeRuntime.TextMeasurer?): NativeRuntime.LeafMeasurer? {
        val views = sizedLike?.takeIf { it.hasLeafMeasurer() } ?: return null
        // No Context: a Views leaf that probes a real widget falls back to its content measure.
        return nvLeafMeasurer { input, outWh -> views.measureLeaf(null, 1f, 1f, textMeasurer(), input, outWh) }
    }

    /**
     * When `true`, the component mounts its own Material/native chrome and click handler (e.g. a
     * native button), so `NvSurface` skips wrapping it with a duplicate `nvBox` fill/border and
     * outer `Modifier.clickable`.
     */
    val ownsBoxAndClick: Boolean get() = false

    /** The supplied modifier leads to the leaf's own focus and input handlers (e.g. BasicTextField).
     * Supply a requester for engine traversal, without another clickable or focus listener outside it. */
    val ownsFocusAndClick: Boolean get() = false

    @Composable
    fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        children: @Composable () -> Unit,
    ) {}

    @Composable
    fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        controller: NvSurfaceController,
        visible: Boolean,
        children: @Composable () -> Unit,
    ) {
        Content(node, snapshot, modifier, children)
    }
}

/**
 * Zero-overhead 128-slot dense array + 128-bit bitmask component registry for Jetpack Compose.
 *
 * Table keys resolve to published scene slots once per `scene_epoch` (or when table count /
 * registrations change). Plain nodes pay one bitmask test; component nodes index directly in O(1).
 */
@Stable
class NvComposeComponentRegistry private constructor(private val immutable: Boolean) {
    constructor() : this(immutable = false)

    private val slots = SlotRegistry<NvComposeComponent>()

    private fun requireMutable() {
        if (immutable) throw UnsupportedOperationException("NvComposeComponentRegistry.EMPTY is immutable")
    }

    fun register(component: NvComposeComponent): NvComposeComponentRegistry = apply {
        requireMutable()
        slots.register(component.tableKey, component)
    }

    fun registerAll(other: NvComposeComponentRegistry): NvComposeComponentRegistry = apply {
        requireMutable()
        slots.registerAll(other.slots)
    }

    val isEmpty: Boolean get() = slots.isEmpty
    val size: Int get() = slots.size()

    /** Registered table keys in registration order (raw [Key64.value] bits). */
    fun tableKeys(): LongArray = slots.tableKeys()

    internal fun bind(scene: SceneReader): Boolean = slots.bind(scene)
    internal fun resolveSlot(scene: SceneReader, index: Int): Int = slots.resolveSlot(scene, index)
    fun componentAtSlot(slot: Int): NvComposeComponent? = slots.atSlot(slot)
    internal fun activeCount(): Int = slots.activeCount()
    internal fun activeSlot(k: Int): Int = slots.activeSlot(k)

    /**
     * Binds this registry to [host]: installs each native-view component's leaf measurer and reports
     * the Compose toolkit with every registered table key now and whenever a new key is registered,
     * until the returned subscription is closed.
     */
    internal fun bindHost(host: NvRuntimeHost, textMeasurer: () -> NativeRuntime.TextMeasurer?): SlotRegistry.Subscription {
        for (component in slots.values()) {
            val measurer = (component as? NvComposeNativeViewComponent)?.createLeafMeasurer(textMeasurer)
            if (measurer != null) host.setLeafMeasurer(component.tableKey, measurer)
        }
        return WindowEvents.reportHostEnvironment(
            NvAbi.HOST_TOOLKIT_ANDROID_COMPOSE,
            slots,
            longArrayOf(NvAbi.HOST_CAP_NATIVE_ZOOM_TRANSITION.value()),
        ) { service, event, payload ->
            host.pushHostEvent(service, event, payload)
        }
    }

    /** Notifies every registered component of an OS memory pressure signal (`NvAbi.MEMORY_PRESSURE_*`). */
    fun notifyMemoryPressure(level: Int) {
        for (comp in slots.values()) comp.onMemoryPressure(level)
    }

    companion object {
        val EMPTY = NvComposeComponentRegistry(immutable = true)
    }
}

/** Shared 1 Hz Compose [RememberObserver] invalidation ticker for live time-varying painters. */
class NvComposeSecondTicker(
    private val nowEpochMillis: () -> Long,
    private val liveClock: Boolean,
) : RememberObserver {
    val tickState = mutableLongStateOf(0L)
    var scheduled = false
        private set
    private var remembered = false
    private var wantsTick = false
    private var handler: Handler? = null
    private val tickRunnable = Runnable { onTick() }

    override fun onRemembered() {
        remembered = true
        if (wantsTick) scheduleNext()
    }

    override fun onForgotten() = stop()
    override fun onAbandoned() = stop()

    fun sync(active: Boolean) {
        if (liveClock && active) {
            tickState.longValue // subscribe draw phase to 1 Hz invalidation
            wantsTick = true
            if (remembered) scheduleNext()
        } else {
            wantsTick = false
            cancelTick()
        }
    }

    private fun stop() {
        remembered = false
        wantsTick = false
        cancelTick()
    }

    private fun scheduleNext() {
        if (scheduled || !remembered || !wantsTick || !liveClock) return
        val h = handler ?: Looper.getMainLooper()?.let { Handler(it) }?.also { handler = it } ?: return
        var delayMs = 1000L - Math.floorMod(nowEpochMillis(), 1000L)
        if (delayMs <= 0L || delayMs > 1000L) delayMs = 1000L
        scheduled = true
        h.postDelayed(tickRunnable, delayMs)
    }

    private fun onTick() {
        scheduled = false
        if (!remembered || !wantsTick || !liveClock) return
        tickState.longValue = tickState.longValue + 1L
        scheduleNext()
    }

    private fun cancelTick() {
        if (scheduled) {
            handler?.removeCallbacks(tickRunnable)
            scheduled = false
        }
    }
}
