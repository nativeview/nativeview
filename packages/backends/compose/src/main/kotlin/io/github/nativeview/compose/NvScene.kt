package io.github.nativeview.compose

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.BoxBorders
import io.github.nativeview.host.DecorationStroke
import io.github.nativeview.host.FontSettings
import io.github.nativeview.host.Key64
import io.github.nativeview.host.OptionList
import io.github.nativeview.host.OverlaySlab
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.SharedTransitions
import io.github.nativeview.host.generated.NvBoxShadowsView
import io.github.nativeview.host.generated.NvFilterListView
import io.github.nativeview.host.generated.NvMaskImageView
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import java.nio.ByteBuffer

/** How a node is realized, from the tables it carries (shared with every Java / Kotlin host). */
typealias NvNodeKind = SceneSemantics.Kind

/** Structural-equality immutable wrapper for validated `nv.res.box_shape` bytes. */
@Immutable
class NvBoxShape(val bytes: ByteArray) {
    override fun equals(other: Any?): Boolean = this === other || (other is NvBoxShape && bytes.contentEquals(other.bytes))
    override fun hashCode(): Int = bytes.contentHashCode()
}

/** `nv.visual` box paint (`RGBA8888` colors, dp lengths). */
data class NvBox(
    val background: Int = 0,
    val backgroundFill: BackgroundFill? = null,
    val backgroundFillResId: Int = 0,
    val borderColor: Int = 0,
    val borderWidth: Float = 0f,
    val borderStyle: Int = NvTables.Values.BorderStyle.SOLID,
    val borderCornerJoin: Int = NvTables.Values.BorderCornerJoin.FLAT_CLIP,
    val boxBorders: BoxBorders? = null,
    val boxBordersResId: Int = 0,
    val isRtl: Boolean = false,
    val radius: Float = 0f,
    val continuousCorners: Boolean = false,
    val clipsOverflow: Boolean = false,
    val clipPath: NvBoxShape? = null,
    val clipPathResId: Int = 0,
    val borderShape: NvBoxShape? = null,
    val borderShapeResId: Int = 0,
    val boxShadows: NvBoxShadowsView? = null,
    val boxShadowsResId: Int = 0,
    val filter: NvFilterListView? = null,
    val filterResId: Int = 0,
    val backdropFilter: NvFilterListView? = null,
    val backdropFilterResId: Int = 0,
    val mixBlendMode: Int = NvTables.Values.BlendMode.NORMAL,
    val maskImage: NvMaskImageView? = null,
    val maskImageResId: Int = 0,
    val outlineColor: Int = 0,
    val outlineWidth: Float = 0f,
    val outlineOffset: Float = 0f,
    val outlineStyle: Int = NvTables.Values.BorderStyle.SOLID,
    val opacity: Float = 1f,
    val zIndex: Int = 0,
    val visible: Boolean = true,
    /** Local declaration, retained so a nested provider change can invalidate native descendants. */
    val colorSchemeHint: Int = NvTables.Values.ColorSchemeHint.AUTO,
) {
    /** Every resource this box was captured from (`0`: unset): rewriting one rebuilds the node. */
    internal inline fun forEachResourceId(use: (Int) -> Unit) {
        use(clipPathResId)
        use(backgroundFillResId)
        use(borderShapeResId)
        use(boxShadowsResId)
        use(boxBordersResId)
        use(filterResId)
        use(backdropFilterResId)
        use(maskImageResId)
    }
}

/** Inherited `nv.typography` text style (resolved by [SceneSemantics.TextStyle]). */
data class NvTextStyle(
    val color: Int = SceneSemantics.DEFAULT_COLOR,
    val fontSize: Float = SceneSemantics.DEFAULT_FONT_SIZE,
    val fontWeight: Int = SceneSemantics.DEFAULT_FONT_WEIGHT,
    val italic: Boolean = false,
    val align: Int = NvTables.Values.TextAlign.START,
    val baseDirection: Int = NvRuntimeAbi.BASE_DIR_AUTO,
    val fontFamily: String = "",
    val fontFamilyResId: Int = 0,
    val userSelect: Int = NvTables.Values.UserSelect.AUTO,
    val letterSpacing: Float = 0f,
    val fontVariations: FontSettings? = null,
    val fontVariationsResId: Int = 0,
    val fontFeatures: FontSettings? = null,
    val fontFeaturesResId: Int = 0,
    val decoration: Int = 0,
    val decorationStyle: Int = NvTables.Values.TextDecorationStyle.SOLID,
)

/**
 * What a run says about its lines: a packed [color] (`null` = that of the text), and a [thickness]
 * and an [underlineOffset] in logical points (`NaN` = the host's own).
 */
data class NvTextLine(val color: Int? = null, val thickness: Float = Float.NaN, val underlineOffset: Float = Float.NaN) {
    companion object { val Auto = NvTextLine() }
}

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
    val fontFamilyResId: Int = 0,
    val fontVariations: FontSettings? = null,
    val fontVariationsResId: Int = 0,
    val fontFeatures: FontSettings? = null,
    val fontFeaturesResId: Int = 0,
    /** Core-resolved superscript / subscript baseline shift in dp (positive raises). */
    val baselineShift: Float = 0f,
    val decorationStyle: Int = NvTables.Values.TextDecorationStyle.SOLID,
    val decorationLine: NvTextLine = NvTextLine.Auto,
    /** True when this run reserves space for an inline embedded widget box (`Display::InlineBlock`). */
    val placeholder: Boolean = false,
    val placeholderWidth: Float = 0f,
    val placeholderHeight: Float = 0f,
    val placeholderAlign: Int = 0,
) {
    /** The lines drawn by [nvStyledTextDecorations] instead of by Compose (per-bit). */
    internal val customLines: Int get() {
        var set = 0
        if (decorationLine.color != null) set = set or NvRuntimeAbi.TEXT_DECORATION_SET_COLOR
        if (!decorationLine.thickness.isNaN()) set = set or NvRuntimeAbi.TEXT_DECORATION_SET_THICKNESS
        if (!decorationLine.underlineOffset.isNaN()) set = set or NvRuntimeAbi.TEXT_DECORATION_SET_OFFSET
        return DecorationStroke.custom(decoration, decorationStyle, set)
    }

    /** True when this run's background is painted by [nvStyledTextDecorations] below its behind-glyph lines. */
    internal val ownsBackgroundPaint: Boolean get() {
        if (hidden || (background ushr 24) == 0) return false
        val behind = customLines and NvTables.Values.TextDecoration.LINE_THROUGH.inv()
        val lineColor = decorationLine.color ?: color
        return behind != 0 && (lineColor ushr 24) != 0
    }
}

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
    val live: Int? = null,
    val expanded: Int? = null,
    val checked: Int? = null,
    val valueMin: Float? = null,
    val valueMax: Float? = null,
    val valueNow: Float? = null,
    val required: Boolean = false,
    val posInSet: Int = 0,
    val setSize: Int = 0,
    val listItemCount: Int = 0,
    val keyShortcuts: String = "",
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
    /** Raw `InteractionEventSet.PRESS` bit independent of disabled state (for foreground occlusion). */
    val hasPressEvent: Boolean = pressable,
    val focusable: Boolean = false,
    /** The style of the node says how its focus looks ([NvRuntimeAbi.FOCUSABLE_OWN_MARK]). */
    val hasOwnFocusMark: Boolean = false,
    val interactiveActivation: Boolean = pressable,
    val ownDisabled: Boolean = false,
    val pointerEventsNone: Boolean = false,
    val children: List<Int>,
    val text: String = "",
    /** Logical text screen readers get while [text] is a `text-overflow` cut of it (`null` otherwise). */
    val accessibilityText: String? = null,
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
    /** Positive X rebase shift (dp) for RTL scroll containers with negative-X child overflow. */
    val scrollRtlShiftDp: Float = 0f,
    /** `nv.scroll.fading_edge_length` (dp) for scroll edge alpha masks (`0` = disabled). */
    val fadingEdgeLength: Float = 0f,
    /** `nv.scroll.paging`: snaps user scroll settle to nearest viewport page multiple. */
    val scrollPaging: Boolean = false,
    /** `nv.scroll.scroll_snap_axis` (`NvTables.Values.ScrollSnapAxis`). */
    val scrollSnapAxis: Int = NvTables.Values.ScrollSnapAxis.NONE,
    /** `nv.scroll.keyboard_dismiss_mode` (`NvTables.Values.KeyboardDismissMode`). */
    val keyboardDismissMode: Int = NvTables.Values.KeyboardDismissMode.NONE,
    /** Whether this node listens for `NvAbi.SCROLL_EVENT_SNAP`. */
    val wantsScrollSnap: Boolean = false,
    /** Whether this node listens for `NvAbi.SCROLL_EVENT_PREPARE`. */
    val wantsScrollPrepare: Boolean = false,
    /** Resolved per-node layout direction (`NvTables.Values.LayoutDirection`, 0 = LTR, 1 = RTL). */
    val layoutDirection: Int = 0,
    /** Published `nv.transform` (`null`: identity), painted by `nvTransform`. */
    val transform: NvTransform? = null,
    /** Published native `nv.shared_transition.tag` (`null` when absent or `CrossPlatform`). */
    val sharedTransitionTag: String? = null,
    /** Published `nv.shared_transition.role` (`NvTables.Values.SharedTransitionRole`). */
    val sharedTransitionRole: Int = NvTables.Values.SharedTransitionRole.ELEMENT,
) {
    val scrollsHorizontally: Boolean
        get() = scrollAxes == NvTables.Values.ScrollAxes.HORIZONTAL || scrollAxes == NvTables.Values.ScrollAxes.BOTH
    val scrollsVertically: Boolean
        get() = scrollAxes == NvTables.Values.ScrollAxes.VERTICAL || scrollAxes == NvTables.Values.ScrollAxes.BOTH
    val hasScrollSnap: Boolean
        get() = scrollPaging || scrollSnapAxis != NvTables.Values.ScrollSnapAxis.NONE
}

/** Pure-JVM and Android zero-boxing int-keyed sparse map (binary-searched primitive `IntArray`). */
internal class IntObjectSparseMap<V : Any>(initialCapacity: Int = 8) {
    private var keys = IntArray(initialCapacity)
    private var values = arrayOfNulls<Any>(initialCapacity)
    var size: Int = 0
        private set

    private fun binarySearch(key: Int): Int {
        var lo = 0
        var hi = size - 1
        while (lo <= hi) {
            val mid = (lo + hi) ushr 1
            val midKey = keys[mid]
            when {
                midKey < key -> lo = mid + 1
                midKey > key -> hi = mid - 1
                else -> return mid
            }
        }
        return lo.inv()
    }

    @Suppress("UNCHECKED_CAST")
    fun get(key: Int): V? {
        val i = binarySearch(key)
        return if (i >= 0) values[i] as V? else null
    }

    fun keyAt(index: Int): Int = keys[index]

    @Suppress("UNCHECKED_CAST")
    fun valueAt(index: Int): V = values[index] as V

    fun put(key: Int, value: V) {
        val i = binarySearch(key)
        if (i >= 0) {
            values[i] = value
            return
        }
        val ins = i.inv()
        if (size == keys.size) {
            val cap = maxOf(8, keys.size * 2)
            keys = keys.copyOf(cap)
            values = values.copyOf(cap)
        }
        if (ins < size) {
            System.arraycopy(keys, ins, keys, ins + 1, size - ins)
            System.arraycopy(values, ins, values, ins + 1, size - ins)
        }
        keys[ins] = key
        values[ins] = value
        size++
    }

    @Suppress("UNCHECKED_CAST")
    fun remove(key: Int): V? {
        val i = binarySearch(key)
        if (i < 0) return null
        val old = values[i] as V?
        val tail = size - i - 1
        if (tail > 0) {
            System.arraycopy(keys, i + 1, keys, i, tail)
            System.arraycopy(values, i + 1, values, i, tail)
        }
        size--
        values[size] = null
        return old
    }

    fun clear() {
        values.fill(null, 0, size)
        size = 0
    }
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
class NvSceneState(private val host: NvRuntimeHost? = null) {
    /** Last applied frame (`0`: none yet, the next frame reconciles everything). Not observable. */
    var frameId: Long = 0L
        private set

    /** Scene epoch: a new one re-keys every node, so no remembered state survives into it. */
    var sceneEpoch: Int by mutableIntStateOf(0)
        private set

    var rootBox: NvBox by mutableStateOf(NvBox())
        private set

    var rootDisabled: Boolean by mutableStateOf(false)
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

    /** The `color_scheme` scene fact (`NvRuntimeAbi.COLOR_SCHEME_*`): the app's declared appearance. */
    var colorScheme: Int by mutableIntStateOf(NvRuntimeAbi.COLOR_SCHEME_NONE)
        internal set

    /** Active visible native `nv.shared_transition` sources and zoom destination of the latest frame. */
    var sharedTransitions: SharedTransitions.Snapshot by mutableStateOf(SharedTransitions.Snapshot.EMPTY)
        internal set

    /**
     * The last frame's overlay snapshot (valid after the frame is released): the press check
     * ([OverlaySlab.pressOutcome]) every pointer DOWN runs against, on the owner (main) thread.
     */
    internal var overlaySlab: OverlaySlab? = null
        private set

    private val slots = IntObjectSparseMap<MutableState<NvNode>>()
    private val users = HashMap<Int, HashSet<Int>>()
    private var scrolled: Set<Int> = emptySet()
    private var canvasMatrixNodeCount: Int = 0

    /** Live interaction sources for canvas-matrix pressables, keyed by node id (non-observable, zero-boxing). */
    internal val matrixInteractions = IntObjectSparseMap<MutableInteractionSource>()

    /** Live Compose scroll states keyed by scroll container node id (non-observable, zero-boxing). */
    internal val liveScrollStates = IntObjectSparseMap<NvLiveScrollState>()

    /** True when any live node carries a canvas-drawn projective/shear transform (`drawWithContent`). */
    internal val hasCanvasMatrixTransform: Boolean get() = canvasMatrixNodeCount > 0

    /** Live node ids (not observable; for tests and tooling). */
    val ids: Set<Int> get() = buildSet(slots.size) {
        for (i in 0 until slots.size) add(slots.keyAt(i))
    }

    val size: Int get() = slots.size

    /** Current node [id] (an observable read: the caller recomposes when that node changes). */
    operator fun get(id: Int): NvNode? = slots.get(id)?.value

    /** Node [id]'s slot, read by its composable only. */
    internal fun slot(id: Int): State<NvNode>? = slots.get(id)

    /** Ids of nodes bound to resource [resourceId] (pluggable component resources). */
    internal fun usersOf(resourceId: Int): Set<Int> = users[resourceId] ?: emptySet()

    internal fun put(n: NvNode) {
        val slot = slots.get(n.id)
        val old = slot?.value
        if (old?.usesCanvasMatrix() == true) canvasMatrixNodeCount--
        if (n.usesCanvasMatrix()) canvasMatrixNodeCount++
        if (slot == null) slots.put(n.id, mutableStateOf(n)) else slot.value = n
        val request = n.requestedScrollSeq
        if (old != null && request != 0 && request != old.requestedScrollSeq) liveScrollStates.get(n.id)?.endFling()
        rebindResources(old, n, n.id)
    }

    internal fun remove(id: Int) {
        val old = slots.remove(id)?.value ?: return
        if (old.usesCanvasMatrix()) canvasMatrixNodeCount--
        matrixInteractions.remove(id)
        liveScrollStates.remove(id)
        rebindResources(old, null, id)
    }

    /** Drops every node not in [live] (a full reconcile). */
    internal fun retainOnly(live: Set<Int>) {
        if (live.size == slots.size) return
        for (i in slots.size - 1 downTo 0) {
            val id = slots.keyAt(i)
            if (id !in live) remove(id)
        }
    }

    /** A new epoch: fresh slots (no node state may survive into reused ids). */
    internal fun clear() {
        slots.clear()
        users.clear()
        scrolled = emptySet()
        matrixInteractions.clear()
        liveScrollStates.clear()
        canvasMatrixNodeCount = 0
        rootDisabled = false
        setOverlays(emptyList(), slab = null, topmostModal = 0, closeTarget = 0, hasBackHandler = false)
        colorScheme = NvRuntimeAbi.COLOR_SCHEME_NONE
        sharedTransitions = SharedTransitions.Snapshot.EMPTY
    }

    internal fun setRoot(box: NvBox, children: List<Int>, disabled: Boolean = false) {
        rootBox = box
        rootDisabled = disabled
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
            applyScrollOffset(id, s.scrollX(id), s.scrollY(id))
        }
        for (id in scrolled) if (id !in now) applyScrollOffset(id, 0f, 0f)
        scrolled = now
    }

    /** The runtime has container [id] at ([x], [y]). It goes there, unless the frame only repeats what people did. */
    private fun applyScrollOffset(id: Int, x: Float, y: Float) {
        val n = this[id] ?: return
        if (n.scrollOffset.x != x || n.scrollOffset.y != y) put(n.copy(scrollOffset = NvScrollOffset(x, y)))
        val live = liveScrollStates.get(id) ?: return
        if (live.isMoving && host?.hasScrolledTo(id, x, y) == true) return
        live.moveTo(x, y)
    }

    private fun rebindResources(old: NvNode?, next: NvNode?, id: Int) {
        val prevIds = collectResourceIds(old)
        val nextIds = collectResourceIds(next)
        if (prevIds == nextIds) return
        for (resId in prevIds) if (resId !in nextIds) dropUser(resId, id)
        for (resId in nextIds) if (resId !in prevIds) users.getOrPut(resId) { HashSet(2) }.add(id)
    }

    private fun collectResourceIds(n: NvNode?): Set<Int> {
        if (n == null) return emptySet()
        val set = HashSet<Int>(6)
        n.component?.resourceId?.takeIf { it != 0 }?.let { set.add(it) }
        n.component?.secondaryResourceId?.takeIf { it != 0 }?.let { set.add(it) }
        n.box.forEachResourceId { if (it != 0) set.add(it) }
        if (n.textStyle.fontFamilyResId != 0) set.add(n.textStyle.fontFamilyResId)
        if (n.textStyle.fontVariationsResId != 0) set.add(n.textStyle.fontVariationsResId)
        if (n.textStyle.fontFeaturesResId != 0) set.add(n.textStyle.fontFeaturesResId)
        for (r in n.runs) {
            if (r.fontFamilyResId != 0) set.add(r.fontFamilyResId)
            if (r.fontVariationsResId != 0) set.add(r.fontVariationsResId)
            if (r.fontFeaturesResId != 0) set.add(r.fontFeaturesResId)
        }
        return set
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

    /** Borrowed byte buffer of live resource [id] when its kind matches [expectedKind], else `null`. */
    fun bytesOf(id: Int, expectedKind: Key64): ByteBuffer? =
        if (id == 0) null else resource(id)?.takeIf { it.kind == expectedKind }?.bytes

    /** An owned copy of resource [id]'s bytes when it is live and of [expectedKind], else `null`. */
    fun copyOf(id: Int, expectedKind: Key64): NvImmutableBytes? =
        bytesOf(id, expectedKind)?.let { buf -> NvImmutableBytes(ByteArray(buf.remaining()).also { buf.duplicate().get(it) }) }

    /** Reuses [prev] when [prevId] == [resId] and [reusable], else decodes the option-list resource [spec]. */
    fun resolveOptions(prev: List<OptionList.Option>?, prevId: Int, resId: Int, reusable: (Int) -> Boolean, spec: OptionList.Spec): List<OptionList.Option> =
        OptionList.resolveCached(prev, prevId, resId, prev != null && prevId == resId && resId != 0 && reusable(resId), spec) { bytesOf(resId, spec.kind) }

    companion object {
        val EMPTY = NvResourceLookup { null }
    }
}

class NvResource(val kind: Key64, val bytes: ByteBuffer)
