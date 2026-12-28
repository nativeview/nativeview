package io.github.nativeview.android

import android.app.Activity
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.view.View
import android.view.WindowInsetsController
import io.github.nativeview.android.internal.NvSystemBars
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** Unit tests for [NvSystemBars] icon appearance selection and safe-area gutter background sync. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvSystemBarsTest {
    private fun abgr(r: Int, g: Int, b: Int): Int = (0xFF shl 24) or (b shl 16) or (g shl 8) or r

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

    @Test
    fun darkToLightToggleUpdatesBarsAndFullViewportWrapperGutterBackground() {
        val controller = Robolectric.buildActivity(Activity::class.java).setup()
        val activity = controller.get()
        val backend = FakeSurfaceBackend()
        val surface = NvAndroidViewSurface(activity, 1, backend)
        val wrapper = NvSystemBars.wrapWithSystemBarInsets(activity, surface)

        @Suppress("DEPRECATION")
        assertEquals(Color.TRANSPARENT, activity.window.statusBarColor)
        @Suppress("DEPRECATION")
        assertEquals(Color.TRANSPARENT, activity.window.navigationBarColor)

        fun wrappedScene(frameId: Long, scheme: Int, bgR: Int, bgG: Int, bgB: Int): TestScene {
            val s = TestScene(frameId = frameId).colorScheme(scheme)
                .node(1, 0, 0f, 0f, 400f, 800f) // Explicit root viewport rect
                .node(2, 1, 0f, 0f, 400f, 800f) // FocusScope / ThemeProvider wrapper
                .node(3, 2, 0f, 0f, 400f, 800f) // ToastProvider / SheetPresenter wrapper
                .node(4, 3, 0f, 0f, 400f, 800f) // App root surface with opaque background
            val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            s.set(vis, 4, NvTables.Visual.BACKGROUND, abgr(bgR, bgG, bgB))
                .set(vis, 4, NvTables.Visual.OPACITY, 1f)
            return s
        }

        // Render frame 1 BEFORE attaching to window, then attach: system bars & gutter must apply on attach.
        backend.nextScene = wrappedScene(1L, NvRuntimeAbi.COLOR_SCHEME_DARK, 11, 13, 18)
        assertTrue(surface.render())
        activity.setContentView(wrapper)

        assertEquals(Color.rgb(11, 13, 18), (wrapper.background as? ColorDrawable)?.color)
        val lightMask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
            WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        val wic = surface.windowInsetsController ?: activity.window.insetsController
        assertNotNull("attached Activity window exposes WindowInsetsController on API 34", wic)
        assertEquals("dark theme clears light system bar flags", 0, wic!!.systemBarsAppearance and lightMask)

        // Toggle to light theme: both gutter background and dark system-bar icon appearance must update.
        backend.nextScene = wrappedScene(2L, NvRuntimeAbi.COLOR_SCHEME_LIGHT, 248, 250, 252)
        assertTrue(surface.render())
        assertEquals(Color.rgb(248, 250, 252), (wrapper.background as? ColorDrawable)?.color)
        assertEquals("light theme sets light system bar flags", lightMask, wic.systemBarsAppearance and lightMask)

        // Transparent root with an offset 25%-area card (200x400 at bottom-right) MUST NOT recolor bars.
        val offsetCard = TestScene(frameId = 3L).colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT)
            .node(1, 0, 0f, 0f, 400f, 800f)
            .node(2, 1, 0f, 0f, 400f, 800f)
            .node(3, 2, 200f, 400f, 200f, 400f)
        val visCard = offsetCard.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        offsetCard.set(visCard, 3, NvTables.Visual.BACKGROUND, abgr(255, 0, 0))
            .set(visCard, 3, NvTables.Visual.OPACITY, 1f)
        backend.nextScene = offsetCard
        assertTrue(surface.render())
        assertEquals(Color.TRANSPARENT, (wrapper.background as? ColorDrawable)?.color)

        // Partially transparent wrapper (opacity = 0.5) containing an opaque child MUST NOT recolor gutter.
        val translucentAnc = TestScene(frameId = 4L).colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT)
            .node(1, 0, 0f, 0f, 400f, 800f)
            .node(2, 1, 0f, 0f, 400f, 800f)
            .node(3, 2, 0f, 0f, 400f, 800f)
        val visAnc = translucentAnc.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        translucentAnc.set(visAnc, 2, NvTables.Visual.OPACITY, 0.5f)
            .set(visAnc, 3, NvTables.Visual.BACKGROUND, abgr(248, 250, 252))
            .set(visAnc, 3, NvTables.Visual.OPACITY, 1f)
        backend.nextScene = translucentAnc
        assertTrue(surface.render())
        assertEquals(Color.TRANSPARENT, (wrapper.background as? ColorDrawable)?.color)

        // Unknown root viewport dimensions (0x0) with opaque child OR opaque root stays transparent.
        val unknownRoot = TestScene(frameId = 5L).colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT)
            .node(2, 1, 0f, 0f, 400f, 800f)
        val visUnknown = unknownRoot.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        unknownRoot.set(visUnknown, 1, NvTables.Visual.BACKGROUND, abgr(255, 0, 0))
            .set(visUnknown, 1, NvTables.Visual.OPACITY, 1f)
            .set(visUnknown, 2, NvTables.Visual.BACKGROUND, abgr(255, 0, 0))
            .set(visUnknown, 2, NvTables.Visual.OPACITY, 1f)
        backend.nextScene = unknownRoot
        assertTrue(surface.render())
        assertEquals("0x0 root with opaque fill must not recolor gutter", Color.TRANSPARENT, (wrapper.background as? ColorDrawable)?.color)

        // Translucent root (opacity = 0.5) with opaque background fill MUST stay transparent.
        val translucentRoot = TestScene(frameId = 6L).colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT)
            .node(1, 0, 0f, 0f, 400f, 800f)
        val visTransRoot = translucentRoot.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        translucentRoot.set(visTransRoot, 1, NvTables.Visual.BACKGROUND, abgr(248, 250, 252))
            .set(visTransRoot, 1, NvTables.Visual.OPACITY, 0.5f)
        backend.nextScene = translucentRoot
        assertTrue(surface.render())
        assertEquals("translucent root with opaque fill must not recolor gutter", Color.TRANSPARENT, (wrapper.background as? ColorDrawable)?.color)

        surface.destroy()
    }

    @Test
    @Config(sdk = [24])
    fun api24RetainsDarkNavScrimForLightThemeAndClearsForDarkTheme() {
        val controller = Robolectric.buildActivity(Activity::class.java).setup()
        val activity = controller.get()
        val backend = FakeSurfaceBackend()
        val surface = NvAndroidViewSurface(activity, 1, backend)
        val wrapper = NvSystemBars.wrapWithSystemBarInsets(activity, surface)
        activity.setContentView(wrapper)

        backend.nextScene = TestScene(frameId = 1L).colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT)
            .node(1, 0, 0f, 0f, 400f, 800f)
        assertTrue(surface.render())
        @Suppress("DEPRECATION")
        assertEquals("API 24 light theme keeps dark nav scrim for white nav icons", 0xB3000000.toInt(), activity.window.navigationBarColor)

        backend.nextScene = TestScene(frameId = 2L).colorScheme(NvRuntimeAbi.COLOR_SCHEME_DARK)
            .node(1, 0, 0f, 0f, 400f, 800f)
        assertTrue(surface.render())
        @Suppress("DEPRECATION")
        assertEquals("API 24 dark theme uses transparent nav bar", Color.TRANSPARENT, activity.window.navigationBarColor)

        surface.destroy()
    }

    @Test
    fun pureWhiteLightRootAndReapplyAfterWrapperReattachSyncSystemBarsAndGutter() {
        val controller = Robolectric.buildActivity(Activity::class.java).setup()
        val activity = controller.get()
        val backend = FakeSurfaceBackend()
        val surface = NvAndroidViewSurface(activity, 1, backend)
        val wrapper = NvSystemBars.wrapWithSystemBarInsets(activity, surface)
        activity.setContentView(wrapper)

        fun rootBgScene(frameId: Long, scheme: Int, r: Int, g: Int, b: Int): TestScene {
            val s = TestScene(frameId = frameId).colorScheme(scheme)
                .node(1, 0, 0f, 0f, 400f, 800f)
            val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            s.set(vis, 1, NvTables.Visual.BACKGROUND, abgr(r, g, b))
                .set(vis, 1, NvTables.Visual.OPACITY, 1f)
            return s
        }

        // Pure white (#FFFFFFFF == -1) must not collide with any UNSET sentinel when toggling or reapplying.
        backend.nextScene = rootBgScene(1L, NvRuntimeAbi.COLOR_SCHEME_DARK, 10, 12, 16)
        assertTrue(surface.render())
        assertEquals(Color.rgb(10, 12, 16), (wrapper.background as? ColorDrawable)?.color)

        backend.nextScene = rootBgScene(2L, NvRuntimeAbi.COLOR_SCHEME_LIGHT, 255, 255, 255)
        assertTrue(surface.render())
        assertEquals(Color.WHITE, (wrapper.background as? ColorDrawable)?.color)
        val lightMask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
            WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        val wic = surface.windowInsetsController ?: activity.window.insetsController
        assertEquals(lightMask, wic!!.systemBarsAppearance and lightMask)

        // Detach and reparent into a fresh SafeAreaHostLayout: onAttachedToWindow -> reapplySystemBars
        // must repaint the new wrapper with Color.WHITE even though the color value did not change.
        wrapper.removeView(surface)
        val freshWrapper = NvSystemBars.wrapWithSystemBarInsets(activity, surface)
        activity.setContentView(freshWrapper)
        assertEquals(Color.WHITE, (freshWrapper.background as? ColorDrawable)?.color)
        assertEquals(lightMask, wic.systemBarsAppearance and lightMask)

        surface.destroy()
    }
}
