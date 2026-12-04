package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.MouseButton
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performMouseInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** `NvSurface` light dismiss: only a primary press (W3C `isPrimary`, button 0) closes an overlay. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@OptIn(ExperimentalTestApi::class)
class NvSurfaceLightDismissTest {
    @get:Rule
    val compose = createComposeRule()

    /** A light-dismiss modal (4) at (40, 60, 200, 120) dp in a 400 x 300 dp surface. */
    private fun host() = FakeRuntimeHost(
        TestScene(capacity = 8)
            .node(4, 1, 0f, 0f, 200f, 120f)
            .overlay(4, 40f, 60f, 200f, 120f, NvRuntimeAbi.OVERLAY_FLAG_MODAL or NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS, 1)
            .facts(closeTarget = 4, topmostModal = 4),
    )

    private fun closes(host: FakeRuntimeHost) = host.rings.count { it.table(0) == NvAbi.TABLE_CUSTOM && it.customName(0) == "close" }

    @Test
    fun onlyAPrimaryPressLightDismisses() {
        val host = host()
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(400.dp, 300.dp)) }
        compose.waitForIdle()
        val px = compose.density.density
        val inside = Offset(100f * px, 100f * px)
        val outside = Offset(10f * px, 10f * px)

        // A second finger outside the overlay is no primary press.
        compose.onRoot().performTouchInput {
            down(0, inside)
            down(1, outside)
            up(1)
            up(0)
        }
        compose.waitForIdle()
        assertEquals("second finger", 0, closes(host))

        // Secondary and tertiary mouse buttons outside close nothing.
        compose.onRoot().performMouseInput {
            moveTo(outside)
            press(MouseButton.Secondary)
            release(MouseButton.Secondary)
            press(MouseButton.Tertiary)
            release(MouseButton.Tertiary)
        }
        compose.waitForIdle()
        assertEquals("secondary / tertiary buttons", 0, closes(host))

        // The primary mouse button and a first finger do.
        compose.onRoot().performMouseInput {
            press(MouseButton.Primary)
            release(MouseButton.Primary)
        }
        compose.waitForIdle()
        assertEquals("primary mouse button", 1, closes(host))
        compose.onRoot().performTouchInput {
            down(outside)
            up()
        }
        compose.waitForIdle()
        assertEquals("first finger", 2, closes(host))
    }
}
