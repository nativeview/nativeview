package io.github.nativeview.compose

import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.ClipGeometry
import io.github.nativeview.host.FontVariations
import io.github.nativeview.host.Key64
import io.github.nativeview.host.OverlaySlab
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import java.nio.ByteBuffer

/** How a node is realized, from the tables it carries (shared with every Java / Kotlin host). */
typealias NvNodeKind = SceneSemantics.Kind

/** `nv.visual` box paint (`RGBA8888` colors, dp lengths). */
data class NvBox(
    val background: Int = 0,
    val backgroundFill: BackgroundFill? = null,
    val backgroundFillResId: Int = 0,
    val borderColor: Int = 0,
    val borderWidth: Float = 0f,
    val radius: Float = 0f,
    val continuousCorners: Boolean = false,
    val clipsOverflow: Boolean = false,
    val clipPath: ClipGeometry.ClipShape? = null,
    val clipPathResId: Int = 0,
    val outlineColor: Int = 0,
    val outlineWidth: Float = 0f,
    val outlineOffset: Float = 0f,
    val opacity: Float = 1f,
    val zIndex: Int = 0,
    val visible: Boolean = true,
)

/** Inherited `nv.typography` text style (resolved by [SceneSemantics.TextStyle]). */
data class NvTextStyle(
    val color: Int = SceneSemantics.DEFAULT_COLOR,
    val fontSize: Float = SceneSemantics.DEFAULT_FONT_SIZE,
    val fontWeight: Int = SceneSemantics.DEFAULT_FONT_WEIGHT,
    val italic: Boolean = false,
    val align: Int = NvTables.Values.TextAlign.START,
    val baseDirection: Int = NvRuntimeAbi.BASE_DIR_AUTO,
    val fontFamily: String = "",
    val userSelect: Int = NvTables.Values.UserSelect.AUTO,
    val letterSpacing: Float = 0f,
    val fontVariations: FontVariations? = null,
    val fontVariationsResId: Int = 0,
)

/** One styled run of a compiled multi-run paragraph. */
data class NvTextRun(
    val text: String,
    val color: Int,
    val background: Int,
    val fontSize: Float,
    val fontWeight: Int,
    val italic: Boolean,
    val letterSpacing: Float,
    val decoration: Int,
    val hidden: Boolean,
    val fontFamily: String = "",
)

/** Published ABI v9 top-layer overlay descriptor in viewport dp coordinates. */
data class NvOverlay(
    val id: Int,
    val x: Float,
    val y: Float,
    val width: Float,
    val height: Float,
    val flags: Int,
    val layer: Int,
    /** RGBA8888 backdrop the scrim paints (`NvOverlayItem::backdrop_color`). */
    val backdropColor: Int,
) {
    val isModal: Boolean get() = (flags and NvRuntimeAbi.OVERLAY_FLAG_MODAL) != 0
    val hasBackdropScrim: Boolean get() = (flags and NvRuntimeAbi.OVERLAY_FLAG_BACKDROP_SCRIM) != 0
    val lightDismiss: Boolean get() = (flags and NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS) != 0
}

/** `nv.accessibility` + `nv.interaction` + `nv.debug_id` semantics. */
data class NvSemantics(
    val role: Int? = null,
    val label: String = "",
    val hint: String = "",
    val testId: String = "",
    val hidden: Boolean = false,
    val disabled: Boolean = false,
    val current: Int? = null,
    val valueText: String = "",
    val selected: Int? = null,
)

/** One node with its rect relative to its parent (scroll content is unscrolled), in dp. */
data class NvNode(
    val id: Int,
    val kind: NvNodeKind,
    val x: Float,
    val y: Float,
    val width: Float,
    val height: Float,
    val box: NvBox,
    val semantics: NvSemantics,
    val pressable: Boolean,
    val pointerEventsNone: Boolean = false,
    val children: List<Int>,
    val text: String = "",
    val textStyle: NvTextStyle = NvTextStyle(),
    val runs: List<NvTextRun> = emptyList(),
    /** Published table slot of a pluggable Compose component (`-1` for core nodes). */
    val componentSlot: Int = -1,
    /** Compose-immutable snapshot captured for a pluggable component (`null` for core nodes). */
    val component: NvComponentSnapshot? = null,
    /** `nv.scroll.axes` (`NvTables.Values.ScrollAxes`) of a scroll container. */
    val scrollAxes: Int = NvTables.Values.ScrollAxes.NONE,
    /** `nv.scroll.overscroll_behavior_{x,y}` (`NvTables.Values.OverscrollBehavior`). */
    val overscrollBehaviorX: Int = NvTables.Values.OverscrollBehavior.AUTO,
    val overscrollBehaviorY: Int = NvTables.Values.OverscrollBehavior.AUTO,
    /** `nv.scroll.requested_scroll_seq` token for repeat-jump keying. */
    val requestedScrollSeq: Int = 0,
    /** Runtime scroll offset (dp, `scroll_offsets`) of a scroll container; `(0, 0)` when not scrolled. */
    val scrollOffset: NvScrollOffset = NvScrollOffset.ZERO,
    /** Precomputed scroll content extent (dp) for `SCROLL` nodes so `NvScrollContainer` reads only its own slot. */
    val scrollContentWidth: Float = width,
    val scrollContentHeight: Float = height,
    /** `nv.scroll.fading_edge_length` (dp) for scroll edge alpha masks (`0` = disabled). */
    val fadingEdgeLength: Float = 0f,
    /** Resolved per-node layout direction (`NvTables.Values.LayoutDirection`, 0 = LTR, 1 = RTL). */
    val layoutDirection: Int = 0,
) {
    val scrollsHorizontally: Boolean
        get() = scrollAxes == NvTables.Values.ScrollAxes.HORIZONTAL || scrollAxes == NvTables.Values.ScrollAxes.BOTH
    val scrollsVertically: Boolean
        get() = scrollAxes == NvTables.Values.ScrollAxes.VERTICAL || scrollAxes == NvTables.Values.ScrollAxes.BOTH
}

/**
 * Composition state of one runtime surface, updated in place by [NvSceneCapture] in O(changed).
 *
 * Every node lives in its own [MutableState] slot: a frame writes only the slots of nodes it
 * rebuilt, so only their composables recompose (each `NvNodeContent` reads just its own slot;
 * this holder is one stable instance, so unchanged nodes skip). Also keeps the reverse index
 * `resource id -> node ids` that lets a frame's `dirty_resources` rebuild clean nodes bound to
 * rewritten resources, and the set of containers with a published scroll offset.
 */
@Stable
class NvSceneState {
    /** Last applied frame (`0`: none yet, the next frame reconciles everything). Not observable. */
    var frameId: Long = 0L
        private set

    /** Scene epoch: a new one re-keys every node, so no remembered state survives into it. */
    var sceneEpoch: Int by mutableIntStateOf(0)
        private set

    var rootBox: NvBox by mutableStateOf(NvBox())
        private set

    var rootChildren: List<Int> by mutableStateOf(emptyList())
        private set

    var overlays: List<NvOverlay> by mutableStateOf(emptyList())
        private set

    /** The `topmost_modal` scene fact: everything beneath it is inert (`0`: no modal open). */
    var topmostModal: Int by mutableIntStateOf(0)
        private set

    /** The `close_target` scene fact: Back / `Escape` closes an overlay iff it is non-zero. */
    var closeTarget: Int by mutableIntStateOf(0)
        private set

    /** The `back_handler` scene fact: true when runtime has a `KeyDown` default action or listener. */
    var hasBackHandler: Boolean by mutableStateOf(false)
        private set

    /**
     * The last frame's overlay snapshot (valid after the frame is released): the press check
     * ([OverlaySlab.pressOutcome]) every pointer DOWN runs against, on the owner (main) thread.
     */
    internal var overlaySlab: OverlaySlab? = null
        private set

    private val slots = HashMap<Int, MutableState<NvNode>>()
    private val users = HashMap<Int, HashSet<Int>>()
    private var scrolled: Set<Int> = emptySet()

    /** Live node ids (not observable; for tests and tooling). */
    val ids: Set<Int> get() = slots.keys

    val size: Int get() = slots.size

    /** Current node [id] (an observable read: the caller recomposes when that node changes). */
    operator fun get(id: Int): NvNode? = slots[id]?.value

    /** Node [id]'s slot, read by its composable only. */
    internal fun slot(id: Int): State<NvNode>? = slots[id]

    /** Ids of nodes bound to resource [resourceId] (pluggable component resources). */
    internal fun usersOf(resourceId: Int): Set<Int> = users[resourceId] ?: emptySet()

    internal fun put(n: NvNode) {
        val slot = slots[n.id]
        val old = slot?.value
        if (slot == null) slots[n.id] = mutableStateOf(n) else slot.value = n
        rebindResources(old, n, n.id)
    }

    internal fun remove(id: Int) {
        val old = slots.remove(id)?.value ?: return
        rebindResources(old, null, id)
    }

    /** Drops every node not in [live] (a full reconcile). */
    internal fun retainOnly(live: Set<Int>) {
        if (live.size == slots.size) return
        for (id in slots.keys.filter { it !in live }) remove(id)
    }

    /** A new epoch: fresh slots (no node state may survive into reused ids). */
    internal fun clear() {
        slots.clear()
        users.clear()
        scrolled = emptySet()
        setOverlays(emptyList(), slab = null, topmostModal = 0, closeTarget = 0, hasBackHandler = false)
    }

    internal fun setRoot(box: NvBox, children: List<Int>) {
        rootBox = box
        rootChildren = children
    }

    internal fun setOverlays(
        next: List<NvOverlay>,
        slab: OverlaySlab?,
        topmostModal: Int,
        closeTarget: Int,
        hasBackHandler: Boolean = false,
    ) {
        if (overlays != next) overlays = next
        overlaySlab = slab
        this.topmostModal = topmostModal
        this.closeTarget = closeTarget
        this.hasBackHandler = hasBackHandler
    }

    internal fun setFrame(frameId: Long, epoch: Int) {
        this.frameId = frameId
        sceneEpoch = epoch
    }

    /** Applies the frame's `scroll_offsets` in O(published + previously scrolled). */
    internal fun applyScrollOffsets(s: SceneReader) {
        if (s.scrollCount() == 0 && scrolled.isEmpty()) return
        val now = HashSet<Int>(s.scrollCount())
        for (k in 0 until s.scrollCount()) {
            val id = s.scrollNodeId(k)
            now.add(id)
            val n = this[id] ?: continue
            val offset = NvScrollOffset(s.scrollX(id), s.scrollY(id))
            if (n.scrollOffset != offset) put(n.copy(scrollOffset = offset))
        }
        for (id in scrolled) {
            if (id in now) continue
            val n = this[id] ?: continue
            if (n.scrollOffset != NvScrollOffset.ZERO) put(n.copy(scrollOffset = NvScrollOffset.ZERO))
        }
        scrolled = now
    }

    private fun rebindResources(old: NvNode?, next: NvNode?, id: Int) {
        val o1 = old?.component?.resourceId ?: 0
        val o2 = old?.component?.secondaryResourceId ?: 0
        val o3 = old?.box?.clipPathResId ?: 0
        val o4 = old?.box?.backgroundFillResId ?: 0
        val o5 = old?.textStyle?.fontVariationsResId ?: 0
        val n1 = next?.component?.resourceId ?: 0
        val n2 = next?.component?.secondaryResourceId ?: 0
        val n3 = next?.box?.clipPathResId ?: 0
        val n4 = next?.box?.backgroundFillResId ?: 0
        val n5 = next?.textStyle?.fontVariationsResId ?: 0
        if (o1 == n1 && o2 == n2 && o3 == n3 && o4 == n4 && o5 == n5) return
        if (o1 != 0 && o1 != n1 && o1 != n2 && o1 != n3 && o1 != n4 && o1 != n5) dropUser(o1, id)
        if (o2 != 0 && o2 != n1 && o2 != n2 && o2 != n3 && o2 != n4 && o2 != n5) dropUser(o2, id)
        if (o3 != 0 && o3 != n1 && o3 != n2 && o3 != n3 && o3 != n4 && o3 != n5) dropUser(o3, id)
        if (o4 != 0 && o4 != n1 && o4 != n2 && o4 != n3 && o4 != n4 && o4 != n5) dropUser(o4, id)
        if (o5 != 0 && o5 != n1 && o5 != n2 && o5 != n3 && o5 != n4 && o5 != n5) dropUser(o5, id)
        if (n1 != 0) users.getOrPut(n1) { HashSet(2) }.add(id)
        if (n2 != 0) users.getOrPut(n2) { HashSet(2) }.add(id)
        if (n3 != 0) users.getOrPut(n3) { HashSet(2) }.add(id)
        if (n4 != 0) users.getOrPut(n4) { HashSet(2) }.add(id)
        if (n5 != 0) users.getOrPut(n5) { HashSet(2) }.add(id)
    }

    private fun dropUser(resId: Int, id: Int) {
        users[resId]?.let { if (it.remove(id) && it.isEmpty()) users.remove(resId) }
    }
}

/** A runtime scroll position in dp. */
data class NvScrollOffset(val x: Float, val y: Float) {
    companion object {
        val ZERO = NvScrollOffset(0f, 0f)
    }
}

/** Resource wire bytes of the frame being captured (`null` when the id is not live). */
fun interface NvResourceLookup {
    fun resource(id: Int): NvResource?
}

class NvResource(val kind: Key64, val bytes: ByteBuffer)
