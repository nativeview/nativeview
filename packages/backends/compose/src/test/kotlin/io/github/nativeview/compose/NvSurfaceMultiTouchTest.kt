package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.generated.NvAbi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * `NvSurface` multi-touch forwarding under Robolectric: three simultaneous contacts reach the core
 * as untargeted raw touch samples, each with its own stable pointer id; a lifted contact is a
 * `POINTER_UP` of that contact only; a cancelled stream (`ACTION_CANCEL`, which Compose reports as
 * a synthetic consumed release) is a `POINTER_CANCEL` of every remaining contact, never a
 * `POINTER_UP` (which could complete a press).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvSurfaceMultiTouchTest {
    @get:Rule
    val compose = createComposeRule()

    private data class Sample(val event: Int, val id: Int, val buttons: Int)

    @Test
    fun threeContactsKeepTheirIdsAndACancelledStreamCancelsEveryRemainingContact() {
        val host = FakeRuntimeHost(TestScene().node(2, 1, 0f, 0f, 300f, 400f)).apply {
            rawPointerEnabled = true
            rawOutcomeHandler = { 0 }
        }
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(300.dp, 400.dp)) }
        compose.waitForIdle()
        host.rings.clear()

        compose.onRoot().performTouchInput {
            down(0, Offset(20f, 20f))
            down(1, Offset(80f, 20f))
            down(2, Offset(140f, 20f))
            moveBy(1, Offset(5f, 5f))
            up(1)
            cancel()
        }
        compose.waitForIdle()

        val samples = host.rings.flatMap { r ->
            (0 until r.count()).filter { r.isRawPointer(it) }.map { i ->
                assertEquals(NvAbi.POINTER_TYPE_TOUCH, r.pointerType(i))
                assertEquals("untargeted raw sample", 0, r.node(i))
                Sample(r.event(i), r.payloadU32(i, 2), r.pointerButtons(i))
            }
        }
        val ids = samples.filter { it.event == NvAbi.INTERACTION_EVENT_POINTER_DOWN }.map { it.id }
        assertEquals("one down per contact, distinct ids: $samples", 3, ids.distinct().size)
        val (a, b, c) = ids
        assertEquals(
            listOf(
                Sample(NvAbi.INTERACTION_EVENT_POINTER_DOWN, a, 1),
                Sample(NvAbi.INTERACTION_EVENT_POINTER_DOWN, b, 1),
                Sample(NvAbi.INTERACTION_EVENT_POINTER_DOWN, c, 1),
                Sample(NvAbi.INTERACTION_EVENT_POINTER_UP, b, 0),
                Sample(NvAbi.INTERACTION_EVENT_POINTER_CANCEL, a, 0),
                Sample(NvAbi.INTERACTION_EVENT_POINTER_CANCEL, c, 0),
            ),
            samples.filter { it.event != NvAbi.INTERACTION_EVENT_POINTER_MOVE },
        )
        val moves = samples.filter { it.event == NvAbi.INTERACTION_EVENT_POINTER_MOVE }
        assertTrue("contact b moved: $samples", moves.any { it.id == b })
        assertTrue("a pressed contact moves with buttons = 1: $moves", moves.all { it.buttons == 1 })
        val lastSample = samples.indexOfLast { it.event == NvAbi.INTERACTION_EVENT_POINTER_UP }
        assertTrue("b never moves after it lifted", samples.drop(lastSample + 1).none { it.id == b })
    }
}
