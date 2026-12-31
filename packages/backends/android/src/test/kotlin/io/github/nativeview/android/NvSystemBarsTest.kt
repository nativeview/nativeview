package io.github.nativeview.android

import android.app.Activity
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Insets as AndroidInsets
import android.graphics.drawable.ColorDrawable
import android.os.Bundle
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import io.github.nativeview.android.internal.NvKeyboardReveal
import io.github.nativeview.android.internal.NvSystemBars
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** Unit tests for [NvSystemBars] icon appearance, full-window edge-to-edge host, and IME resize mode. */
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
        val wrapper = NvSystemBars.wrapEdgeToEdge(activity, surface)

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
        val wrapper = NvSystemBars.wrapEdgeToEdge(activity, surface)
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
        val wrapper = NvSystemBars.wrapEdgeToEdge(activity, surface)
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

        // Detach and reparent into a fresh EdgeToEdgeHostLayout: onAttachedToWindow -> reapplySystemBars
        // must repaint the new wrapper with Color.WHITE even though the color value did not change.
        wrapper.removeView(surface)
        val freshWrapper = NvSystemBars.wrapEdgeToEdge(activity, surface)
        activity.setContentView(freshWrapper)
        assertEquals(Color.WHITE, (freshWrapper.background as? ColorDrawable)?.color)
        assertEquals(lightMask, wic.systemBarsAppearance and lightMask)

        surface.destroy()
    }

    @Test
    fun edgeToEdgeGivesSurfaceFullWindowAndPublishesLiveSafeAreaInsetsOnApi34() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val backend = FakeSurfaceBackend()
        val surface = NvAndroidViewSurface(activity, 1, backend)
        val wrapper = NvSystemBars.wrapEdgeToEdge(activity, surface)
        activity.setContentView(wrapper)

        val d = activity.resources.displayMetrics.density
        val insets = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, (48f * d).toInt(), 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, (34f * d).toInt()))
            .build()
        wrapper.dispatchApplyWindowInsets(insets)

        // Surface draws behind system bars: host container must NOT pad any edge.
        assertEquals(0, wrapper.paddingLeft)
        assertEquals(0, wrapper.paddingTop)
        assertEquals(0, wrapper.paddingRight)
        assertEquals(0, wrapper.paddingBottom)

        val safeEvent = backend.hostEvents.lastOrNull {
            it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS
        }
        assertNotNull("edge-to-edge surface must receive SafeAreaInsets", safeEvent)
        val bb = ByteBuffer.wrap(safeEvent!!.third!!).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(48f, bb.getFloat(0), 0.5f)
        assertEquals(0f, bb.getFloat(4), 0.5f)
        assertEquals(34f, bb.getFloat(8), 0.5f)
        assertEquals(0f, bb.getFloat(12), 0.5f)

        surface.destroy()
    }

    @Test
    fun edgeToEdgeResizeModePadsOnlyBottomForImeAndRestoresFullWindowWhenImeCloses() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val pm = shadowOf(activity.packageManager)
        val info = ActivityInfo().apply {
            packageName = activity.packageName
            name = activity.componentName.className
            metaData = Bundle().apply { putString(NvKeyboardReveal.META_KEYBOARD_MODE, "resize") }
        }
        pm.addOrUpdateActivity(info)

        val backend = FakeSurfaceBackend()
        val surface = NvAndroidViewSurface(activity, 1, backend)
        val wrapper = NvSystemBars.wrapEdgeToEdge(activity, surface)
        activity.setContentView(wrapper)

        val d = activity.resources.displayMetrics.density
        val closed = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, (44f * d).toInt(), 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, (34f * d).toInt()))
            .setInsets(WindowInsets.Type.ime(), AndroidInsets.NONE)
            .setVisible(WindowInsets.Type.ime(), false)
            .build()
        wrapper.dispatchApplyWindowInsets(closed)
        assertEquals(0, wrapper.paddingTop)
        assertEquals(0, wrapper.paddingBottom)
        val safeClosed = ByteBuffer.wrap(
            backend.hostEvents.last {
                it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS
            }.third!!
        ).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(44f, safeClosed.getFloat(0), 0.5f)
        assertEquals(34f, safeClosed.getFloat(8), 0.5f)

        // Open IME: container shrinks bottom edge only, top stays edge-to-edge, bottom safe area clears,
        // and KeyboardInsets reports OS_ADJUSTS_RESIZE with full IME height.
        val imePx = (300f * d).toInt()
        val open = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, (44f * d).toInt(), 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, (34f * d).toInt()))
            .setInsets(WindowInsets.Type.ime(), AndroidInsets.of(0, 0, 0, imePx))
            .setVisible(WindowInsets.Type.ime(), true)
            .build()
        wrapper.dispatchApplyWindowInsets(open)
        assertEquals(0, wrapper.paddingTop)
        assertEquals(imePx, wrapper.paddingBottom)
        val safeOpen = ByteBuffer.wrap(
            backend.hostEvents.last {
                it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS
            }.third!!
        ).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(44f, safeOpen.getFloat(0), 0.5f)
        assertEquals(0f, safeOpen.getFloat(8), 0.5f)
        val kbOpen = ByteBuffer.wrap(
            backend.hostEvents.last {
                it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_KEYBOARD_INSETS
            }.third!!
        ).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(300f, kbOpen.getFloat(0), 0.5f)
        val kbFlags = kbOpen.getShort(6).toInt() and 0xFFFF
        assertTrue((kbFlags and NvAbi.KEYBOARD_INSET_FLAG_VISIBLE) != 0)
        assertTrue((kbFlags and NvAbi.KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE) != 0)

        // Close IME: back to zero padding and full bottom safe area.
        wrapper.dispatchApplyWindowInsets(closed)
        assertEquals(0, wrapper.paddingBottom)
        val safeRestored = ByteBuffer.wrap(
            backend.hostEvents.last {
                it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS
            }.third!!
        ).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(34f, safeRestored.getFloat(8), 0.5f)

        surface.destroy()
    }

    @Test
    @Config(sdk = [29])
    fun api29EdgeToEdgeForwardsSystemBarInsetsAndResizesOnlyWhenImeOpens() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        @Suppress("DEPRECATION")
        activity.window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        val backend = FakeSurfaceBackend()
        val surface = NvAndroidViewSurface(activity, 1, backend)
        val wrapper = NvSystemBars.wrapEdgeToEdge(activity, surface)
        activity.setContentView(wrapper)

        val d = activity.resources.displayMetrics.density
        @Suppress("DEPRECATION")
        val barsOnly = WindowInsets.Builder()
            .setSystemWindowInsets(AndroidInsets.of(0, (24f * d).toInt(), 0, (48f * d).toInt()))
            .setStableInsets(AndroidInsets.of(0, (24f * d).toInt(), 0, (48f * d).toInt()))
            .build()
        wrapper.dispatchApplyWindowInsets(barsOnly)
        assertEquals(0, wrapper.paddingTop)
        assertEquals(0, wrapper.paddingBottom)
        val safeClosed = ByteBuffer.wrap(
            backend.hostEvents.last {
                it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS
            }.third!!
        ).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(24f, safeClosed.getFloat(0), 0.5f)
        assertEquals(48f, safeClosed.getFloat(8), 0.5f)

        val imePx = (320f * d).toInt()
        @Suppress("DEPRECATION")
        val withIme = WindowInsets.Builder()
            .setSystemWindowInsets(AndroidInsets.of(0, (24f * d).toInt(), 0, imePx))
            .setStableInsets(AndroidInsets.of(0, (24f * d).toInt(), 0, (48f * d).toInt()))
            .build()
        wrapper.dispatchApplyWindowInsets(withIme)
        assertEquals(0, wrapper.paddingTop)
        assertEquals(imePx, wrapper.paddingBottom)
        val safeOpen = ByteBuffer.wrap(
            backend.hostEvents.last {
                it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS
            }.third!!
        ).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(24f, safeOpen.getFloat(0), 0.5f)
        assertEquals(0f, safeOpen.getFloat(8), 0.5f)

        surface.destroy()
    }

    @Test
    @Config(sdk = [29])
    fun api29OverlayModeKeepsStableBottomSafeAreaWhenImeOpens() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        @Suppress("DEPRECATION")
        activity.window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING)
        val backend = FakeSurfaceBackend()
        val surface = NvAndroidViewSurface(activity, 1, backend)
        val wrapper = NvSystemBars.wrapEdgeToEdge(activity, surface)
        activity.setContentView(wrapper)

        val d = activity.resources.displayMetrics.density
        val imePx = (320f * d).toInt()
        @Suppress("DEPRECATION")
        val withIme = WindowInsets.Builder()
            .setSystemWindowInsets(AndroidInsets.of(0, (24f * d).toInt(), 0, imePx))
            .setStableInsets(AndroidInsets.of(0, (24f * d).toInt(), 0, (48f * d).toInt()))
            .build()
        wrapper.dispatchApplyWindowInsets(withIme)
        assertEquals(0, wrapper.paddingBottom)
        val safe = ByteBuffer.wrap(
            backend.hostEvents.last {
                it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS
            }.third!!
        ).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(24f, safe.getFloat(0), 0.5f)
        assertEquals("overlay mode uses stable nav bar height, not IME height", 48f, safe.getFloat(8), 0.5f)

        surface.destroy()
    }
}
