package io.github.nativeview.compose

import androidx.compose.foundation.MutatePriority
import androidx.compose.foundation.ScrollState
import io.github.nativeview.host.PackedSceneBuilder
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield
import kotlinx.coroutines.MainScope
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * Unit tests for [computeComposeKeyboardReveal] and [runComposeRevealWorker]:
 * 1. 2x scaled ancestor (`originY = 0f` and centered `originY = 0.5f`) converting surface-space
 *    keyboard occlusion accurately into scrollport local scroll units.
 * 2. Sticky descendants ([NvStickyState]) re-evaluating sticky displacement at proposed scroll
 *    offsets so pinned occlusion spills cleanly to outer scrollports and the resulting painted
 *    rectangle is actually visible above the reveal limit.
 * 3. Hoisted overlays ([NvSceneState.overlays]) stopping reveal at the overlay boundary.
 * 4. Long-lived conflated reveal worker surviving a user-drag `MutatorMutex` cancellation and
 *    handling a subsequent focus transfer while the IME stays open.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvKeyboardRevealComposeTest {
    private fun lengthPoints(px: Float): Int =
        (java.lang.Float.floatToRawIntBits(px) and NvAbi.LENGTH_TAG_MASK.inv()) or NvAbi.LENGTH_TAG_POINTS

    private fun boxNode(
        id: Int,
        x: Float,
        y: Float,
        w: Float,
        h: Float,
        children: List<Int> = emptyList(),
        kind: NvNodeKind = NvNodeKind.CONTAINER,
        scrollAxes: Int = NvTables.Values.ScrollAxes.NONE,
        scrollContentHeight: Float = h,
        transform: NvTransform? = null,
    ): NvNode = NvNode(
        id = id,
        kind = kind,
        x = x,
        y = y,
        width = w,
        height = h,
        box = NvBox(),
        semantics = NvSemantics(),
        pressable = false,
        children = children,
        scrollAxes = scrollAxes,
        scrollContentHeight = scrollContentHeight,
        transform = transform,
    )

    private fun liveScroll(initialPx: Int = 0): NvLiveScrollState = NvLiveScrollState(
        across = ScrollState(0),
        down = ScrollState(initialPx),
        scrollsH = false,
        scrollsV = true,
        isRtl = false,
        density = 1f,
        fallbackXPx = 0f,
        fallbackYPx = initialPx.toFloat(),
        scope = MainScope(),
    )

    private fun buildStickyScene(frameId: Long, insetTopDp: Float, blockHeightDp: Float): PackedSceneBuilder {
        val b = PackedSceneBuilder(8, frameId, 1)
        b.rect(1, 0f, 0f, 300f, 400f)
        b.node(2, 1, 0f, 0f, 300f, 400f)
        b.node(3, 2, 0f, 0f, 300f, 360f)
        b.node(4, 3, 0f, 0f, 300f, blockHeightDp)
        b.node(5, 4, 0f, 0f, 280f, 40f)
        b.table(NvTables.Scroll.KEY, 1, NvTables.Scroll.WORDS, NvTables.Scroll.DENSE)
            .withDefaults(NvTables.Scroll.defaults())
            .set(2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
            .set(3, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        b.table(NvTables.Visual.KEY, 2, NvTables.Visual.WORDS, NvTables.Visual.DENSE)
            .withDefaults(NvTables.Visual.defaults())
            .set(2, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.SCROLL)
            .set(3, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.SCROLL)
        b.table(NvTables.Layout.KEY, 3, NvTables.Layout.WORDS, NvTables.Layout.DENSE)
            .withDefaults(NvTables.Layout.defaults())
            .set(5, NvTables.Layout.POSITION, NvTables.Values.Position.STICKY)
            .set(5, NvTables.Layout.INSET_TOP, lengthPoints(insetTopDp))
        return b
    }

    @Test
    fun scaledAncestorMapsSurfaceOcclusionIntoLocalScrollUnits() {
        val density = 2f
        val scene = NvSceneState()
        val scale2x = NvTransform(
            translateX = 0f, translateY = 0f,
            scaleX = 1f, scaleY = 2f,
            rotateDeg = 0f, originX = 0f, originY = 0f,
        )
        scene.put(boxNode(2, 0f, 0f, 300f, 200f, children = listOf(3), transform = scale2x))
        scene.put(
            boxNode(
                3, 0f, 0f, 300f, 200f,
                children = listOf(4),
                kind = NvNodeKind.SCROLL,
                scrollAxes = NvTables.Values.ScrollAxes.VERTICAL,
            ),
        )
        scene.put(boxNode(4, 0f, 150f, 280f, 20f))
        scene.setRoot(NvBox(), listOf(2))
        val live = liveScroll(0)
        scene.liveScrollStates.put(3, live)

        val scratch = ComposeRevealScratch()
        val steps = computeComposeKeyboardReveal(
            scene = scene,
            focusedId = 4,
            surfaceHeightDp = 400f,
            keyboardHeightDp = 200f,
            density = density,
            scratch = scratch,
        )
        assertEquals(1, steps)
        assertEquals(live, scratch.states[0])
        assertEquals(148, scratch.targets[0])

        val centered2x = scale2x.copy(originY = 0.5f)
        scene.put(boxNode(2, 0f, 0f, 300f, 200f, children = listOf(3), transform = centered2x))
        val stepsCentered = computeComposeKeyboardReveal(
            scene = scene,
            focusedId = 4,
            surfaceHeightDp = 400f,
            keyboardHeightDp = 200f,
            density = density,
            scratch = scratch,
        )
        assertEquals(1, stepsCentered)
        assertEquals(48, scratch.targets[0])
    }

    @Test
    fun stickyDescendantSpillsPinnedOcclusionAndLeavesPaintedBoxVisible() {
        val density = 1f
        val limitDp = 192f // 400 - 200 - 8

        val r1 = buildStickyScene(1L, insetTopDp = 20f, blockHeightDp = 800f).attach(SceneReader())
        val sticky = NvStickyState()
        sticky.syncScene(r1)

        val outerId = r1.nodeId(2)
        val innerId = r1.nodeId(3)
        val blockId = r1.nodeId(4)
        val fieldId = r1.nodeId(5)

        val scene = NvSceneState()
        scene.put(boxNode(outerId, 0f, 0f, 300f, 400f, listOf(innerId), NvNodeKind.SCROLL, NvTables.Values.ScrollAxes.VERTICAL))
        scene.put(boxNode(innerId, 0f, 0f, 300f, 360f, listOf(blockId), NvNodeKind.SCROLL, NvTables.Values.ScrollAxes.VERTICAL))
        scene.put(boxNode(blockId, 0f, 0f, 300f, 800f, listOf(fieldId)))
        scene.put(boxNode(fieldId, 0f, 0f, 280f, 40f))
        scene.setRoot(NvBox(), listOf(outerId))

        // Case A: top-stuck field (`top: 20dp`, inner sy=200) paints at 20..60dp <= 192dp -> 0 steps.
        scene.liveScrollStates.put(outerId, liveScroll(0))
        scene.liveScrollStates.put(innerId, liveScroll(200))
        sticky.onScroll(innerId, 0f, 200f)
        val scratch = ComposeRevealScratch()
        assertEquals(0, computeComposeKeyboardReveal(scene, fieldId, 400f, 200f, density, sticky, scratch))

        // Case B: fully pinned `top: 260dp` inside inner scrollport (block height 800dp). Scrolling
        // innerId alone does NOT unpin field 5, so innerId is skipped and outerId takes +108px.
        sticky.syncScene(buildStickyScene(2L, insetTopDp = 260f, blockHeightDp = 800f).attach(SceneReader()))
        val outerLiveB = liveScroll(0)
        val innerLiveB = liveScroll(300)
        scene.liveScrollStates.put(outerId, outerLiveB)
        scene.liveScrollStates.put(innerId, innerLiveB)
        sticky.onScroll(innerId, 0f, 300f)

        val stepsB = computeComposeKeyboardReveal(scene, fieldId, 400f, 200f, density, sticky, scratch)
        assertEquals(1, stepsB)
        assertEquals(outerLiveB, scratch.states[0])
        assertEquals(108, scratch.targets[0])

        // Apply plan and assert the actual painted rectangle is now strictly visible above limitDp!
        scene.liveScrollStates.put(outerId, liveScroll(scratch.targets[0]))
        val paintedB = computeComposeNodeSurfaceVerticalBoundsPx(scene, fieldId, density, sticky, scratch)
        assertNotNull(paintedB)
        assertEquals(152f, paintedB!!.first, 0.5f)
        assertTrue("painted bottom ${paintedB.second} must be <= $limitDp", paintedB.second <= limitDp + 0.5f)

        // Case C: partially clamped sticky (`top: 260dp`, block height 620dp -> maxSticky = 580dp).
        // At inner sy=300, sdy=560 (painted 260..300). Scrolling innerId to 408 clamps sdy at 580
        // (painted 172..212, reducing occlusion by 88px), spilling remaining 20px to outerId!
        sticky.syncScene(buildStickyScene(3L, insetTopDp = 260f, blockHeightDp = 620f).attach(SceneReader()))
        scene.put(boxNode(blockId, 0f, 0f, 300f, 620f, listOf(fieldId)))
        val outerLiveC = liveScroll(0)
        val innerLiveC = liveScroll(300)
        scene.liveScrollStates.put(outerId, outerLiveC)
        scene.liveScrollStates.put(innerId, innerLiveC)
        sticky.onScroll(innerId, 0f, 300f)

        val stepsC = computeComposeKeyboardReveal(scene, fieldId, 400f, 200f, density, sticky, scratch)
        assertEquals(2, stepsC)
        assertEquals(innerLiveC, scratch.states[0])
        assertEquals(408, scratch.targets[0])
        assertEquals(outerLiveC, scratch.states[1])
        assertEquals(20, scratch.targets[1])

        // Apply both planned scroll steps and assert actual painted rectangle clears limitDp!
        scene.liveScrollStates.put(innerId, liveScroll(scratch.targets[0]))
        scene.liveScrollStates.put(outerId, liveScroll(scratch.targets[1]))
        val paintedC = computeComposeNodeSurfaceVerticalBoundsPx(scene, fieldId, density, sticky, scratch)
        assertNotNull(paintedC)
        assertEquals(152f, paintedC!!.first, 0.5f)
        assertTrue("painted bottom ${paintedC.second} must be <= $limitDp", paintedC.second <= limitDp + 0.5f)

        // Case D: bounded inner scroll range (height 360dp, content 1000dp -> maxScroll = 640px)
        // with NO available outer scroll (outer content == outer height) and trailing content past
        // the 800dp containing block. At inner sy=300, candidate 408 stays pinned at 260..300,
        // whereas scrolling to the minimal unpin offset 608 reaches painted 152..192 with 0 occlusion!
        sticky.syncScene(buildStickyScene(4L, insetTopDp = 260f, blockHeightDp = 800f).attach(SceneReader()))
        scene.put(boxNode(outerId, 0f, 0f, 300f, 400f, listOf(innerId), NvNodeKind.SCROLL, NvTables.Values.ScrollAxes.VERTICAL, scrollContentHeight = 400f))
        scene.put(boxNode(innerId, 0f, 0f, 300f, 360f, listOf(blockId), NvNodeKind.SCROLL, NvTables.Values.ScrollAxes.VERTICAL, scrollContentHeight = 1000f))
        scene.put(boxNode(blockId, 0f, 0f, 300f, 800f, listOf(fieldId)))
        val outerLiveD = liveScroll(0)
        val innerLiveD = liveScroll(300)
        scene.liveScrollStates.put(outerId, outerLiveD)
        scene.liveScrollStates.put(innerId, innerLiveD)
        sticky.onScroll(innerId, 0f, 300f)

        val stepsD = computeComposeKeyboardReveal(scene, fieldId, 400f, 200f, density, sticky, scratch)
        assertEquals(1, stepsD)
        assertEquals(innerLiveD, scratch.states[0])
        assertEquals(608, scratch.targets[0])

        scene.liveScrollStates.put(innerId, liveScroll(scratch.targets[0]))
        val paintedD = computeComposeNodeSurfaceVerticalBoundsPx(scene, fieldId, density, sticky, scratch)
        assertNotNull(paintedD)
        assertEquals(152f, paintedD!!.first, 0.5f)
        assertEquals(192f, paintedD.second, 0.5f)
    }

    @Test
    fun hoistedOverlayStopsRevealAtOverlayBoundary() {
        val scene = NvSceneState()
        scene.put(boxNode(2, 0f, 0f, 300f, 400f, emptyList(), NvNodeKind.SCROLL, NvTables.Values.ScrollAxes.VERTICAL))
        scene.put(boxNode(10, 0f, 0f, 280f, 300f, listOf(11), NvNodeKind.SCROLL, NvTables.Values.ScrollAxes.VERTICAL))
        scene.put(boxNode(11, 0f, 220f, 240f, 40f))
        scene.setRoot(NvBox(), listOf(2))
        scene.setOverlays(
            listOf(NvOverlay(id = 10, x = 10f, y = 40f, width = 280f, height = 300f, flags = 0, layer = 1, backdropColor = 0)),
            slab = null,
            topmostModal = 0,
            closeTarget = 0,
        )
        scene.liveScrollStates.put(2, liveScroll(0))
        val overlayLive = liveScroll(0)
        scene.liveScrollStates.put(10, overlayLive)

        val scratch = ComposeRevealScratch()
        val steps = computeComposeKeyboardReveal(scene, 11, 400f, 200f, 1f, null, scratch)
        assertEquals(1, steps)
        assertEquals(overlayLive, scratch.states[0])
        assertEquals(108, scratch.targets[0])
    }

    @Test
    fun revealWorkerSurvivesDragInterruptionAndHandlesNextFocusTransfer() = runBlocking {
        val scratch = ComposeRevealScratch()
        val s1 = liveScroll(0)
        val s2 = liveScroll(0)
        val worker = launch { runComposeRevealWorker(scratch) }

        // Hold an active user drag (MutatePriority.UserInput) on s1 so the worker's `scrollTo`
        // throws `CancellationException` from `ScrollState`'s internal `MutatorMutex`.
        val dragAcquired = CompletableDeferred<Unit>()
        val releaseDrag = CompletableDeferred<Unit>()
        val dragJob = launch {
            s1.down.scroll(MutatePriority.UserInput) {
                dragAcquired.complete(Unit)
                releaseDrag.await()
            }
        }
        dragAcquired.await()

        scratch.clearSteps()
        scratch.addStep(s1, 100)
        scratch.publishPlan()
        repeat(4) { yield() }

        // Worker MUST still be alive after MutatorMutex aborted s1.scrollTo!
        assertTrue("reveal worker must survive user-drag MutatorMutex cancellation", worker.isActive)
        releaseDrag.complete(Unit)
        dragJob.join()

        // Subsequent focus transfer while IME stays open publishes a new plan to the same worker.
        scratch.clearSteps()
        scratch.addStep(s2, 148)
        scratch.publishPlan()
        repeat(4) { yield() }

        assertTrue("reveal worker must remain active for subsequent IME frames", worker.isActive)
        assertEquals(148, s2.down.value)

        scratch.signal.close()
        worker.cancel()
    }
}
