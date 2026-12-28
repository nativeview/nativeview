package io.github.nativeview.android.internal

import android.view.WindowManager
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvKeyboardRevealTest {
    @Suppress("DEPRECATION")
    @Test
    fun resolvesSoftInputModePerKeyboardModeAndApiLevel() {
        assertEquals(NvKeyboardReveal.MODE_AUTO, NvKeyboardReveal.parseMode(null))
        assertEquals(NvKeyboardReveal.MODE_AUTO, NvKeyboardReveal.parseMode("auto"))
        assertEquals(NvKeyboardReveal.MODE_OVERLAY, NvKeyboardReveal.parseMode(" OVERLAY "))
        assertEquals(NvKeyboardReveal.MODE_RESIZE, NvKeyboardReveal.parseMode("Resize"))
        assertEquals(NvKeyboardReveal.MODE_AUTO, NvKeyboardReveal.parseMode("unknown"))

        val adjustNothing = WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING or
            WindowManager.LayoutParams.SOFT_INPUT_STATE_HIDDEN
        val adjustResize = WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE or
            WindowManager.LayoutParams.SOFT_INPUT_STATE_HIDDEN

        assertEquals(adjustNothing, NvKeyboardReveal.resolveSoftInputMode(NvKeyboardReveal.MODE_AUTO, 30))
        assertEquals(adjustResize, NvKeyboardReveal.resolveSoftInputMode(NvKeyboardReveal.MODE_AUTO, 29))
        assertEquals(adjustNothing, NvKeyboardReveal.resolveSoftInputMode(NvKeyboardReveal.MODE_OVERLAY, 26))
        assertEquals(adjustResize, NvKeyboardReveal.resolveSoftInputMode(NvKeyboardReveal.MODE_RESIZE, 34))
    }

    @Test
    fun keyboardRevealLimitAndRevealDeltaMatchCoreAbi() {
        assertTrue(NvKeyboardReveal.keyboardRevealLimitDp(800f, 0f, false, false).isNaN())
        assertEquals(492f, NvKeyboardReveal.keyboardRevealLimitDp(800f, 300f, true, false), 1e-4f)
        assertEquals(492f, NvKeyboardReveal.keyboardRevealLimitDp(500f, 300f, true, true), 1e-4f)
        assertEquals(0f, NvKeyboardReveal.keyboardRevealLimitDp(200f, 300f, true, false), 1e-4f)

        // Covered by keyboard: field [600, 644], visible [0, 492] -> scroll down +152.
        assertEquals(152f, NvKeyboardReveal.revealDelta(600f, 644f, 0f, 492f), 1e-4f)
        // Already visible: field [100, 144], visible [0, 492] -> 0.
        assertEquals(0f, NvKeyboardReveal.revealDelta(100f, 144f, 0f, 492f), 1e-4f)
        // Above viewport: field [-40, 10], visible [0, 492] -> -40.
        assertEquals(-40f, NvKeyboardReveal.revealDelta(-40f, 10f, 0f, 492f), 1e-4f)

        // API 30+ edge-to-edge without SafeAreaHostLayout must NOT report osAdjustsResize=true.
        val ctx = org.robolectric.RuntimeEnvironment.getApplication()
        val standalone = android.view.View(ctx)
        org.junit.Assert.assertFalse(NvWindowInsetsBridge.detectEffectiveOsAdjustsResize(standalone))
    }
}
