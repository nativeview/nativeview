package io.github.nativeview.compose

import io.github.nativeview.host.PackedSceneBuilder
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.ScrollSnap
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Unit tests for {@link NvStickyState} (3-level nested sticky, all-auto intermediate, epoch stability, toggle-off, RTL scroll capture/snap). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvStickyComposeTest {
    private fun lengthPoints(px: Float): Int =
        (java.lang.Float.floatToRawIntBits(px) and NvAbi.LENGTH_TAG_MASK.inv()) or NvAbi.LENGTH_TAG_POINTS

    private fun buildThreeLevelScene(frameId: Long, stickyA: Boolean): PackedSceneBuilder {
        val b = PackedSceneBuilder(12, frameId, 1)
        b.rect(1, 0f, 0f, 300f, 200f)
        b.node(2, 1, 0f, 0f, 300f, 200f)
        b.node(3, 2, 0f, 0f, 300f, 600f)
        b.node(4, 3, 0f, 0f, 300f, 180f) // A (top: 0)
        b.node(5, 4, 0f, 0f, 300f, 160f) // AutoMid (all-auto sticky)
        b.node(6, 5, 0f, 10f, 300f, 120f) // B (top: 20)
        b.node(7, 6, 0f, 20f, 300f, 30f) // C (top: 45)
        b.table(NvTables.Scroll.KEY, 1, NvTables.Scroll.WORDS, NvTables.Scroll.DENSE)
            .withDefaults(NvTables.Scroll.defaults())
            .set(2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        b.table(NvTables.Visual.KEY, 2, NvTables.Visual.WORDS, NvTables.Visual.DENSE)
            .withDefaults(NvTables.Visual.defaults())
            .set(2, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.SCROLL)
        val lt = b.table(NvTables.Layout.KEY, 3, NvTables.Layout.WORDS, NvTables.Layout.DENSE)
            .withDefaults(NvTables.Layout.defaults())
        if (stickyA) {
            lt.set(4, NvTables.Layout.POSITION, NvTables.Values.Position.STICKY)
                .set(4, NvTables.Layout.INSET_TOP, lengthPoints(0f))
                .set(5, NvTables.Layout.POSITION, NvTables.Values.Position.STICKY)
                .set(6, NvTables.Layout.POSITION, NvTables.Values.Position.STICKY)
                .set(6, NvTables.Layout.INSET_TOP, lengthPoints(20f))
                .set(7, NvTables.Layout.POSITION, NvTables.Values.Position.STICKY)
                .set(7, NvTables.Layout.INSET_TOP, lengthPoints(45f))
        } else {
            lt.set(4, NvTables.Layout.POSITION, NvTables.Values.Position.RELATIVE)
        }
        return b
    }

    private fun buildRtlScrollScene(frameId: Long, childX: Float, childW: Float, incrementalMove: Boolean): PackedSceneBuilder {
        val b = PackedSceneBuilder(6, frameId, 1)
        b.rect(1, 0f, 0f, 200f, 100f)
        b.node(2, 1, 0f, 0f, 200f, 100f)
        b.node(3, 2, childX, 0f, childW, 100f)
        b.layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL)
        b.layoutDirection(3, NvRuntimeAbi.LAYOUT_DIR_RTL)
        b.table(NvTables.Scroll.KEY, 1, NvTables.Scroll.WORDS, NvTables.Scroll.DENSE)
            .withDefaults(NvTables.Scroll.defaults())
            .set(2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.HORIZONTAL)
        if (incrementalMove) b.dirty().moved(3)
        return b
    }

    @Test
    fun stickyStateThreeLevelOutermostFirstEpochStabilityAndToggleOff() {
        val b1 = buildThreeLevelScene(1L, stickyA = true)
        val r1 = b1.attach(SceneReader())
        val sticky = NvStickyState()
        sticky.syncScene(r1)
        val v1 = sticky.membershipVersion

        val idA = r1.nodeId(4)
        val idAuto = r1.nodeId(5)
        val idB = r1.nodeId(6)
        val idC = r1.nodeId(7)
        val scrollId = r1.nodeId(2)
        assertTrue(sticky.isSticky(idA))
        assertTrue(sticky.isSticky(idAuto)) // all-auto sticky keeps stacking membership!
        assertTrue(sticky.isSticky(idB))
        assertTrue(sticky.isSticky(idC))

        // Re-syncing identical sticky membership MUST NOT bump membershipVersion (zero spurious recomposition).
        sticky.syncScene(buildThreeLevelScene(2L, stickyA = true).attach(SceneReader()))
        assertEquals(v1, sticky.membershipVersion)

        // Live scroll to sy = 200: A=+200, AutoMid=0, B=+10 (across AutoMid), C=+15 (outermost-first A->B->C).
        val xy = FloatArray(2)
        sticky.onScroll(scrollId, 0f, 200f)
        sticky.computeOffsetDp(idA, xy); assertEquals(200f, xy[1], 1e-4f)
        sticky.computeOffsetDp(idAuto, xy); assertEquals(0f, xy[1], 1e-4f)
        sticky.computeOffsetDp(idB, xy); assertEquals(10f, xy[1], 1e-4f)
        sticky.computeOffsetDp(idC, xy); assertEquals(15f, xy[1], 1e-4f)

        // Clamped at containing block bottom (600 - 180 = 420).
        sticky.onScroll(scrollId, 0f, 500f)
        sticky.computeOffsetDp(idA, xy); assertEquals(420f, xy[1], 1e-4f)

        // Toggle-off bumps membershipVersion and clears sticky membership cleanly.
        sticky.syncScene(buildThreeLevelScene(3L, stickyA = false).attach(SceneReader()))
        assertTrue(sticky.membershipVersion > v1)
        assertFalse(sticky.isSticky(idA))
        sticky.computeOffsetDp(idA, xy); assertEquals(0f, xy[1], 1e-4f)
    }

    @Test
    fun cleanScrollParentUpdatesRtlShiftWhenNegativeOverflowAppearsChangesAndDisappears() {
        val state = NvSceneState()
        val r1 = buildRtlScrollScene(1L, childX = 0f, childW = 200f, incrementalMove = false).attach(SceneReader())
        val scrollId = r1.nodeId(2)
        assertTrue(NvSceneCapture.capture(r1, NvResourceLookup.EMPTY, state))
        assertEquals(0f, state[scrollId]!!.scrollRtlShiftDp, 1e-4f)
        assertEquals(200f, state[scrollId]!!.scrollContentWidth, 1e-4f)

        // Negative overflow appears while parent stays clean (only child moved, zero dirty nodes).
        val r2 = buildRtlScrollScene(2L, childX = -400f, childW = 600f, incrementalMove = true).attach(SceneReader())
        assertEquals(0, r2.dirtyCount())
        assertEquals(1, r2.movedCount())
        assertTrue(NvSceneCapture.capture(r2, NvResourceLookup.EMPTY, state))
        assertEquals(400f, state[scrollId]!!.scrollRtlShiftDp, 1e-4f)
        assertEquals(600f, state[scrollId]!!.scrollContentWidth, 1e-4f)

        // Negative overflow changes while parent stays clean.
        val r3 = buildRtlScrollScene(3L, childX = -250f, childW = 450f, incrementalMove = true).attach(SceneReader())
        assertEquals(0, r3.dirtyCount())
        assertEquals(1, r3.movedCount())
        assertTrue(NvSceneCapture.capture(r3, NvResourceLookup.EMPTY, state))
        assertEquals(250f, state[scrollId]!!.scrollRtlShiftDp, 1e-4f)
        assertEquals(450f, state[scrollId]!!.scrollContentWidth, 1e-4f)

        // Negative overflow disappears while parent stays clean.
        val r4 = buildRtlScrollScene(4L, childX = 0f, childW = 200f, incrementalMove = true).attach(SceneReader())
        assertEquals(0, r4.dirtyCount())
        assertEquals(1, r4.movedCount())
        assertTrue(NvSceneCapture.capture(r4, NvResourceLookup.EMPTY, state))
        assertEquals(0f, state[scrollId]!!.scrollRtlShiftDp, 1e-4f)
        assertEquals(200f, state[scrollId]!!.scrollContentWidth, 1e-4f)
    }

    @Test
    fun rtlScrollSnapSettlesAtNegativeHorizontalOffset() {
        // RTL paging snap settles at -200 instead of clamping to 0.
        val pageSnap = ScrollSnap.resolve2D(
            null, NvTables.Values.ScrollAxes.HORIZONTAL, true,
            -120f, 0f, -180f, 0f, -60f, 0f,
            200f, 100f, 600f, 100f, false, true,
        )
        assertTrue(pageSnap.snappedX)
        assertEquals(-200f, pageSnap.x, 1e-4f)

        // RTL item snap with items at [0..200], [-200..0], [-400..-200] settles at -200 (item 2).
        val cfg = ScrollSnap.Config(
            NvTables.Values.ScrollSnapAxis.X,
            NvTables.Values.ScrollSnapStrictness.MANDATORY,
            0f, 0f, 0f, 0f, true,
            arrayOf(
                ScrollSnap.Item(0f, 0f, 200f, 100f, NvTables.Values.ScrollSnapAlign.START, NvTables.Values.ScrollSnapStop.NORMAL, 0),
                ScrollSnap.Item(-200f, 0f, 200f, 100f, NvTables.Values.ScrollSnapAlign.START, NvTables.Values.ScrollSnapStop.NORMAL, 1),
                ScrollSnap.Item(-400f, 0f, 200f, 100f, NvTables.Values.ScrollSnapAlign.START, NvTables.Values.ScrollSnapStop.NORMAL, 2),
            ),
        )
        val itemSnap = ScrollSnap.resolve2D(
            cfg, NvTables.Values.ScrollAxes.HORIZONTAL, false,
            -50f, 0f, -190f, 0f, -140f, 0f,
            200f, 100f, 600f, 100f, false, true,
        )
        assertTrue(itemSnap.snappedX)
        assertEquals(-200f, itemSnap.x, 1e-4f)
        assertEquals(2, itemSnap.itemIndexPlusOne)
    }
}
