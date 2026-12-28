package io.github.nativeview.compose

import android.util.SparseArray
import android.util.SparseBooleanArray
import androidx.compose.foundation.layout.absoluteOffset
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.zIndex
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.StickyPosition
import io.github.nativeview.host.generated.NvTables
import kotlin.math.roundToInt

/**
 * Per-surface {@code Position::Sticky} state for Jetpack Compose, backed by the single-source
 * {@link StickyPosition} solver.
 *
 * <p>Uses primitive-indexed storage ({@link SparseArray} + {@link SparseBooleanArray} + flat scroll
 * arrays + reusable ancestor scratch) for zero autoboxing on scroll. {@code membershipEpoch} bumps
 * ONLY when sticky node membership actually changes (true set diff, so unchanged frames never
 * recompose non-sticky nodes), while {@code scrollEpoch} is read exclusively inside
 * {@link Modifier.absoluteOffset}'s placement lambda.
 */
internal class NvStickyState {
    private var stickyNodes = SparseBooleanArray()
    private var nextStickyNodes = SparseBooleanArray()
    private val constraints = SparseArray<StickyPosition.Constraint>()
    private var scrollIds = IntArray(8)
    private var scrollXs = FloatArray(8)
    private var scrollYs = FloatArray(8)
    private var scrollLen = 0
    private var ancScratch = IntArray(512)
    private val dfsScratch = StickyPosition.DfsScratch()
    private val membershipEpoch = mutableIntStateOf(0)
    private val scrollEpoch = mutableIntStateOf(0)

    internal val membershipVersion: Int get() = membershipEpoch.intValue

    fun clear() {
        val hadAny = stickyNodes.size() > 0
        stickyNodes.clear()
        constraints.clear()
        scrollLen = 0
        if (hadAny) membershipEpoch.intValue++
        scrollEpoch.intValue++
    }

    /** Refreshes sticky membership, constraints, and scroll offsets from the published scene frame. */
    fun syncScene(s: SceneReader) {
        nextStickyNodes.clear()
        constraints.clear()
        val layout = s.findTable(NvTables.Layout.KEY)
        if (layout != null) {
            val visual = s.findTable(NvTables.Visual.KEY)
            val scroll = s.findTable(NvTables.Scroll.KEY)
            val cap = s.nodeCapacity()
            for (idx in 1 until cap) {
                if (!StickyPosition.isSticky(s, layout, idx)) continue
                val nid = s.nodeId(idx)
                nextStickyNodes.put(nid, true)
                val c = StickyPosition.resolve(s, layout, visual, scroll, idx, dfsScratch)
                if (c != null) constraints.put(nid, c)
            }
        }
        val membershipChanged = !sameMembership(stickyNodes, nextStickyNodes)
        val swap = stickyNodes
        stickyNodes = nextStickyNodes
        nextStickyNodes = swap
        nextStickyNodes.clear()

        scrollLen = 0
        val count = s.scrollCount()
        ensureScrollCapacity(count)
        for (k in 0 until count) {
            val id = s.scrollNodeId(k)
            scrollIds[scrollLen] = id
            scrollXs[scrollLen] = s.scrollX(id)
            scrollYs[scrollLen] = s.scrollY(id)
            scrollLen++
        }
        if (membershipChanged) membershipEpoch.intValue++
        scrollEpoch.intValue++
    }

    /** Synchronous live scroll update (called from {@link NvSurfaceController#scrolled}). */
    fun onScroll(scrollerId: Int, xDp: Float, yDp: Float) {
        for (i in 0 until scrollLen) {
            if (scrollIds[i] == scrollerId) {
                scrollXs[i] = xDp
                scrollYs[i] = yDp
                if (constraints.size() > 0) scrollEpoch.intValue++
                return
            }
        }
        ensureScrollCapacity(scrollLen + 1)
        scrollIds[scrollLen] = scrollerId
        scrollXs[scrollLen] = xDp
        scrollYs[scrollLen] = yDp
        scrollLen++
        if (constraints.size() > 0) scrollEpoch.intValue++
    }

    /** Observable sticky membership for composition (`zIndex` and placement modifier installation). */
    fun isSticky(nodeId: Int): Boolean {
        @Suppress("UNUSED_VARIABLE")
        val tick = membershipEpoch.intValue
        return stickyNodes.get(nodeId, false)
    }

    /** Non-snapshot membership check for pointer hit-testing. */
    fun isStickyUntracked(nodeId: Int): Boolean = stickyNodes.get(nodeId, false)

    /** Evaluates live sticky offset in dp into {@code outXY[0..1]}; reads {@code scrollEpoch}. */
    fun computeOffsetDp(
        nodeId: Int,
        outXY: FloatArray,
        liveScrolls: IntObjectSparseMap<NvLiveScrollState>? = null,
        density: Float = 1f,
    ) {
        @Suppress("UNUSED_VARIABLE")
        val tick = scrollEpoch.intValue
        computeOffsetUntrackedDp(nodeId, outXY, liveScrolls, density)
    }

    /** Non-snapshot outermost-first evaluation for pointer hit-testing ({@link NvMatrixHitTest}). */
    fun computeOffsetUntrackedDp(
        nodeId: Int,
        outXY: FloatArray,
        liveScrolls: IntObjectSparseMap<NvLiveScrollState>? = null,
        density: Float = 1f,
    ) {
        val c = constraints.get(nodeId)
        if (c == null) {
            outXY[0] = 0f
            outXY[1] = 0f
            return
        }
        val scId = c.scrollerId
        val live = liveScrolls?.get(scId)
        val sx: Float
        val sy: Float
        if (live != null && density > 0f) {
            sx = live.xPx() / density
            sy = live.yPx() / density
        } else {
            var fx = 0f
            var fy = 0f
            for (i in 0 until scrollLen) {
                if (scrollIds[i] == scId) { fx = scrollXs[i]; fy = scrollYs[i]; break }
            }
            sx = fx
            sy = fy
        }
        var ancDx = 0f
        var ancDy = 0f
        if (c.parentStickyId != 0) {
            var len = 0
            var ancId = c.parentStickyId
            var steps = 0
            while (ancId != 0 && ancId != nodeId && steps < 512) {
                steps++
                var seen = false
                for (i in 0 until len) if (ancScratch[i] == ancId) { seen = true; break }
                if (seen) break
                val ac = constraints.get(ancId) ?: break
                if (ac.scrollerId != scId) break
                if (len >= ancScratch.size) ancScratch = ancScratch.copyOf(ancScratch.size * 2)
                ancScratch[len++] = ancId
                ancId = ac.parentStickyId
            }
            for (k in len - 1 downTo 0) {
                val ac = constraints.get(ancScratch[k]) ?: continue
                StickyPosition.computeOffset(ac, sx, sy, ancDx, ancDy, outXY)
                ancDx += outXY[0]
                ancDy += outXY[1]
            }
        }
        StickyPosition.computeOffset(c, sx, sy, ancDx, ancDy, outXY)
    }

    private fun ensureScrollCapacity(needed: Int) {
        if (needed <= scrollIds.size) return
        val next = maxOf(needed, scrollIds.size * 2)
        scrollIds = scrollIds.copyOf(next)
        scrollXs = scrollXs.copyOf(next)
        scrollYs = scrollYs.copyOf(next)
    }

    private fun sameMembership(a: SparseBooleanArray, b: SparseBooleanArray): Boolean {
        val n = a.size()
        if (n != b.size()) return false
        for (i in 0 until n) {
            if (a.keyAt(i) != b.keyAt(i)) return false
        }
        return true
    }
}

/**
 * Applies scroll-clamped sticky placement ({@link Modifier.absoluteOffset} in the placement phase,
 * moving both paint and Compose pointer hit-testing with physical X coordinates) and CSS 2.1
 * Appendix E sticky layering above normal-flow siblings at {@code zIndex == 0}.
 */
internal fun Modifier.nvStickyOffset(
    sticky: NvStickyState,
    scene: NvSceneState,
    nodeId: Int,
    nodeZIndex: Int,
): Modifier {
    if (!sticky.isSticky(nodeId)) return this
    val scratch = FloatArray(2)
    val layered = if (nodeZIndex == 0) this.zIndex(0.5f) else this
    return layered.absoluteOffset {
        sticky.computeOffsetDp(nodeId, scratch, scene.liveScrollStates, density)
        IntOffset((scratch[0] * density).roundToInt(), (scratch[1] * density).roundToInt())
    }
}
