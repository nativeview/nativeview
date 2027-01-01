package io.github.nativeview.android

import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.FieldSpec
import io.github.nativeview.host.Key64
import io.github.nativeview.host.PackedSceneBuilder
import io.github.nativeview.host.PackedTable
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import java.nio.ByteBuffer

/**
 * Packed runtime frames for JVM tests over [PackedSceneBuilder] (the JNI layout, incl. the sparse
 * row index): tables keep their real storage (dense core tables have no owners). Node index `i`
 * has `NodeId = 1 << 24 | i`; index 1 is the root.
 */
class TestScene(capacity: Int = 16, var frameId: Long = 1L, var epoch: Int = 0) {
    private val builder = PackedSceneBuilder(capacity, frameId, epoch)
    private val tables = LinkedHashMap<Key64, PackedTable>()
    val removed = ArrayList<Int>()
    /** Resource ids (re)defined on this frame (`dirty_resources`, kept ascending). */
    val dirtyResources = ArrayList<Int>()
    /** Content-dirty node indexes (`null`: every live non-root node). */
    var dirty: IntArray? = null
    /** Geometry-only node indexes (`moved_indices`). */
    var moved = IntArray(0)
    private val scrolls = ArrayList<Triple<Int, Float, Float>>()

    fun id(index: Int): Int = builder.nodeId(index)

    fun node(index: Int, parent: Int, x: Float, y: Float, w: Float, h: Float): TestScene {
        builder.node(index, parent, x, y, w, h)
        return this
    }

    fun inline(index: Int): TestScene {
        builder.inline(index)
        return this
    }

    fun paragraph(ownerIndex: Int, vararg runs: PackedSceneBuilder.RunSpec): TestScene {
        builder.paragraph(ownerIndex, *runs)
        return this
    }

    /** Marks the last paragraph as a `text-overflow` cut of [fullText] (its logical text). */
    fun truncatedFrom(fullText: String): TestScene {
        builder.truncatedFrom(fullText)
        return this
    }

    /** Sets `NvNodeRow.primary_slot` for node [index] (matching Rust `NodeStore` realization priority). */
    fun primary(index: Int, slot: Int): TestScene {
        builder.primary(index, slot)
        return this
    }

    /** Sets the `layout_direction` scene fact of node [index] (`NvRuntimeAbi.LAYOUT_DIR_*`). */
    fun layoutDirection(index: Int, dir: Int): TestScene {
        builder.layoutDirection(index, dir)
        return this
    }

    /** Sets the `color_scheme` scene fact (`NvRuntimeAbi.COLOR_SCHEME_*`). */
    fun colorScheme(scheme: Int): TestScene {
        builder.colorScheme(scheme)
        return this
    }

    /** The table with [key], using core descriptor density or sparse storage for module tables. */
    fun table(
        key: Key64,
        words: Int,
        dense: Boolean = NvTables.all().firstOrNull { it.key == key }?.dense ?: false,
    ): PackedTable = tables.getOrPut(key) {
        builder.table(key, tables.size, words, dense)
    }

    fun set(t: PackedTable, index: Int, f: FieldSpec, bits: Int): TestScene {
        t.set(index, f, bits)
        return this
    }

    fun set(t: PackedTable, index: Int, f: FieldSpec, value: Float): TestScene {
        t.set(index, f, value)
        return this
    }

    fun set(t: PackedTable, index: Int, f: FieldSpec, value: String): TestScene {
        t.set(index, f, value)
        return this
    }

    fun setEvents(t: PackedTable, index: Int, eventsWord: Int, eventMask: Int): TestScene {
        t.setEvents(index, eventsWord, eventMask)
        return this
    }

    /** Where the runtime has container [index], from now on (the first time in ascending index order). */
    fun scroll(index: Int, x: Float, y: Float): TestScene {
        val at = scrolls.indexOfFirst { it.first == index }
        if (at < 0) scrolls.add(Triple(index, x, y)) else scrolls[at] = Triple(index, x, y)
        return this
    }

    /** Appends an open top-layer overlay (`NvOverlayItem`) targeting [index]. */
    fun overlay(
        index: Int,
        x: Float,
        y: Float,
        w: Float,
        h: Float,
        flags: Int = 0,
        layer: Int = 1,
        anchor: Int = 0,
    ): TestScene {
        builder.overlay(index, x, y, w, h, flags, layer, PackedSceneBuilder.DEFAULT_BACKDROP_COLOR, anchor)
        return this
    }

    /** Marks [index] a closed (HIDDEN) overlay root in the `top_layer_states` fact. */
    fun hiddenOverlay(index: Int): TestScene {
        builder.hiddenOverlay(index)
        return this
    }

    /** The `focus_target` / `focus_moves` scene facts: the engine gave [index] the focus; odd [moves]: it asked for it. */
    fun focusMove(index: Int, moves: Int): TestScene {
        builder.focusMove(index, moves)
        return this
    }

    /** The `box_kinds` fact of node `index` (`NvRuntimeAbi.BOX_KIND_*`). */
    fun boxKind(index: Int, kind: Int): TestScene {
        builder.boxKind(index, kind)
        return this
    }

    /** The `close_target` / `topmost_modal` scene facts (node indices, `0`: none). */
    fun facts(closeTarget: Int, topmostModal: Int, backHandler: Boolean = false): TestScene {
        builder.closeTarget(closeTarget).topmostModal(topmostModal).backHandler(backHandler)
        return this
    }

    /** The `focusable` scene fact of [index]: `NvRuntimeAbi.FOCUSABLE_*`. */
    @JvmOverloads
    fun focusable(index: Int, kind: Int = NvRuntimeAbi.FOCUSABLE_HOST_MARK): TestScene {
        builder.focusable(index, kind)
        return this
    }

    fun build(): Pair<LongArray, Array<ByteBuffer?>> {
        builder.frame(frameId, epoch)
        dirty?.let { builder.dirty(*it) }
        builder.moved(*moved)
        builder.removed(*removed.toIntArray())
        builder.dirtyResources(*dirtyResources.sorted().toIntArray())
        builder.clearScrolls()
        for ((index, x, y) in scrolls) builder.scroll(id(index), x, y)
        @Suppress("UNCHECKED_CAST")
        return builder.header() to (builder.slabs() as Array<ByteBuffer?>)
    }

    fun reader(): SceneReader {
        val (h, s) = build()
        return SceneReader().attach(h, s)
    }

    /** The raw id of the deepest node at a point of the surface, as the runtime finds it (without transforms and scrolling). */
    fun hitTest(x: Float, y: Float): Int {
        val s = reader()
        val overlays = s.overlays()
        fun under(node: Int, x: Float, y: Float): Int {
            val index = s.resolve(node)
            for (k in s.childCount(index) - 1 downTo 0) {
                val child = s.childId(index, k)
                val i = s.resolve(child)
                if (overlays.find(child) >= 0 || x < s.x(i) || y < s.y(i) || x >= s.x(i) + s.width(i) || y >= s.y(i) + s.height(i)) continue
                return under(child, x - s.x(i), y - s.y(i))
            }
            return node
        }
        for (i in overlays.count() - 1 downTo 0) {
            val left = overlays.x(i)
            val top = overlays.y(i)
            if (x >= left && y >= top && x < left + overlays.width(i) && y < top + overlays.height(i)) {
                return under(overlays.nodeId(i), x - left, y - top)
            }
        }
        return under(id(1), x, y)
    }
}

/** True when this `NV0V` v2 batch holds `(table, event)` at [index]. */
fun EventRingReader.isEvent(table: Key64, event: Int, index: Int = 0): Boolean =
    count() > index && table(index) == table && event(index) == event
