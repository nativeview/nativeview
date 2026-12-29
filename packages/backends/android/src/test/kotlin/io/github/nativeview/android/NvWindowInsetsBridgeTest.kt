package io.github.nativeview.android

import io.github.nativeview.android.internal.*
import android.app.Activity
import android.content.res.Configuration
import android.graphics.Insets as AndroidInsets
import android.graphics.Rect
import android.view.DisplayCutout
import android.view.RoundedCorner
import android.view.View
import android.view.WindowInsets
import android.view.WindowManager
import android.widget.FrameLayout
import io.github.nativeview.host.WindowEvents
import io.github.nativeview.host.generated.NvAbi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.robolectric.Robolectric
import org.robolectric.annotation.Config
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** `NvWindowInsetsBridge` safe-area / occlusion encoding (Robolectric). */
class NvWindowInsetsBridgeTest : RendererTestBase() {
    @Test
    fun windowInsetsBridgeEncodesDeduplicatesAndClampsLocalOcclusion() {
        assertTrue(NvWindowInsetsBridge.detectOsAdjustsResize(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE))
        assertFalse(NvWindowInsetsBridge.detectOsAdjustsResize(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING))
        assertFalse(NvWindowInsetsBridge.detectOsAdjustsResize(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_PAN))

        // Partial embedded view ending 100px above screen bottom under a 300px IME -> 200px local overlap.
        assertEquals(200f, NvWindowInsetsBridge.clampLocalBottomOcclusionPx(900, 1000, 300), 0.01f)
        assertEquals(0f, NvWindowInsetsBridge.clampLocalBottomOcclusionPx(600, 1000, 300), 0.01f)

        val pushes = ArrayList<Triple<Int, Int, ByteArray>>()
        val bridge = NvWindowInsetsBridge(root, 2f, false) { svc, ev, bytes ->
            pushes.add(Triple(svc, ev, bytes.copyOf()))
        }
        val shown = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, 96, 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, 68))
            .setInsets(WindowInsets.Type.ime(), AndroidInsets.of(0, 0, 0, 640))
            .setVisible(WindowInsets.Type.ime(), true)
            .build()
        bridge.applyInsetsApi30(root, shown, 250)
        assertEquals("safe area and keyboard; a view without a window has no place under a cutout", 2, pushes.size)

        val safePush = pushes[0]
        assertEquals(NvAbi.SERVICE_WINDOW, safePush.first)
        assertEquals(NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS, safePush.second)
        assertEquals(NvAbi.WINDOW_SAFE_AREA_INSETS_BYTES, safePush.third.size)
        val safeBb = ByteBuffer.wrap(safePush.third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(48f, safeBb.getFloat(0), 0.01f)
        assertEquals(0f, safeBb.getFloat(4), 0.01f)
        assertEquals(34f, safeBb.getFloat(8), 0.01f)
        assertEquals(0f, safeBb.getFloat(12), 0.01f)

        val kbPush = pushes[1]
        assertEquals(NvAbi.SERVICE_WINDOW, kbPush.first)
        assertEquals(NvAbi.EVENT_WINDOW_KEYBOARD_INSETS, kbPush.second)
        assertEquals(NvAbi.WINDOW_KEYBOARD_INSETS_BYTES, kbPush.third.size)
        val kbBb = ByteBuffer.wrap(kbPush.third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(320f, kbBb.getFloat(0), 0.01f)
        assertEquals(250, kbBb.getShort(4).toInt() and 0xFFFF)
        assertEquals(NvAbi.KEYBOARD_INSET_FLAG_VISIBLE, kbBb.getShort(6).toInt() and 0xFFFF)

        // Identical insets deduplicate cleanly (0 extra pushes).
        bridge.applyInsetsApi30(root, shown, 250)
        assertEquals("deduplicated steady-state insets", 2, pushes.size)

        // Keyboard hide pushes height=0, flags=0 (safe area & cutout unchanged -> deduped).
        val hidden = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, 96, 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, 68))
            .setInsets(WindowInsets.Type.ime(), AndroidInsets.NONE)
            .setVisible(WindowInsets.Type.ime(), false)
            .build()
        bridge.applyInsetsApi30(root, hidden, 0)
        assertEquals(3, pushes.size)
        val hideBb = ByteBuffer.wrap(pushes[2].third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(0f, hideBb.getFloat(0), 0.01f)
        assertEquals(0, hideBb.getShort(6).toInt() and 0xFFFF)

        // During an active IME animation (`onPrepare` -> `onProgress` -> `onEnd`), `applyInsetsApi30`
        // must NOT jump to final IME height on frame 0; only `onProgress` and `onEnd` advance IME.
        bridge.onImeAnimationPrepared()
        bridge.applyInsetsApi30(root, shown, 250)
        assertEquals("imeAnimating suppresses frame-0 IME jump in onApplyWindowInsets", 3, pushes.size)

        val midAnim = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.ime(), AndroidInsets.of(0, 0, 0, 320))
            .setVisible(WindowInsets.Type.ime(), true)
            .build()
        bridge.onImeAnimationProgress(root, midAnim)
        assertEquals(4, pushes.size)
        val midBb = ByteBuffer.wrap(pushes[3].third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(160f, midBb.getFloat(0), 0.01f)

        bridge.onImeAnimationEnded(shown)
        assertEquals(5, pushes.size)
        val endBb = ByteBuffer.wrap(pushes[4].third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(320f, endBb.getFloat(0), 0.01f)

        // Empty-frame keyboard show (`isVisible(IME) == true`, `Insets.NONE`) must transition open
        // keyboard to hidden (`height == 0`, `VISIBLE` bit cleared — RN #59559).
        val emptyShow = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, 96, 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, 68))
            .setInsets(WindowInsets.Type.ime(), AndroidInsets.NONE)
            .setVisible(WindowInsets.Type.ime(), true)
            .build()
        bridge.applyInsetsApi30(root, emptyShow, 200)
        assertEquals(6, pushes.size)
        val emptyShowBb = ByteBuffer.wrap(pushes[5].third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(0f, emptyShowBb.getFloat(0), 0.01f)
        assertEquals(0, emptyShowBb.getShort(6).toInt() and NvAbi.KEYBOARD_INSET_FLAG_VISIBLE)

        // Legacy API 28+ DisplayCutout merge preserves notch safe-area insets and publishes cutout.
        val legacyPushes = ArrayList<Triple<Int, Int, ByteArray>>()
        val legacyBridge = NvWindowInsetsBridge(root, 2f, false) { svc, ev, bytes ->
            legacyPushes.add(Triple(svc, ev, bytes.copyOf()))
        }
        val cutout = DisplayCutout(AndroidInsets.of(0, 120, 0, 0), null, null, null, null)
        @Suppress("DEPRECATION")
        val legacyInsets = WindowInsets.Builder()
            .setSystemWindowInsets(AndroidInsets.of(0, 48, 0, 60))
            .setDisplayCutout(cutout)
            .build()
        legacyBridge.applySafeAreaLegacy(legacyInsets)
        assertEquals(1, legacyPushes.size)
        val legacyBb = ByteBuffer.wrap(legacyPushes[0].third).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals("DisplayCutout top (120px / 2 = 60dp) merges over 48px system bar", 60f, legacyBb.getFloat(0), 0.01f)
        assertEquals(30f, legacyBb.getFloat(8), 0.01f)
    }

    /** What the runtime would read from a cutout report. */
    private class Report(bytes: ByteArray) {
        private val b = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        val safeTop = b.getFloat(NvAbi.DISPLAY_CUTOUT_REPORT_OFFSET_SAFE_TOP)
        val surface = List(4) { b.getFloat(NvAbi.DISPLAY_CUTOUT_REPORT_OFFSET_SURFACE_X + it * 4) }
        val rects = b.getInt(NvAbi.DISPLAY_CUTOUT_REPORT_OFFSET_RECT_COUNT)
    }

    /** Insets come before the first layout and never again, while the view is laid out, moved and resized. */
    @Test
    fun aCutoutIsReportedForEveryPlaceTheViewTakesAndForNoOther() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val window = FrameLayout(activity)
        activity.setContentView(window)
        val surface = View(activity)
        val reports = ArrayList<Report>()
        val bridge = NvWindowInsetsBridge(surface, 2f, false) { _, event, bytes ->
            if (event == NvAbi.EVENT_WINDOW_DISPLAY_CUTOUT_REPORT) reports.add(Report(bytes))
        }
        val hole = Rect(100, 0, 160, 60)
        val insets = WindowInsets.Builder()
            .setDisplayCutout(DisplayCutout(AndroidInsets.of(0, 60, 0, 0), null, hole, null, null))
            .build()
        val place = IntArray(2)
        fun frame() = surface.viewTreeObserver.dispatchOnPreDraw()
        fun layoutAt(l: Int, t: Int, r: Int, b: Int) {
            surface.layout(l, t, r, b)
            frame()
        }
        fun expected(): List<Float> {
            surface.getLocationInWindow(place)
            return listOf(place[0] / 2f, place[1] / 2f, surface.width / 2f, surface.height / 2f)
        }

        window.addView(surface, FrameLayout.LayoutParams(0, 0))
        bridge.attach()
        bridge.applyInsetsApi30(surface, insets, 0)
        frame()
        assertEquals("0x0 is no place, and not the same as no cutout", 0, reports.size)

        layoutAt(0, 0, 200, 300)
        assertEquals("the insets that came before the first layout", 1, reports.size)
        assertEquals(30f, reports[0].safeTop, 0.01f)
        assertEquals(1, reports[0].rects)
        assertEquals(expected(), reports[0].surface)

        frame()
        assertEquals("a frame at the same place", 1, reports.size)
        layoutAt(40, 20, 240, 320)
        assertEquals("moved by a layout", 2, reports.size)
        assertEquals(expected(), reports[1].surface)
        surface.translationY = 50f
        frame()
        assertEquals("moved without a layout", 3, reports.size)
        assertEquals(expected(), reports[2].surface)
        layoutAt(40, 20, 340, 320)
        assertEquals("resized", 4, reports.size)
        assertEquals(expected(), reports[3].surface)

        bridge.applyInsetsApi30(surface, WindowInsets.Builder().build(), 0)
        assertEquals("the window has no cutout any more", 5, reports.size)
        assertEquals(0, reports[4].rects)
        bridge.applyInsetsApi30(surface, insets, 0)
        assertEquals(6, reports.size)

        // Out of the window and back: nothing from outside, one report for the new place.
        bridge.detach()
        window.removeView(surface)
        surface.layout(0, 0, 100, 100)
        window.viewTreeObserver.dispatchOnPreDraw()
        bridge.applyInsetsApi30(surface, insets, 0)
        assertEquals("a detached view has no place", 6, reports.size)
        window.addView(surface, FrameLayout.LayoutParams(100, 100))
        bridge.attach()
        surface.layout(0, 0, 100, 100)
        bridge.applyInsetsApi30(surface, insets, 0)
        frame()
        assertEquals(7, reports.size)
        assertEquals(expected(), reports[6].surface)
        bridge.detach()
    }

    /** Compose draws a surface into a part of its one Android view. */
    @Test
    fun aSurfaceInsideAViewReportsItsOwnPlace() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val view = View(activity)
        activity.setContentView(view)
        layout(view, 400, 800)
        val reports = ArrayList<Report>()
        val publisher = WindowEvents.InsetsPublisher { _, _, bytes -> reports.add(Report(bytes)) }
        val reader = NvWindowInsetsBridge.CutoutReader()
        val cutout = DisplayCutout(AndroidInsets.of(0, 60, 0, 0), null, Rect(100, 0, 160, 60), null, null)
        reader.publish(view, 0, 0, 0, 0, cutout, 2f, publisher)
        assertEquals("before the first layout", 0, reports.size)
        reader.publish(view, 20, 40, 200, 300, cutout, 2f, publisher)
        assertEquals(listOf(10f, 20f, 100f, 150f), reports.single().surface)
        reader.publish(view, 20, 40, 200, 300, cutout, 2f, publisher)
        assertEquals("the same record is not pushed twice", 1, reports.size)
    }

    private data class CornersReport(val tl: Float, val tr: Float, val br: Float, val bl: Float, val continuous: Boolean)

    private fun decodeCorners(bytes: ByteArray): CornersReport {
        assertEquals(NvAbi.WINDOW_DISPLAY_CORNERS_BYTES, bytes.size)
        val b = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        return CornersReport(
            tl = b.getFloat(NvAbi.DISPLAY_CORNER_RADII_OFFSET_TOP_LEFT),
            tr = b.getFloat(NvAbi.DISPLAY_CORNER_RADII_OFFSET_TOP_RIGHT),
            br = b.getFloat(NvAbi.DISPLAY_CORNER_RADII_OFFSET_BOTTOM_RIGHT),
            bl = b.getFloat(NvAbi.DISPLAY_CORNER_RADII_OFFSET_BOTTOM_LEFT),
            continuous = b.getInt(NvAbi.DISPLAY_CORNER_RADII_OFFSET_CONTINUOUS) != 0,
        )
    }

    @Test
    fun displayCornersExtractedConvertedMaskedFollowedAndDeduped() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val decor = activity.window.decorView as FrameLayout
        val winW = decor.width
        val winH = decor.height
        assertTrue("activity decor laid out ($winW x $winH)", winW > 0 && winH > 0)

        val surface = View(activity)
        val corners = ArrayList<CornersReport>()
        val bridge = NvWindowInsetsBridge(surface, 2f, false) { svc, event, bytes ->
            if (event == NvAbi.EVENT_WINDOW_DISPLAY_CORNERS) {
                assertEquals(NvAbi.SERVICE_WINDOW, svc)
                corners.add(decodeCorners(bytes.copyOf()))
            }
        }
        val insets = WindowInsets.Builder()
            .setRoundedCorner(RoundedCorner.POSITION_TOP_LEFT, RoundedCorner(RoundedCorner.POSITION_TOP_LEFT, 88, 88, 88))
            .setRoundedCorner(RoundedCorner.POSITION_TOP_RIGHT, RoundedCorner(RoundedCorner.POSITION_TOP_RIGHT, 84, winW - 84, 84))
            .setRoundedCorner(RoundedCorner.POSITION_BOTTOM_RIGHT, RoundedCorner(RoundedCorner.POSITION_BOTTOM_RIGHT, 64, winW - 64, winH - 64))
            .setRoundedCorner(RoundedCorner.POSITION_BOTTOM_LEFT, RoundedCorner(RoundedCorner.POSITION_BOTTOM_LEFT, 60, 60, winH - 60))
            .build()
        fun frame() = surface.viewTreeObserver.dispatchOnPreDraw()

        decor.addView(surface, FrameLayout.LayoutParams(0, 0))
        bridge.attach()
        bridge.applyInsetsApi30(surface, insets, 0)
        frame()
        assertEquals("0x0 view has no place yet", 0, corners.size)

        // Full-screen surface inherits all 4 corners divided by density=2f, circular (continuous=false).
        surface.layout(0, 0, winW, winH)
        frame()
        assertEquals(1, corners.size)
        assertEquals(CornersReport(44f, 42f, 32f, 30f, false), corners.last())

        // Identical frame and identical insets deduplicate cleanly.
        frame()
        bridge.applyInsetsApi30(surface, insets, 0)
        assertEquals("steady-state deduplication", 1, corners.size)

        // Top-half embedded surface keeps only top-left & top-right corners.
        surface.layout(0, 0, winW, winH / 2)
        frame()
        assertEquals(2, corners.size)
        assertEquals(CornersReport(44f, 42f, 0f, 0f, false), corners.last())

        // Moving downward via translationY detaches from top edge -> all corners masked to 0.
        surface.translationY = 40f
        frame()
        assertEquals(3, corners.size)
        assertEquals(CornersReport(0f, 0f, 0f, 0f, false), corners.last())

        // Bottom-half surface keeps only bottom-right & bottom-left corners.
        surface.translationY = 0f
        surface.layout(0, winH / 2, winW, winH)
        frame()
        assertEquals(4, corners.size)
        assertEquals(CornersReport(0f, 0f, 32f, 30f, false), corners.last())

        // Density update resets dedup and re-scales radii (64/4=16, 60/4=15).
        bridge.setDensity(4f)
        bridge.applyInsetsApi30(surface, insets, 0)
        assertEquals(5, corners.size)
        assertEquals(CornersReport(0f, 0f, 16f, 15f, false), corners.last())

        bridge.detach()
    }

    @Test
    @Config(sdk = [30])
    fun displayCornersFallbackToZeroOnApi30() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val surface = View(activity)
        activity.setContentView(surface)
        val decor = activity.window.decorView
        surface.layout(0, 0, decor.width, decor.height)

        val corners = ArrayList<CornersReport>()
        val bridge = NvWindowInsetsBridge(surface, 2f, false) { _, event, bytes ->
            if (event == NvAbi.EVENT_WINDOW_DISPLAY_CORNERS) corners.add(decodeCorners(bytes.copyOf()))
        }
        bridge.applyInsetsApi30(surface, WindowInsets.Builder().build(), 0)
        assertEquals(1, corners.size)
        assertEquals(CornersReport(0f, 0f, 0f, 0f, false), corners.single())

        // Deduplicates repeated calls on API < 31 too.
        bridge.applyInsetsApi30(surface, WindowInsets.Builder().build(), 0)
        assertEquals(1, corners.size)
    }

    @Test
    @Config(sdk = [29])
    fun displayCornersFallbackToZeroOnLegacyApi29() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val surface = View(activity)
        activity.setContentView(surface)
        val decor = activity.window.decorView
        surface.layout(0, 0, decor.width, decor.height)

        val corners = ArrayList<CornersReport>()
        val bridge = NvWindowInsetsBridge(surface, 2f, false) { _, event, bytes ->
            if (event == NvAbi.EVENT_WINDOW_DISPLAY_CORNERS) corners.add(decodeCorners(bytes.copyOf()))
        }
        bridge.applySafeAreaLegacy(WindowInsets.Builder().build())
        assertEquals(1, corners.size)
        assertEquals(CornersReport(0f, 0f, 0f, 0f, false), corners.single())

        val raw = floatArrayOf(9f, 9f, 9f, 9f)
        NvDisplayCornersReader.readRoundedCornersPx(WindowInsets.Builder().build(), raw)
        assertEquals(listOf(0f, 0f, 0f, 0f), raw.toList())
    }

    @Test
    fun cutoutReaderHandlesNullRootViewSafelyWithoutNpe() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val nullRootView = object : View(activity) {
            override fun getRootView(): View? = null
        }
        val pushes = ArrayList<Int>()
        val publisher = WindowEvents.InsetsPublisher { _, event, _ -> pushes.add(event) }
        val reader = NvWindowInsetsBridge.CutoutReader()
        reader.publishInsets(nullRootView, 0, 0, 200, 400, WindowInsets.Builder().build(), 2f, publisher)
        assertEquals("null rootView must skip publishing without throwing NPE", 0, pushes.size)
    }

    private fun decodeSafeAreaBottomDp(bytes: ByteArray): Float =
        ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN).getFloat(8)

    @Test
    fun coldRelaunchResumeAndTransientZeroRepropagateBottomSafeAreaAndRequestApplyInsets() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        var currentRootInsets: WindowInsets? = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, 96, 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, 68))
            .build()
        var targetApplyRequests = 0
        var rootApplyRequests = 0
        val container = object : FrameLayout(activity) {
            override fun requestApplyInsets() {
                rootApplyRequests++
                super.requestApplyInsets()
            }
        }
        val surface = object : View(activity) {
            override fun getRootWindowInsets(): WindowInsets? = currentRootInsets
            override fun getRootView(): View = container
            override fun requestApplyInsets() {
                targetApplyRequests++
                super.requestApplyInsets()
            }
        }
        container.addView(surface)
        activity.setContentView(container)

        val safeBottoms = ArrayList<Float>()
        val bridge = NvWindowInsetsBridge(surface, 2f, false) { svc, event, bytes ->
            if (svc == NvAbi.SERVICE_WINDOW && event == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS) {
                safeBottoms.add(decodeSafeAreaBottomDp(bytes))
            }
        }

        // Cold attach with populated rootWindowInsets immediately delivers bottom inset on frame 1.
        bridge.attach()
        assertEquals(listOf(34f), safeBottoms)
        assertTrue("attach requests insets on root and target", targetApplyRequests >= 1 && rootApplyRequests >= 1)

        // Resume / relaunch repropagate() resets dedup and re-emits the 34dp bottom safe-area inset.
        val prevTargetReqs = targetApplyRequests
        val prevRootReqs = rootApplyRequests
        bridge.repropagate()
        assertEquals(listOf(34f, 34f), safeBottoms)
        assertTrue(targetApplyRequests > prevTargetReqs && rootApplyRequests > prevRootReqs)

        // Transient zero rootWindowInsets during night-mode/config transition preserves cached 34dp!
        currentRootInsets = WindowInsets.Builder().build()
        bridge.repropagate()
        assertEquals(listOf(34f, 34f, 34f), safeBottoms)

        // Null rootWindowInsets also falls back to cached 34dp instead of collapsing nav bar behind gesture pill.
        currentRootInsets = null
        bridge.repropagate()
        assertEquals(listOf(34f, 34f, 34f, 34f), safeBottoms)

        // Updated system bar height (e.g. switch to 3-button nav bar = 96px -> 48dp) replaces cache.
        currentRootInsets = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, 96))
            .build()
        bridge.repropagate()
        assertEquals(listOf(34f, 34f, 34f, 34f, 48f), safeBottoms)

        bridge.detach()
    }

    @Test
    fun surfaceNightModeConfigurationChangeRepropagatesBottomSafeAreaInsets() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val backend = FakeSurfaceBackend()
        val surface = NvAndroidViewSurface(activity, 1, backend)
        activity.setContentView(surface)

        val navInsets = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, 60, 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, 48))
            .build()
        surface.dispatchApplyWindowInsets(navInsets)

        val initialSafeEvents = backend.hostEvents.filter {
            it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS
        }
        assertTrue("initial safe-area event pushed", initialSafeEvents.isNotEmpty())
        val initialBottom = decodeSafeAreaBottomDp(initialSafeEvents.last().third!!)
        assertTrue("non-zero bottom inset pushed ($initialBottom)", initialBottom > 0f)

        val beforeCount = initialSafeEvents.size
        // Night-mode uiMode flip with identical densityDpi MUST still re-propagate bottom safe-area inset!
        val nightConfig = Configuration(activity.resources.configuration).apply {
            uiMode = (uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or Configuration.UI_MODE_NIGHT_YES
        }
        surface.dispatchConfigurationChanged(nightConfig)

        val afterSafeEvents = backend.hostEvents.filter {
            it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS
        }
        assertTrue("night-mode config change must re-propagate safe-area insets", afterSafeEvents.size > beforeCount)
        assertEquals(initialBottom, decodeSafeAreaBottomDp(afterSafeEvents.last().third!!), 0.01f)

        // Window focus return (notification shade / split-screen / nav-mode switch) also re-propagates.
        val beforeFocus = afterSafeEvents.size
        surface.onWindowFocusChanged(true)
        val afterFocusEvents = backend.hostEvents.filter {
            it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS
        }
        assertTrue("onWindowFocusChanged(true) must re-propagate safe-area insets", afterFocusEvents.size > beforeFocus)

        // Orientation change invalidates cached safe-area insets so stale portrait padding never bleeds.
        val landConfig = Configuration(nightConfig).apply {
            orientation = if (orientation == Configuration.ORIENTATION_LANDSCAPE) {
                Configuration.ORIENTATION_PORTRAIT
            } else {
                Configuration.ORIENTATION_LANDSCAPE
            }
        }
        surface.dispatchConfigurationChanged(landConfig)

        surface.destroy()
    }

    @Test
    fun authoritativeZeroInLaidOutImmersiveWindowIsNotOverwrittenByCacheAndDensityClearsCache() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        var currentRootInsets: WindowInsets? = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, 68))
            .build()
        val surface = object : View(activity) {
            override fun getRootWindowInsets(): WindowInsets? = currentRootInsets
        }
        activity.setContentView(surface)
        surface.layout(0, 0, 400, 800)

        val bottoms = ArrayList<Float>()
        val bridge = NvWindowInsetsBridge(surface, 2f, false) { svc, event, bytes ->
            if (svc == NvAbi.SERVICE_WINDOW && event == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS) {
                bottoms.add(decodeSafeAreaBottomDp(bytes))
            }
        }
        bridge.attach()
        assertEquals(listOf(34f), bottoms)

        // Laid-out view entering immersive fullscreen / Freeform receives authoritative 0f (not stale 34f).
        currentRootInsets = WindowInsets.Builder().build()
        bridge.repropagate()
        assertEquals(listOf(34f, 0f), bottoms)

        // Re-seed 34dp, then density change invalidates cache so null rootInsets does not emit stale 34dp.
        currentRootInsets = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, 68))
            .build()
        bridge.repropagate()
        assertEquals(listOf(34f, 0f, 34f), bottoms)
        bridge.setDensity(3f)
        currentRootInsets = null
        val beforeNull = bottoms.size
        bridge.repropagate()
        assertEquals("density change cleared stale safe-area cache", beforeNull, bottoms.size)

        bridge.detach()
    }
}
