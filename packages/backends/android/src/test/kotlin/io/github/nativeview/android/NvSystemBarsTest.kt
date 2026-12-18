package io.github.nativeview.android

import android.content.res.Configuration
import android.view.View
import io.github.nativeview.android.internal.NvSystemBars
import io.github.nativeview.host.generated.NvRuntimeAbi
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** Unit tests for [NvSystemBars] icon appearance selection from the `color_scheme` scene fact. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvSystemBarsTest {
    @Test
    fun lightIconsFollowsDeclaredSchemeElseSystemNightMode() {
        val ctx = RuntimeEnvironment.getApplication()
        val view = View(ctx)
        val config = ctx.resources.configuration

        // OS light mode
        config.uiMode = (config.uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or Configuration.UI_MODE_NIGHT_NO
        assertFalse(NvSystemBars.lightIcons(view, NvRuntimeAbi.COLOR_SCHEME_NONE))
        assertFalse(NvSystemBars.lightIcons(view, NvRuntimeAbi.COLOR_SCHEME_LIGHT))
        assertTrue(NvSystemBars.lightIcons(view, NvRuntimeAbi.COLOR_SCHEME_DARK))

        // OS dark mode
        config.uiMode = (config.uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or Configuration.UI_MODE_NIGHT_YES
        assertTrue(NvSystemBars.lightIcons(view, NvRuntimeAbi.COLOR_SCHEME_NONE))
        assertFalse(NvSystemBars.lightIcons(view, NvRuntimeAbi.COLOR_SCHEME_LIGHT))
        assertTrue(NvSystemBars.lightIcons(view, NvRuntimeAbi.COLOR_SCHEME_DARK))
    }

    @Test
    fun rendererUpdatesSystemBarsWithoutCrashingWhenDetached() {
        val ctx = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend()
        backend.nextScene = TestScene(frameId = 1L).colorScheme(NvRuntimeAbi.COLOR_SCHEME_DARK)
        val surface = NvAndroidViewSurface(ctx, 1, backend)
        assertTrue(surface.render())
        surface.destroy()
    }
}
