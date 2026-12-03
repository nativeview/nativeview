package dev.nve.compose

import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.nve.host.Key64
import dev.nve.host.OverlaySlab
import dev.nve.host.SceneReader
import dev.nve.host.SceneSemantics
import dev.nve.host.generated.NveRuntimeAbi
import dev.nve.host.generated.NveTables
import java.nio.ByteBuffer

/** How a node is realized, from the tables it carries (shared with every Java / Kotlin host). */
typealias NveNodeKind = SceneSemantics.Kind

/** `nve.visual` box paint (`RGBA8888` colors, dp lengths). */
data class NveBox(
    val background: Int = 0,
    val borderColor: Int = 0,
    val borderWidth: Float = 0f,
    val radius: Float = 0f,
    val opacity: Float = 1f,
    val zIndex: Int = 0,
    val visible: Boolean = true,
)

/** Inherited `nve.typography` text style (resolved by [SceneSemantics.TextStyle]). */
data class NveTextStyle(
    val color: Int = SceneSemantics.DEFAULT_COLOR,
    val fontSize: Float = SceneSemantics.DEFAULT_FONT_SIZE,
    val fontWeight: Int = SceneSemantics.DEFAULT_FONT_WEIGHT,
    val italic: Boolean = false,
    val align: Int = NveTables.Values.TextAlign.START,
    val baseDirection: Int = NveRuntimeAbi.BASE_DIR_AUTO,
    val fontFamily: String = "",
    val userSelect: Int = NveTables.Values.UserSelect.AUTO,
)

/** One styled run of a compiled multi-run paragraph. */
data class NveTextRun(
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

/** `nve.text_input` state. */
data class NveInput(
    val value: String,
    val placeholder: String,
    val secure: Boolean,
    val multiline: Boolean,
    val readOnly: Boolean,
    val inputKind: Int,
    val inputMode: Int = NveTables.Values.InputMode.TEXT,
    val autofill: Int? = null,
    val maxLength: Int = 0,
)

/** Published ABI v9 top-layer overlay descriptor in viewport dp coordinates. */
data class NveOverlay(
    val id: Int,
    val x: Float,
    val y: Float,
    val width: Float,
    val height: Float,
    val flags: Int,
    val layer: Int,
    /** RGBA8888 backdrop the scrim paints (`NveOverlayItem::backdrop_color`). */
    val backdropColor: Int,
) {
    val isModal: Boolean get() = (flags and NveRuntimeAbi.OVERLAY_FLAG_MODAL) != 0
    val hasBackdropScrim: Boolean get() = (flags and NveRuntimeAbi.OVERLAY_FLAG_BACKDROP_SCRIM) != 0
    val lightDismiss: Boolean get() = (flags and NveRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS) != 0
}

/** `nve.accessibility` + `nve.interaction` + `nve.debug_id` semantics. */
data class NveSemantics(
    val role: Int? = null,
    val label: String = "",
    val hint: String = "",
    val testId: String = "",
    val hidden: Boolean = false,
    val disabled: Boolean = false,
)

/** An image source copied out of the frame (resources die at scene release). */
sealed interface NveImage {
    data class Url(val url: String) : NveImage

    class Encoded(val bytes: ByteArray) : NveImage
}

/** One node with its rect relative to its parent (scroll content is unscrolled), in dp. */
data class NveNode(
    val id: Int,
    val kind: NveNodeKind,
    val x: Float,
    val y: Float,
    val width: Float,
    val height: Float,
    val box: NveBox,
    val semantics: NveSemantics,
    val pressable: Boolean,
    val children: List<Int>,
    val text: String = "",
    val textStyle: NveTextStyle = NveTextStyle(),
    val runs: List<NveTextRun> = emptyList(),
    val input: NveInput? = null,
    val image: NveImage? = null,
    val imageFit: Int = NveTables.Values.ImageFit.COVER,
    val imageResource: Int = 0,
    val drawList: ByteArray? = null,
    val drawListResource: Int = 0,
    /** `nve.res.svg_picture` bytes of an `nve.svg` node, its resource id, and packed RGBA tint. */
    val svg: ByteArray? = null,
    val svgResource: Int = 0,
    val svgTint: Int? = null,
    /** `nve.scroll.axes` (`NveTables.Values.ScrollAxes`) of a scroll container. */
    val scrollAxes: Int = NveTables.Values.ScrollAxes.NONE,
    /** `nve.scroll.overscroll_behavior_{x,y}` (`NveTables.Values.OverscrollBehavior`). */
    val overscrollBehaviorX: Int = NveTables.Values.OverscrollBehavior.AUTO,
    val overscrollBehaviorY: Int = NveTables.Values.OverscrollBehavior.AUTO,
    /** `nve.scroll.requested_scroll_seq` token for repeat-jump keying. */
    val requestedScrollSeq: Int = 0,
    /** Runtime scroll offset (dp, `scroll_offsets`) of a scroll container; `(0, 0)` when not scrolled. */
    val scrollOffset: NveScrollOffset = NveScrollOffset.ZERO,
    /** Precomputed scroll content extent (dp) for `SCROLL` nodes so `NveScrollContainer` reads only its own slot. */
    val scrollContentWidth: Float = width,
    val scrollContentHeight: Float = height,
) {
    val scrollsHorizontally: Boolean
        get() = scrollAxes == NveTables.Values.ScrollAxes.HORIZONTAL || scrollAxes == NveTables.Values.ScrollAxes.BOTH
    val scrollsVertically: Boolean
        get() = scrollAxes == NveTables.Values.ScrollAxes.VERTICAL || scrollAxes == NveTables.Values.ScrollAxes.BOTH
}

/**
 * Composition state of one runtime surface, updated in place by [NveSceneCapture] in O(changed).
 *
 * Every node lives in its own [MutableState] slot: a frame writes only the slots of nodes it
 * rebuilt, so only their composables recompose (each `NveNodeContent` reads just its own slot;
 * this holder is one stable instance, so unchanged nodes skip). Also keeps the reverse index
 * `resource id -> node ids` that lets a frame's `dirty_resources` rebuild clean nodes bound to
 * rewritten resources, and the set of containers with a published scroll offset.
 */
@Stable
class NveSceneState {
    /** Last applied frame (`0`: none yet, the next frame reconciles everything). Not observable. */
    var frameId: Long = 0L
        private set

    /** Scene epoch: a new one re-keys every node, so no remembered state survives into it. */
    var sceneEpoch: Int by mutableIntStateOf(0)
        private set

    var rootBox: NveBox by mutableStateOf(NveBox())
        private set

    var rootChildren: List<Int> by mutableStateOf(emptyList())
        private set

    var overlays: List<NveOverlay> by mutableStateOf(emptyList())
        private set

    /** The `topmost_modal` scene fact: everything beneath it is inert (`0`: no modal open). */
    var topmostModal: Int by mutableIntStateOf(0)
        private set

    /** The `close_target` scene fact: Back / `Escape` closes an overlay iff it is non-zero. */
    var closeTarget: Int by mutableIntStateOf(0)
        private set

    /**
     * The last frame's overlay snapshot (valid after the frame is released): the press check
     * ([OverlaySlab.pressOutcome]) every pointer DOWN runs against, on the owner (main) thread.
     */
    internal var overlaySlab: OverlaySlab? = null
        private set

    private val slots = HashMap<Int, MutableState<NveNode>>()
    private val users = HashMap<Int, HashSet<Int>>()
    private var scrolled: Set<Int> = emptySet()

    /** Live node ids (not observable; for tests and tooling). */
    val ids: Set<Int> get() = slots.keys

    val size: Int get() = slots.size

    /** Current node [id] (an observable read: the caller recomposes when that node changes). */
    operator fun get(id: Int): NveNode? = slots[id]?.value

    /** Node [id]'s slot, read by its composable only. */
    internal fun slot(id: Int): State<NveNode>? = slots[id]

    /** Ids of nodes bound to resource [resourceId] (image source or draw list). */
    internal fun usersOf(resourceId: Int): Set<Int> = users[resourceId] ?: emptySet()

    internal fun put(n: NveNode) {
        val slot = slots[n.id]
        val old = slot?.value
        if (slot == null) slots[n.id] = mutableStateOf(n) else slot.value = n
        rebind(old?.imageResource ?: 0, n.imageResource, n.id)
        rebind(old?.drawListResource ?: 0, n.drawListResource, n.id)
        rebind(old?.svgResource ?: 0, n.svgResource, n.id)
    }

    internal fun remove(id: Int) {
        val old = slots.remove(id)?.value ?: return
        rebind(old.imageResource, 0, id)
        rebind(old.drawListResource, 0, id)
        rebind(old.svgResource, 0, id)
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
        setOverlays(emptyList(), slab = null, topmostModal = 0, closeTarget = 0)
    }

    internal fun setRoot(box: NveBox, children: List<Int>) {
        rootBox = box
        rootChildren = children
    }

    internal fun setOverlays(next: List<NveOverlay>, slab: OverlaySlab?, topmostModal: Int, closeTarget: Int) {
        if (overlays != next) overlays = next
        overlaySlab = slab
        this.topmostModal = topmostModal
        this.closeTarget = closeTarget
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
            val offset = NveScrollOffset(s.scrollX(id), s.scrollY(id))
            if (n.scrollOffset != offset) put(n.copy(scrollOffset = offset))
        }
        for (id in scrolled) {
            if (id in now) continue
            val n = this[id] ?: continue
            if (n.scrollOffset != NveScrollOffset.ZERO) put(n.copy(scrollOffset = NveScrollOffset.ZERO))
        }
        scrolled = now
    }

    private fun rebind(old: Int, new: Int, id: Int) {
        if (old == new) return
        if (old != 0) users[old]?.let { if (it.remove(id) && it.isEmpty()) users.remove(old) }
        if (new != 0) users.getOrPut(new) { HashSet(2) }.add(id)
    }
}

/** A runtime scroll position in dp. */
data class NveScrollOffset(val x: Float, val y: Float) {
    companion object {
        val ZERO = NveScrollOffset(0f, 0f)
    }
}

/** Resource wire bytes of the frame being captured (`null` when the id is not live). */
fun interface NveResourceLookup {
    fun resource(id: Int): NveResource?
}

class NveResource(val kind: Key64, val bytes: ByteBuffer)
