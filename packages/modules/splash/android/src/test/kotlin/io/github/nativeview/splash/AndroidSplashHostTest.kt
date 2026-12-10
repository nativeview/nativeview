package io.github.nativeview.splash

import android.app.Activity
import android.os.Looper
import android.view.ViewGroup
import android.widget.FrameLayout
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.SplashExit
import io.github.nativeview.hybrid.SplashExitKind
import io.github.nativeview.hybrid.SplashState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class AndroidSplashHostTest {

    @Test
    fun validatorChecksWidthsExitsAndMetrics() {
        assertEquals(120, SplashValidator.defaultImageWidthDp())
        assertEquals(240, SplashValidator.defaultExitDurationMs())
        assertEquals(1080, SplashValidator.defaultExitScaleX1000())
        assertTrue(SplashValidator.isValidImageWidthDp(24))
        assertTrue(SplashValidator.isValidImageWidthDp(512))
        assertFalse(SplashValidator.isValidImageWidthDp(23))
        assertFalse(SplashValidator.isValidImageWidthDp(513))

        assertTrue(SplashValidator.isValidExit(1, 0, 0))
        assertFalse(SplashValidator.isValidExit(1, 10, 0))
        assertTrue(SplashValidator.isValidExit(2, 240, 0))
        assertFalse(SplashValidator.isValidExit(2, 5001, 0))
        assertTrue(SplashValidator.isValidExit(3, 240, 1080))
        assertFalse(SplashValidator.isValidExit(3, 240, 499))
        assertFalse(SplashValidator.isValidExit(3, 240, 3001))

        assertTrue(SplashValidator.isValidMetrics(10f, 20f, 120f, 120f, 400f, 800f))
        assertFalse(SplashValidator.isValidMetrics(Float.NaN, 0f, 0f, 0f, 0f, 0f))
        assertFalse(SplashValidator.isValidMetrics(0f, 0f, -1f, 0f, 0f, 0f))
    }

    @Test
    fun api34HoldAndExitLifecycle() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val config = SplashConfig(true, false, "#FFFFFF", "#0F172A", 120)
        val nativeHost = NativeSplashHost(activity, config, 34)
        nativeHost.setAnimatorsEnabledOverride(true)
        nativeHost.attach()
        val host = AndroidSplashHost(nativeHost)

        assertEquals(SplashState.Visible, host.state(0L))
        host.preventAutoHide(0L)
        nativeHost.notifyFirstFrame()
        assertEquals(SplashState.Visible, host.state(0L))

        val metrics = host.metrics(0L)
        assertTrue(metrics.visible)
        assertTrue(metrics.viewportWidth >= 0f)
        assertTrue(metrics.viewportHeight >= 0f)
        if (metrics.viewportWidth > 0f && metrics.viewportHeight > 0f) {
            assertTrue(metrics.hasIconRect)
            assertEquals(120f, metrics.iconWidth, 0.5f)
            assertEquals(120f, metrics.iconHeight, 0.5f)
        }

        // Invalid exit throws DirectException(INVALID_ARG) without changing state.
        try {
            host.hide(0L, SplashExit(SplashExitKind.Instant, 100, 0))
            fail("expected DirectException")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
        }
        assertEquals(SplashState.Visible, host.state(0L))

        // ScaleFade transitions Visible -> Hiding -> Hidden after safety/animation completion.
        host.hide(0L, SplashExit(SplashExitKind.ScaleFade, 100, 1120))
        assertEquals(SplashState.Hiding, host.state(0L))
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(250))
        assertEquals(SplashState.Hidden, host.state(0L))
        assertFalse(host.metrics(0L).visible)

        nativeHost.destroy()
    }

    @Test
    @Config(sdk = [29])
    fun api29FallbackOverlayMountsAnimatesAndRemoves() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val decor = activity.window.decorView as ViewGroup
        val initialChildren = decor.childCount

        val config = SplashConfig(true, true, "#101828", "#020617", 140)
        val nativeHost = NativeSplashHost(activity, config, 29)
        nativeHost.setAnimatorsEnabledOverride(true)
        nativeHost.attach()
        val host = AndroidSplashHost(nativeHost)

        assertEquals(SplashState.Visible, host.state(0L))
        assertTrue(decor.childCount > initialChildren)
        val overlay = decor.getChildAt(decor.childCount - 1)
        assertTrue(overlay is FrameLayout)

        // Manual hold keeps overlay visible on first frame.
        nativeHost.notifyFirstFrame()
        assertEquals(SplashState.Visible, host.state(0L))

        // Fade exit animates and removes fallback overlay.
        host.hide(0L, SplashExit(SplashExitKind.Fade, 60, 0))
        assertEquals(SplashState.Hiding, host.state(0L))
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(200))
        assertEquals(SplashState.Hidden, host.state(0L))
        assertEquals(initialChildren, decor.childCount)

        nativeHost.destroy()
    }

    @Test
    @Config(sdk = [29])
    fun api29ReducedMotionInstantAndAutoHideOnFirstFrame() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val autoCfg = SplashConfig(true, false, "#FFFFFF", null, 120)
        val autoHost = NativeSplashHost(activity, autoCfg, 29)
        autoHost.attach()
        assertEquals(NativeSplashHost.STATE_VISIBLE, autoHost.state())
        autoHost.notifyFirstFrame()
        assertEquals(NativeSplashHost.STATE_HIDDEN, autoHost.state())

        val rmCfg = SplashConfig(true, true, "#FFFFFF", null, 120)
        val rmHost = NativeSplashHost(activity, rmCfg, 29)
        rmHost.setAnimatorsEnabledOverride(false)
        rmHost.attach()
        assertTrue(rmHost.hide(NativeSplashHost.EXIT_SCALE_FADE, 240, 1080))
        assertEquals(NativeSplashHost.STATE_HIDDEN, rmHost.state())
        rmHost.destroy()
    }
}
