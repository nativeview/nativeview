package io.github.nativeview.compose

import androidx.compose.foundation.MutatePriority
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollDispatcher
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeUp
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.FieldKind
import io.github.nativeview.host.FieldSpec
import io.github.nativeview.host.Key64
import io.github.nativeview.host.OptEncoding
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** People scroll a container, and frames of the runtime arrive meanwhile. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvScrollFollowComposeTest {
    @get:Rule
    val compose = createComposeRule()

    /** A leaf in the list that passes on what a finger does to it. */
    private class Finger : NvComposeNativeViewComponent {
        val dispatcher = NestedScrollDispatcher()
        override val tableKey: Key64 = Key64.of("test.finger")

        @Immutable
        private object Here : NvComponentSnapshot

        override fun capture(
            scene: SceneReader, table: TableReader, nodeIndex: Int, resources: NvResourceLookup,
            prev: NvComponentSnapshot?, reusable: (Int) -> Boolean,
        ): NvComponentSnapshot = Here

        @Composable
        override fun Content(node: NvNode, snapshot: NvComponentSnapshot, modifier: Modifier, children: @Composable () -> Unit) {
            Box(modifier.nestedScroll(object : NestedScrollConnection {}, dispatcher))
        }
    }

    private val finger = Finger()
    private val scene = TestScene(capacity = 8).node(2, 1, 0f, 0f, 200f, 200f).node(3, 2, 0f, 0f, 200f, 9_000f).node(4, 3, 0f, 0f, 200f, 50f)
    private val list = scene.id(2)
    private val host = FakeRuntimeHost(scene)
    private val controller = NvSurfaceController(host, NvComposeComponentRegistry().register(finger))
    private lateinit var scope: CoroutineScope
    private var hold: Job? = null

    /** Runs once, when a frame is composed and its effects are not done yet. */
    private var beforeEffects: (() -> Unit)? = null

    private val live get() = controller.scene.liveScrollStates.get(list)!!
    private val at get() = live.down.value

    @Before
    fun show() {
        scene.set(scene.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
        scene.set(scene.table(finger.tableKey, 1), 4, FieldSpec(0, 0, 32, FieldKind.U32, OptEncoding.REQUIRED, FieldSpec.NO_WORD, FieldSpec.NO_WORD, false), 1)
        // The app answers each step with a frame, in which the list is where it was told to be.
        host.onSend = { ev ->
            if (ev.isEvent(NvAbi.TABLE_SCROLL, NvAbi.SCROLL_EVENT_SCROLL)) frame(ev.payloadF32(0, 1))
        }
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent {
            scope = rememberCoroutineScope()
            NvSurface(controller, Modifier.size(200.dp, 200.dp))
            val place = controller.scene[list]?.scrollOffset
            SideEffect {
                if (place != null) beforeEffects?.also { beforeEffects = null }?.invoke()
            }
        }
        compose.waitForIdle()
        compose.mainClock.autoAdvance = false
    }

    /** A frame in which the runtime has the list at [y]. */
    private fun frame(y: Float, request: Int = 0) {
        scene.set(scene.table(NvTables.Scroll.KEY, NvTables.Scroll.WORDS), 2, NvTables.Scroll.REQUESTED_SCROLL_SEQ, request)
        scene.scroll(2, 0f, y)
        scene.dirty = intArrayOf(2)
        controller.render()
    }

    private fun press() = compose.runOnUiThread {
        hold = scope.launch { live.down.scroll(MutatePriority.UserInput) { awaitCancellation() } }
    }

    private fun release() = compose.runOnUiThread { hold?.cancel() }

    /** The finger moves the content by [dy]. */
    private fun move(dy: Float) {
        live.down.dispatchRawDelta(dy)
        finger.dispatcher.dispatchPostScroll(Offset(0f, -dy), Offset.Zero, NestedScrollSource.UserInput)
    }

    private fun composeOnce() = compose.mainClock.advanceTimeByFrame()

    private val told get() = host.scrolls.map { it.third }

    /** The device is slow: people are further already when the effects of a frame run. It is an answer to what they did before. */
    @Test
    fun aLateFrameDoesNotMovePeopleBack() {
        for (isReleased in listOf(false, true)) {
            press()
            composeOnce()
            val start = at
            host.scrolls.clear()
            compose.runOnUiThread { move(40f) }
            beforeEffects = {
                move(40f)
                if (isReleased) hold?.cancel()
            }
            composeOnce()
            assertEquals("the hook ran", null, beforeEffects)
            assertEquals("released: $isReleased", start + 80, at)
            repeat(5) { composeOnce() }
            assertEquals("released: $isReleased", start + 80, at)
            assertEquals("released: $isReleased", listOf(start + 40f, start + 80f), told)
            release()
            repeat(5) { composeOnce() }
        }
    }

    /** The focus is scrolled into sight, or the content gets shorter, with a finger on the list. The finger goes on from there. */
    @Test
    fun aPlaceThatTheRuntimeChoosesIsShownWhilePeopleScroll() {
        press()
        composeOnce()
        compose.runOnUiThread { move(400f) }
        repeat(2) { composeOnce() }
        for (place in listOf(100f, 390f, 2_000f, 0f)) {
            compose.runOnUiThread { frame(place) }
            repeat(2) { composeOnce() }
            assertEquals(place.toInt(), at)
            host.scrolls.clear()
            compose.runOnUiThread { move(10f) }
            repeat(2) { composeOnce() }
            assertEquals(place.toInt() + 10, at)
            assertEquals(listOf(place + 10f), told)
        }
        release()
    }

    /** The finger moves on after the runtime has moved the list, and before that is on the screen. Neither of them is lost. */
    @Test
    fun aStepOnTheWayToAPlaceIsNotLost() {
        press()
        composeOnce()
        compose.runOnUiThread { move(400f) }
        repeat(2) { composeOnce() }
        host.scrolls.clear()
        beforeEffects = { move(10f) }
        compose.runOnUiThread { frame(700f) }
        repeat(4) { composeOnce() }
        assertEquals("the hook ran", null, beforeEffects)
        assertEquals(710, at)
        assertEquals("the runtime is where the list is", 710f, told.last())
        assertEquals("the runtime is never taken back", emptyList<Float>(), told.filter { it < 700f })
        release()
    }

    /** A real finger throws the list. Returns once it is on its way. */
    private fun fling() {
        compose.onRoot().performTouchInput { swipeUp(startY = 190.dp.toPx(), endY = 40.dp.toPx(), durationMillis = 60) }
        repeat(3) { composeOnce() }
    }

    private fun rest() = repeat(400) { composeOnce() }

    /** Rows above the ones that people see turn out to be larger. The list moves by as much, and people see it go on. */
    @Test
    fun aFlingGoesOnFromWhereTheRuntimeMovesIt() {
        fling()
        rest()
        val alone = at
        assertTrue("$alone", alone > 400)
        compose.runOnUiThread { frame(0f) }
        repeat(2) { composeOnce() }
        assertEquals(0, at)
        fling()
        val shift = 300
        val moved = at + shift
        host.scrolls.clear()
        compose.runOnUiThread { frame(moved.toFloat()) }
        assertEquals("it is there at once", moved, at)
        rest()
        assertEquals((alone + shift).toFloat(), at.toFloat(), alone * 0.05f)
        val steps = listOf(moved.toFloat()) + told
        assertTrue("it never goes back: $steps", steps.zipWithNext().all { (a, b) -> b > a })
        assertEquals("the runtime is where the list is", at.toFloat(), told.last())
    }

    /** People tap the tab of a list that still moves. It goes there and stays, and the app knows. */
    @Test
    fun aRequestOfTheAppEndsAFling() {
        for ((request, place) in listOf(0f, 70f, 5_000f).withIndex()) {
            fling()
            val before = at
            composeOnce()
            assertTrue("it moves: $before", at > before)
            host.scrolls.clear()
            compose.runOnUiThread { frame(place, request + 1) }
            assertEquals(place.toInt(), at)
            rest()
            assertEquals(place.toInt(), at)
            assertEquals(emptyList<Float>(), told)
        }
    }

    /** The content above gets shorter than the place. The list comes back with it, and nobody is told what the runtime said. */
    @Test
    fun shorterContentTakesTheListAlong() {
        compose.runOnUiThread { frame(8_800f) }
        repeat(2) { composeOnce() }
        assertEquals(8_800, at)
        host.scrolls.clear()
        compose.runOnUiThread {
            scene.node(3, 2, 0f, 0f, 200f, 600f)
            frame(400f)
            scene.dirty = intArrayOf(2, 3)
            controller.render()
        }
        repeat(4) { composeOnce() }
        assertEquals(400, at)
        assertEquals(emptyList<Float>(), told)
    }

    /** What an app asks for is shown, whoever holds the list. */
    @Test
    fun aRequestIsShownWhenNobodyScrolls() {
        for ((request, place) in listOf(300f, 20f, 20f, 0f).withIndex()) {
            compose.runOnUiThread { frame(place, request + 1) }
            repeat(2) { composeOnce() }
            assertEquals(place.toInt(), at)
            assertEquals("the app knows", emptyList<Float>(), told)
        }
    }
}
