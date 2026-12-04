package dev.nve.compose

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.drawscope.DrawScope
import dev.nve.host.Key64
import dev.nve.host.SceneReader
import dev.nve.host.SlotRegistry
import dev.nve.host.TableReader
import java.nio.ByteBuffer

/**
 * Compose-immutable byte wrapper with structural [equals] / [hashCode] (`contentEquals`),
 * keeping [NveComponentSnapshot] implementations and [NveNode] Compose-stable without copying.
 */
@Immutable
class NveImmutableBytes(val bytes: ByteArray) {
    val size: Int get() = bytes.size

    fun isEmpty(): Boolean = bytes.isEmpty()

    fun toByteBuffer(): ByteBuffer = ByteBuffer.wrap(bytes)

    override fun equals(other: Any?): Boolean =
        this === other || (other is NveImmutableBytes && bytes.contentEquals(other.bytes))

    override fun hashCode(): Int = bytes.contentHashCode()
}

/**
 * Immutable per-node snapshot captured inside [NveSceneCapture] while the JNI [SceneReader] is
 * acquired. Implementations MUST be `@Immutable` with structural `equals`/`hashCode` so unchanged
 * component nodes skip recomposition.
 */
@Immutable
interface NveComponentSnapshot {
    /** Resource id tracked by [NveSceneState] for `dirty_resources` re-capture (`0`: none). */
    val resourceId: Int get() = 0

    /** Secondary resource id tracked by [NveSceneState] for `dirty_resources` re-capture (`0`: none). */
    val secondaryResourceId: Int get() = 0
}

/** Paint layer of an [NveComposePaintComponent] inside a node's `Box`. */
enum class NveComposePaintLayer {
    /** Painted after background fill, behind border stroke and child composables (`drawBehind`). */
    BEFORE_BORDERS,

    /** Painted above border stroke and child composables (`drawWithContent` after `drawContent()`). */
    FOREGROUND,
}

/** Base contract for pluggable Compose components registered into [NveComposeComponentRegistry]. */
sealed interface NveComposeComponent {
    /** Published word-table key this component owns (e.g. `NveSvgTables.Svg.KEY`). */
    val tableKey: Key64

    /** True when captured snapshots depend on inherited `nve.typography` and must re-capture on `Typography` deltas. */
    val watchesTypography: Boolean get() = false

    /** True when captured snapshots depend on direct children and must re-capture on child deltas. */
    val watchesChildren: Boolean get() = false

    /**
     * Captures an immutable [NveComponentSnapshot] for node [nodeIndex] while [scene] is acquired.
     * [prev] is the node's previous snapshot when the same component owned it; unchanged resources
     * passing [reusable] can be reused without re-copying bytes.
     */
    fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NveResourceLookup,
        prev: NveComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NveComponentSnapshot?
}

/** Per-node reusable painter remembered in composition for an [NveComposePaintComponent]. */
interface NveComposeComponentPainter {
    fun draw(scope: DrawScope, snapshot: NveComponentSnapshot)
}

/** Custom-paint Compose component drawn inside the node's `Box` (`drawBehind` / `drawWithContent`). */
interface NveComposePaintComponent : NveComposeComponent {
    val paintLayer: NveComposePaintLayer get() = NveComposePaintLayer.BEFORE_BORDERS

    fun createPainter(): NveComposeComponentPainter
}

/** Native-view Compose component (e.g. interactive text inputs, `AndroidView`-backed video, webview, camera leaves). */
interface NveComposeNativeViewComponent : NveComposeComponent {
    @Composable
    fun Content(
        node: NveNode,
        snapshot: NveComponentSnapshot,
        modifier: Modifier,
        children: @Composable () -> Unit,
    )

    @Composable
    fun Content(
        node: NveNode,
        snapshot: NveComponentSnapshot,
        modifier: Modifier,
        controller: NveSurfaceController,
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
class NveComposeComponentRegistry private constructor(private val immutable: Boolean) {
    constructor() : this(immutable = false)

    private val slots = SlotRegistry<NveComposeComponent>()

    private fun requireMutable() {
        if (immutable) throw UnsupportedOperationException("NveComposeComponentRegistry.EMPTY is immutable")
    }

    fun register(component: NveComposeComponent): NveComposeComponentRegistry = apply {
        requireMutable()
        slots.register(component.tableKey, component)
    }

    fun registerAll(other: NveComposeComponentRegistry): NveComposeComponentRegistry = apply {
        requireMutable()
        slots.registerAll(other.slots)
    }

    val isEmpty: Boolean get() = slots.isEmpty
    val size: Int get() = slots.size()

    internal fun bind(scene: SceneReader): Boolean = slots.bind(scene)
    internal fun resolveSlot(scene: SceneReader, index: Int): Int = slots.resolveSlot(scene, index)
    fun componentAtSlot(slot: Int): NveComposeComponent? = slots.atSlot(slot)
    internal fun activeCount(): Int = slots.activeCount()
    internal fun activeSlot(k: Int): Int = slots.activeSlot(k)

    companion object {
        val EMPTY = NveComposeComponentRegistry(immutable = true)
    }
}
