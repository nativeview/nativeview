package io.github.nativeview.modules.context_menu.compose

import android.view.View
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.EventSink
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.generated.NvRuntimeAbi
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.nio.ByteBuffer

/** [MenuScrub] over laid-out rows: the live row under the finger is hovered, and clicked once. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class MenuScrubTest {
    @get:Rule
    val compose = createComposeRule()

    /** Accepts every target, as core does once the finger moved far enough. */
    private class Core : EventSink {
        var row = 0

        override fun send(writer: FrameHost.EventWriter): Int = sendEx(writer, null)

        override fun sendEx(writer: FrameHost.EventWriter, outDisposition: IntArray?): Int {
            val ring = EventRingWriter(ByteBuffer.allocate(256), 1)
            writer.write(ring)
            row = EventRingReader().attach(ring.buffer(), ring.length()).payloadU32(0, 4)
            outDisposition?.set(1, if (row != 0) NvRuntimeAbi.POINTER_OUTCOME_TARGETED else 0)
            return NvRuntimeAbi.STATUS_OK
        }
    }

    private fun change() = PointerInputChange(
        id = PointerId(3L), uptimeMillis = 1L, position = Offset.Zero, pressed = true, previousUptimeMillis = 0L,
        previousPosition = Offset.Zero, previousPressed = true, isInitiallyConsumed = false,
    )

    @Test
    fun hoversTheRowUnderTheFingerAndClicksItOnceOnRelease() {
        val core = Core()
        val clicks = ArrayList<Int>()
        val hovered = BooleanArray(3)
        val at = arrayOfNulls<LayoutCoordinates>(3)
        lateinit var scrub: MenuScrub
        compose.setContent {
            val view: View = LocalView.current
            scrub = androidx.compose.runtime.remember { MenuScrub(view) }
            CompositionLocalProvider(LocalMenuScrub provides scrub) {
                Column {
                    for (i in 0 until 3) {
                        val row = rememberScrubRow(enabled = i != 2) { clicks.add(i) }
                        hovered[i] = row.interactions.collectIsHoveredAsState().value
                        Box(row.modifier.size(100.dp, 40.dp).onGloballyPositioned { at[i] = it })
                    }
                }
            }
        }
        fun center(i: Int) = at[i]!!.localToScreen(Offset(at[i]!!.size.width / 2f, at[i]!!.size.height / 2f))

        compose.runOnIdle { scrub.begin(core, change(), center(0), 1f); scrub.move(change(), center(0)) }
        compose.runOnIdle { assertEquals(listOf(true, false, false), hovered.toList()); scrub.move(change(), center(1)) }
        compose.runOnIdle { assertEquals(listOf(false, true, false), hovered.toList()); scrub.move(change(), center(2)) }
        compose.runOnIdle {
            assertEquals("a disabled row is no target", 0, core.row)
            assertEquals(listOf(false, false, false), hovered.toList())
            scrub.up(change(), center(1))
            scrub.up(change(), center(1))
            assertEquals(listOf(1), clicks)
            scrub.begin(core, change(), center(0), 1f)
            scrub.move(change(), center(0))
            scrub.cancel()
            scrub.up(change(), center(0))
        }
        compose.runOnIdle {
            assertEquals(listOf(1), clicks)
            assertEquals(listOf(false, false, false), hovered.toList())
        }
    }
}
