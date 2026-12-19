package io.github.nativeview.splash

import android.app.Activity
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.SplashExit
import io.github.nativeview.hybrid.SplashExitKind
import io.github.nativeview.hybrid.SplashState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Duration
import java.util.concurrent.Callable
import java.util.concurrent.Executors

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

        assertTrue(SplashValidator.isValidExit(SplashExitKind.Instant.rawValue, 0, 0))
        assertFalse(SplashValidator.isValidExit(SplashExitKind.Instant.rawValue, 10, 0))
        assertTrue(SplashValidator.isValidExit(SplashExitKind.Fade.rawValue, 240, 0))
        assertFalse(SplashValidator.isValidExit(SplashExitKind.Fade.rawValue, 5001, 0))
        assertTrue(SplashValidator.isValidExit(SplashExitKind.ScaleFade.rawValue, 240, 1080))
        assertFalse(SplashValidator.isValidExit(SplashExitKind.ScaleFade.rawValue, 240, 499))
        assertFalse(SplashValidator.isValidExit(SplashExitKind.ScaleFade.rawValue, 240, 3001))

        assertTrue(SplashValidator.isValidMetrics(10f, 20f, 120f, 120f, 400f, 800f))
        assertFalse(SplashValidator.isValidMetrics(Float.NaN, 0f, 0f, 0f, 0f, 0f))
        assertFalse(SplashValidator.isValidMetrics(0f, 0f, -1f, 0f, 0f, 0f))
    }

    @Test
    fun api34HoldAndExitLifecycleAndWorkerThreadMetrics() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val config = SplashConfig(true, false, "#FFFFFF", "#0F172A", 120)
        val nativeHost = NativeSplashHost(activity, config, 34, false)
        nativeHost.setAnimatorsEnabledOverride(true)
        nativeHost.attach()
        val host = AndroidSplashHost(nativeHost)

        assertEquals(SplashState.Visible, host.state(0L))
        host.preventAutoHide(0L)
        nativeHost.notifyFirstFrame()
        assertEquals(SplashState.Visible, host.state(0L))

        // Reading metrics from a JNI-like worker thread uses the UI-cached snapshot safely.
        val exec = Executors.newSingleThreadExecutor()
        try {
            val workerMetrics = exec.submit(Callable { host.metrics(0L) }).get()
            assertTrue(workerMetrics.visible)
            assertTrue(workerMetrics.viewportWidth >= 0f)
            assertTrue(workerMetrics.viewportHeight >= 0f)
            if (workerMetrics.viewportWidth > 0f && workerMetrics.viewportHeight > 0f) {
                assertTrue(workerMetrics.hasIconRect)
                assertEquals(120f, workerMetrics.iconWidth, 0.5f)
                assertEquals(120f, workerMetrics.iconHeight, 0.5f)
            }
        } finally {
            exec.shutdownNow()
        }

        // Invalid exit throws DirectException(INVALID_ARG) without changing state.
        try {
            host.hide(0L, SplashExit(SplashExitKind.Instant, 100, 0))
            fail("expected DirectException")
        } catch (e: DirectException) {
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
        }
        assertEquals(SplashState.Visible, host.state(0L))

        // ScaleFade transitions Visible -> Hiding -> Hidden after safety/animation completion.
        host.hide(0L, SplashExit(SplashExitKind.ScaleFade, 100, 1120))
        assertEquals(SplashState.Hiding, host.state(0L))
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(700))
        assertEquals(SplashState.Hidden, host.state(0L))
        assertFalse(host.metrics(0L).visible)

        nativeHost.destroy()
    }

    @Test
    fun padded288dpIconViewReportsCenteredVisualLogoBox() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val density = 2f
        val paddedView = View(activity)
        // Simulate a 288dp x 288dp (576px x 576px at 2x) Android 12+ adaptive icon canvas.
        paddedView.layout(0, 0, 576, 576)
        val config = SplashConfig(true, true, "#FFFFFF", null, 120)

        val metrics = NativeSplashHost.computeMetricsForViews(
            true,
            config,
            density,
            400f,
            800f,
            paddedView,
        )
        assertTrue(metrics.visible)
        assertTrue(metrics.hasIconRect)
        // Reports the centered 120dp visual logo inside the 288dp padded canvas (offset 84dp).
        assertEquals(120f, metrics.iconWidth, 0.1f)
        assertEquals(120f, metrics.iconHeight, 0.1f)
        assertEquals(84f, metrics.iconX, 0.1f)
        assertEquals(84f, metrics.iconY, 0.1f)
    }

    @Test
    fun recreationStartsHiddenAndOverlappingActivityStackNeverLeaks() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val config = SplashConfig(true, true, "#FFFFFF", null, 120)

        val recreated = NativeSplashHost(activity, config, 34, true)
        recreated.attach()
        assertEquals(NativeSplashHost.STATE_HIDDEN, recreated.state())

        // Overlapping A create -> B create -> A destroy -> B stays active -> B destroy -> null.
        val hostA = NativeSplashHost(activity, config, 34, false)
        val hostB = NativeSplashHost(activity, config, 34, false)
        val regA = SplashNative.registerForActivity(hostA, false)
        assertSame(hostA, SplashNative.activeHostForTest())
        val regB = SplashNative.registerForActivity(hostB, false)
        assertSame(hostB, SplashNative.activeHostForTest())
        regA?.close()
        assertSame(hostB, SplashNative.activeHostForTest())
        regB?.close()
        assertNull(SplashNative.activeHostForTest())
    }

    @Test
    @Config(sdk = [29])
    fun api29FallbackOverlayMountsAnimatesAndRemoves() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val decor = activity.window.decorView as ViewGroup
        val initialChildren = decor.childCount

        val config = SplashConfig(true, true, "#101828", "#020617", 140)
        val nativeHost = NativeSplashHost(activity, config, 29, false)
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
        val autoHost = NativeSplashHost(activity, autoCfg, 29, false)
        autoHost.attach()
        assertEquals(NativeSplashHost.STATE_VISIBLE, autoHost.state())
        autoHost.notifyFirstFrame()
        assertEquals(NativeSplashHost.STATE_HIDDEN, autoHost.state())

        val rmCfg = SplashConfig(true, true, "#FFFFFF", null, 120)
        val rmHost = NativeSplashHost(activity, rmCfg, 29, false)
        rmHost.setAnimatorsEnabledOverride(false)
        rmHost.attach()
        assertTrue(rmHost.hide(NativeSplashHost.EXIT_SCALE_FADE, 240, 1080))
        assertEquals(NativeSplashHost.STATE_HIDDEN, rmHost.state())
        rmHost.destroy()
    }
}
