package io.github.nativeview.appscene.showcase

import android.app.Application
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.os.Looper
import android.view.View
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.TextView
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.appscene.AndroidAppSceneHost
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AppPresence
import io.github.nativeview.hybrid.SceneState
import io.github.nativeview.hybrid.ScreenRect
import io.github.nativeview.hybrid.SurfaceLifecycleKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowDialog
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ShowcaseActivityTest {

    private fun findByDesc(activity: ShowcaseActivity, desc: String): View {
        val matches = ArrayList<View>()
        activity.window.decorView.findViewsWithText(matches, desc, View.FIND_VIEWS_WITH_CONTENT_DESCRIPTION)
        assertTrue("Expected view with contentDescription='$desc'", matches.isNotEmpty())
        return matches[0]
    }

    private fun relativeLuminance(color: Int): Double {
        fun channel(c: Int): Double {
            val s = c / 255.0
            return if (s <= 0.03928) s / 12.92 else ((s + 0.055) / 1.055).pow(2.4)
        }
        return 0.2126 * channel(Color.red(color)) +
            0.7152 * channel(Color.green(color)) +
            0.0722 * channel(Color.blue(color))
    }

    private fun contrastRatio(fg: Int, bg: Int): Double {
        val l1 = relativeLuminance(fg)
        val l2 = relativeLuminance(bg)
        return (max(l1, l2) + 0.05) / (min(l1, l2) + 0.05)
    }

    private fun assertReadablePalette(activity: ShowcaseActivity, expectDark: Boolean) {
        assertEquals(expectDark, activity.palette.isDark)

        val root = findByDesc(activity, ShowcaseActivity.TAG_ROOT)
        val rootBg = (root.background as ColorDrawable).color
        assertEquals(activity.palette.rootBg, rootBg)

        val heading = findByDesc(activity, ShowcaseActivity.TAG_HEADING) as TextView
        assertTrue(
            "Heading contrast on root must be >= 4.5",
            contrastRatio(heading.currentTextColor, rootBg) >= 4.5,
        )

        val status = findByDesc(activity, ShowcaseActivity.TAG_STATUS) as TextView
        val cardView = status.parent as View
        val cardBg = (cardView.background as GradientDrawable).color!!.defaultColor
        assertEquals(activity.palette.cardBg, cardBg)
        assertTrue(
            "Status text contrast on card must be >= 4.5",
            contrastRatio(status.currentTextColor, cardBg) >= 4.5,
        )

        val badgeInput = findByDesc(activity, ShowcaseActivity.TAG_BADGE_INPUT) as EditText
        val inputBg = (badgeInput.background as GradientDrawable).color!!.defaultColor
        assertTrue(
            "Input text contrast on input background must be >= 4.5",
            contrastRatio(badgeInput.currentTextColor, inputBg) >= 4.5,
        )

        val vetoCheck = findByDesc(activity, ShowcaseActivity.TAG_VETO_CHECK) as CheckBox
        assertTrue(
            "CheckBox text contrast on card must be >= 4.5",
            contrastRatio(vetoCheck.currentTextColor, cardBg) >= 4.5,
        )

        val openButton = findByDesc(activity, "btn:Open Sheet") as Button
        val buttonBg = (openButton.background as GradientDrawable).color!!.defaultColor
        assertTrue(
            "Button text contrast on button background must be >= 4.5",
            contrastRatio(openButton.currentTextColor, buttonBg) >= 4.5,
        )
    }

    @Test
    fun capabilitiesDisplaysBadgeAndPresenceContractOnPhone() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        val caps = activity.controller.capabilities
        assertTrue(caps.supportsSheet)
        assertTrue(caps.supportsAppBadge)
        assertFalse(caps.supportsAccessoryMode)
        assertFalse(caps.supportsStatusItemAnchor)
        assertFalse(caps.supportsMultiSurface)

        val displays = activity.controller.displays
        assertTrue("Expected at least one display", displays.isNotEmpty())
        assertTrue(displays.any { it.isPrimary })
        assertTrue(displays[0].boundsWidth > 0f)
        assertTrue(displays[0].boundsHeight > 0f)
        assertTrue(displays[0].scaleFactor > 0f)

        // Standard presence succeeds; Accessory & Adaptive honestly return UNSUPPORTED on Android.
        assertTrue(activity.controller.setAppPresence(AppPresence.Standard))
        assertFalse(activity.controller.setAppPresence(AppPresence.Accessory))
        assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, activity.controller.lastErrorStatus)
        assertFalse(activity.controller.setAppPresence(AppPresence.Adaptive))
        assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, activity.controller.lastErrorStatus)

        // Badge set & clear updates real AndroidAppSceneHost state.
        findByDesc(activity, "btn:Set Badge").performClick()
        assertEquals("3", activity.controller.host.lastBadgeLabel)
        assertEquals(3, activity.controller.host.lastBadgeCount)

        findByDesc(activity, "btn:Clear Badge").performClick()
        assertNull(activity.controller.host.lastBadgeLabel)
        assertEquals(0, activity.controller.host.lastBadgeCount)
    }

    @Test
    fun primaryAndSheetLifecycleTitleBoundsStateToggleAndCloseVeto() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        // Open Primary surface and rename/resize/focus it.
        val primaryId = activity.controller.openPrimary()
        assertNotNull(primaryId)
        val pid = primaryId!!
        assertTrue(activity.controller.setSurfaceTitle(pid, "Live Android Title"))
        assertEquals("Live Android Title", activity.title.toString())
        assertTrue(activity.controller.bumpSurfaceBounds(pid))
        assertTrue(activity.controller.focusSurface(pid))
        assertTrue(activity.controller.lifecycleEvents.contains(pid to SurfaceLifecycleKind.Focused))

        // Open modal Sheet -> presents a real Android Dialog.
        val sheetId = activity.controller.openSheet(hibernateOnDismiss = false)
        assertNotNull(sheetId)
        val sid = sheetId!!
        assertEquals(1, activity.controller.host.activeDialogCount())
        assertTrue(activity.controller.lifecycleEvents.contains(sid to SurfaceLifecycleKind.Opened))

        // Transition Sheet state: Minimized -> Hibernated (dismisses dialog) -> Normal (re-presents dialog).
        assertTrue(activity.controller.setSurfaceState(sid, SceneState.Minimized))
        assertTrue(activity.controller.stateEvents.contains(sid to SceneState.Minimized))

        assertTrue(activity.controller.setSurfaceState(sid, SceneState.Hibernated))
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(0, activity.controller.host.activeDialogCount())
        assertTrue(activity.controller.lifecycleEvents.contains(sid to SurfaceLifecycleKind.Hibernated))

        assertTrue(activity.controller.setSurfaceState(sid, SceneState.Normal))
        assertEquals(1, activity.controller.host.activeDialogCount())
        assertTrue(activity.controller.lifecycleEvents.contains(sid to SurfaceLifecycleKind.Shown))

        // Enable close veto -> graceful close keeps the sheet alive and Dialog showing.
        (findByDesc(activity, ShowcaseActivity.TAG_VETO_CHECK) as CheckBox).isChecked = true
        assertTrue(activity.controller.vetoCloseRequests)
        assertTrue(activity.controller.closeSurface(sid, force = false))
        assertTrue(activity.controller.lifecycleEvents.contains(sid to SurfaceLifecycleKind.CloseRequested))
        assertTrue(activity.controller.surfaces.any { it.id == sid })
        assertEquals(1, activity.controller.host.activeDialogCount())

        // Disable close veto -> graceful close allows close and dismisses the Dialog.
        (findByDesc(activity, ShowcaseActivity.TAG_VETO_CHECK) as CheckBox).isChecked = false
        assertTrue(activity.controller.closeSurface(sid, force = false))
        shadowOf(Looper.getMainLooper()).idle()
        assertFalse(activity.controller.surfaces.any { it.id == sid })
        assertEquals(0, activity.controller.host.activeDialogCount())
        assertTrue(activity.controller.lifecycleEvents.contains(sid to SurfaceLifecycleKind.Closed))

        // Toggle singleton hibernating sheet: open -> hibernate -> re-show same id -> force close.
        val toggled1 = activity.controller.toggleSheet(hibernateOnDismiss = true)
        assertNotNull(toggled1)
        assertEquals(1, activity.controller.host.activeDialogCount())
        val toggled2 = activity.controller.toggleSheet(hibernateOnDismiss = true)
        assertNull(toggled2)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(0, activity.controller.host.activeDialogCount())
        val toggled3 = activity.controller.toggleSheet(hibernateOnDismiss = true)
        assertEquals(toggled1, toggled3)
        assertEquals(1, activity.controller.host.activeDialogCount())
        assertTrue(activity.controller.closeSurface(toggled1!!, force = true))
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(0, activity.controller.host.activeDialogCount())
    }

    @Test
    @Config(sdk = [34], qualifiers = "sw600dp")
    fun tabletModeEnablesMultiSurfaceAndLaunchesAdjacentSecondaryActivity() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        shadowOf(app.packageManager).setSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE, true)

        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        val caps = activity.controller.capabilities
        assertTrue("sw600dp tablet must report supportsMultiSurface=true", caps.supportsMultiSurface)
        assertTrue("sw600dp tablet must report supportsAnchoredFlyout=true", caps.supportsAnchoredFlyout)
        assertTrue("FEATURE_PICTURE_IN_PICTURE must report supportsPip=true", caps.supportsPip)

        val secondaryId = activity.controller.openSecondary()
        assertNotNull(secondaryId)
        val launched = shadowOf(activity).nextStartedActivity
        assertNotNull("Opening Secondary surface on tablet must launch adjacent Intent", launched)
        assertTrue((launched.flags and Intent.FLAG_ACTIVITY_LAUNCH_ADJACENT) != 0)
        assertEquals(secondaryId, launched.getIntExtra(AndroidAppSceneHost.EXTRA_NV_SURFACE_ID, -1))
        assertEquals("settings", launched.getStringExtra(AndroidAppSceneHost.EXTRA_NV_SURFACE_KEY))
    }

    @Test
    fun allPolicyValidationProbesRejectWithInvalidArgAndPreserveState() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        assertTrue(activity.controller.setAppBadge("5"))
        assertTrue(activity.controller.runAllValidationProbes())
        assertNull(activity.controller.lastError)
        assertEquals("5", activity.controller.host.lastBadgeLabel)
        assertTrue(activity.controller.surfaces.isEmpty())
    }

    @Test
    fun lightAndDarkPalettesMaintainReadableContrast() {
        val lightController = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        assertReadablePalette(lightController.get(), expectDark = false)
    }

    @Test
    @Config(sdk = [34], qualifiers = "+night")
    fun darkModePaletteMaintainsReadableContrast() {
        val darkController = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        assertReadablePalette(darkController.get(), expectDark = true)
    }

    @Test
    fun recreationPreservesDraftsAndOnDestroyClosesHostAndDialogsCleanly() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        (findByDesc(activity, ShowcaseActivity.TAG_BADGE_INPUT) as EditText).setText("9")
        (findByDesc(activity, ShowcaseActivity.TAG_TITLE_INPUT) as EditText).setText("Persisted Title")
        (findByDesc(activity, ShowcaseActivity.TAG_VETO_CHECK) as CheckBox).isChecked = true

        val recreated = controller.recreate()
        val recreatedActivity = recreated.get()
        assertTrue(recreatedActivity.controller.vetoCloseRequests)
        assertEquals("9", (findByDesc(recreatedActivity, ShowcaseActivity.TAG_BADGE_INPUT) as EditText).text.toString())
        assertEquals("Persisted Title", (findByDesc(recreatedActivity, ShowcaseActivity.TAG_TITLE_INPUT) as EditText).text.toString())

        // Open a live sheet dialog and verify onDestroy cleans up host & dialogs.
        assertNotNull(recreatedActivity.controller.openSheet(hibernateOnDismiss = false))
        assertEquals(1, recreatedActivity.controller.host.activeDialogCount())

        recreated.pause().stop().destroy()
        shadowOf(Looper.getMainLooper()).idle()

        assertEquals(0, recreatedActivity.controller.host.activeDialogCount())
        assertTrue(recreatedActivity.controller.surfaces.isEmpty())
    }

    @Test
    fun phoneSecondaryReturnsUnsupportedAndOpenPipSucceedsWithFeature() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        shadowOf(app.packageManager).setSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE, true)

        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        // Phone (non-tablet, non-multiwindow) rejects Secondary with UNSUPPORTED.
        assertNull(activity.controller.openSecondary())
        assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, activity.controller.lastErrorStatus)

        // With FEATURE_PICTURE_IN_PICTURE enabled, openPip succeeds and opens a PiP surface.
        assertTrue(activity.controller.capabilities.supportsPip)
        val pipId = activity.controller.openPip()
        assertNotNull("Expected openPip() to succeed when PiP feature is present", pipId)
        assertTrue(activity.controller.surfaces.any { it.id == pipId })
        assertTrue(activity.controller.lifecycleEvents.contains(pipId!! to SurfaceLifecycleKind.Opened))
    }

    @Test
    fun nativeBottomSheetDialogDismissTriggersDismissedOutsideForCloseAndHibernate() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        // Non-hibernating sheet: native Dialog.dismiss() emits DismissedOutside + Closed.
        val sheetId = activity.controller.openSheet(hibernateOnDismiss = false)!!
        val dialog1 = ShadowDialog.getLatestDialog()
        assertNotNull(dialog1)
        assertTrue(dialog1.isShowing)
        dialog1.dismiss()
        shadowOf(Looper.getMainLooper()).idle()

        assertTrue(activity.controller.lifecycleEvents.contains(sheetId to SurfaceLifecycleKind.DismissedOutside))
        assertTrue(activity.controller.lifecycleEvents.contains(sheetId to SurfaceLifecycleKind.Closed))
        assertFalse(activity.controller.surfaces.any { it.id == sheetId })
        assertEquals(0, activity.controller.host.activeDialogCount())

        // Hibernating sheet: native Dialog.dismiss() emits DismissedOutside + Hibernated and retains surface.
        val hibId = activity.controller.openSheet(hibernateOnDismiss = true)!!
        val dialog2 = ShadowDialog.getLatestDialog()
        assertNotNull(dialog2)
        assertTrue(dialog2.isShowing)
        dialog2.dismiss()
        shadowOf(Looper.getMainLooper()).idle()

        assertTrue(activity.controller.lifecycleEvents.contains(hibId to SurfaceLifecycleKind.DismissedOutside))
        assertTrue(activity.controller.lifecycleEvents.contains(hibId to SurfaceLifecycleKind.Hibernated))
        assertEquals(SceneState.Hibernated, activity.controller.surfaces.first { it.id == hibId }.state)
        assertEquals(0, activity.controller.host.activeDialogCount())
    }

    @Test
    fun configurationAndMultiWindowChangesRefreshCapabilitiesAndDisplays() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        assertFalse(activity.controller.capabilities.supportsMultiSurface)

        // Entering multi-window mode + onMultiWindowModeChanged refreshes capabilities to multi-surface=true.
        shadowOf(activity).setInMultiWindowMode(true)
        val newConfig = Configuration(activity.resources.configuration)
        activity.onMultiWindowModeChanged(true, newConfig)
        assertTrue(
            "onMultiWindowModeChanged must refresh capabilities",
            activity.controller.capabilities.supportsMultiSurface,
        )
        val statusAfterMw = (findByDesc(activity, ShowcaseActivity.TAG_STATUS) as TextView).text.toString()
        assertTrue(statusAfterMw.contains("multi=true"))

        // Exiting multi-window + onConfigurationChanged refreshes capabilities back to multi-surface=false.
        shadowOf(activity).setInMultiWindowMode(false)
        activity.onConfigurationChanged(newConfig)
        assertFalse(
            "onConfigurationChanged must refresh capabilities",
            activity.controller.capabilities.supportsMultiSurface,
        )
        val statusAfterCfg = (findByDesc(activity, ShowcaseActivity.TAG_STATUS) as TextView).text.toString()
        assertTrue(statusAfterCfg.contains("multi=false"))
    }

    @Test
    fun adjacentSecondaryIntentExtrasDisplayIdentityAndTitle() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        val intent = Intent(app, ShowcaseActivity::class.java).apply {
            putExtra(AndroidAppSceneHost.EXTRA_NV_SURFACE_ID, 42)
            putExtra(AndroidAppSceneHost.EXTRA_NV_SURFACE_KEY, "inspector")
            putExtra(AndroidAppSceneHost.EXTRA_NV_SURFACE_TITLE, "Inspector Panel")
        }
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java, intent).setup()
        val activity = controller.get()

        assertEquals(42, activity.launchedSurfaceId)
        assertEquals("inspector", activity.launchedSurfaceKey)
        assertEquals("Inspector Panel", activity.launchedSurfaceTitle)
        assertEquals("Inspector Panel", activity.title.toString())

        val heading = (findByDesc(activity, ShowcaseActivity.TAG_HEADING) as TextView).text.toString()
        assertTrue(heading.contains("Inspector Panel"))
        assertTrue(heading.contains("#42"))

        val banner = (findByDesc(activity, ShowcaseActivity.TAG_SECONDARY_BANNER) as TextView).text.toString()
        assertTrue(banner.contains("#42"))
        assertTrue(banner.contains("inspector"))
        assertTrue(banner.contains("Inspector Panel"))

        val titleDraft = (findByDesc(activity, ShowcaseActivity.TAG_TITLE_INPUT) as EditText).text.toString()
        assertEquals("Inspector Panel", titleDraft)
    }

    @Test
    fun singletonReusePreservesTitleAndBoundsAndGracefulClosePreservesLastOpAndCausalOrder() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        val pid = activity.controller.openPrimary()!!
        val customBounds = ScreenRect(32f, 48f, 640f, 480f)
        assertTrue(activity.controller.setSurfaceTitle(pid, "Custom Primary Title"))
        assertTrue(activity.controller.setSurfaceBounds(pid, customBounds))

        // Re-opening the same singleton via openPrimary() must preserve custom title and bounds.
        assertEquals(pid, activity.controller.openPrimary())
        val trackedPrimary = activity.controller.surfaces.first { it.id == pid }
        assertEquals("Custom Primary Title", trackedPrimary.title)
        assertEquals(customBounds, trackedPrimary.bounds)
        assertEquals(SceneState.Normal, trackedPrimary.state)

        // Same for hibernated singleton sheet re-opened via toggleSheet().
        val sheetId = activity.controller.toggleSheet(hibernateOnDismiss = true)!!
        val sheetBounds = ScreenRect(10f, 20f, 400f, 300f)
        assertTrue(activity.controller.setSurfaceTitle(sheetId, "Renamed Sheet"))
        assertTrue(activity.controller.setSurfaceBounds(sheetId, sheetBounds))
        assertNull(activity.controller.toggleSheet(hibernateOnDismiss = true))
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(sheetId, activity.controller.toggleSheet(hibernateOnDismiss = true))
        val trackedSheet = activity.controller.surfaces.first { it.id == sheetId }
        assertEquals("Renamed Sheet", trackedSheet.title)
        assertEquals(sheetBounds, trackedSheet.bounds)

        // Graceful close with auto-allow: _lastOperation stays "Allowed close for #..." and log order is causal.
        activity.controller.clearLog()
        activity.controller.vetoCloseRequests = false
        assertTrue(activity.controller.closeSurface(pid, force = false))
        assertEquals("Allowed close for #$pid", activity.controller.lastOperation)
        assertFalse(activity.controller.surfaces.any { it.id == pid })

        val reqEntry = activity.controller.events.first { it.action == "closeSurface" }
        val closeReqEntry = activity.controller.events.first {
            it.action == "lifecycle" && it.detail.contains("CloseRequested")
        }
        val closedEntry = activity.controller.events.first {
            it.action == "lifecycle" && it.detail.contains("Closed")
        }
        assertTrue(
            "closeSurface REQ must precede CloseRequested in causal log order",
            reqEntry.sequence < closeReqEntry.sequence,
        )
        assertTrue(
            "CloseRequested must precede Closed in causal log order",
            closeReqEntry.sequence < closedEntry.sequence,
        )
    }

    @Test
    fun surfaceRowsAllowSwitchingSelectionAndUpdateTitleInputAndInvalidBoundsRejected() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        val pid = activity.controller.openPrimary()!!
        assertTrue(activity.controller.setSurfaceTitle(pid, "First Surface"))
        val sid = activity.controller.openSheet(hibernateOnDismiss = false)!!
        assertTrue(activity.controller.setSurfaceTitle(sid, "Second Surface"))
        shadowOf(Looper.getMainLooper()).idle()

        // Currently selected is sid; tapping surface_row:pid switches selection and updates titleInput.
        assertEquals(sid, activity.controller.selectedSurfaceId)
        findByDesc(activity, "${ShowcaseActivity.TAG_SURFACE_ROW_PREFIX}$pid").performClick()
        assertEquals(pid, activity.controller.selectedSurfaceId)
        assertEquals(
            "First Surface",
            (findByDesc(activity, ShowcaseActivity.TAG_TITLE_INPUT) as EditText).text.toString(),
        )

        // Tapping surface_row:sid switches back and updates titleInput.
        findByDesc(activity, "${ShowcaseActivity.TAG_SURFACE_ROW_PREFIX}$sid").performClick()
        assertEquals(sid, activity.controller.selectedSurfaceId)
        assertEquals(
            "Second Surface",
            (findByDesc(activity, ShowcaseActivity.TAG_TITLE_INPUT) as EditText).text.toString(),
        )

        // Invalid setSurfaceBounds rects on an open surface reject with INVALID_ARG and preserve bounds.
        val beforeBounds = activity.controller.surfaces.first { it.id == pid }.bounds
        assertFalse(activity.controller.setSurfaceBounds(pid, ScreenRect(0f, 0f, 0f, 100f)))
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, activity.controller.lastErrorStatus)
        assertFalse(activity.controller.setSurfaceBounds(pid, ScreenRect(Float.NaN, 0f, 100f, 100f)))
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, activity.controller.lastErrorStatus)
        assertFalse(activity.controller.setSurfaceBounds(pid, ScreenRect(0f, 0f, 100f, Float.POSITIVE_INFINITY)))
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, activity.controller.lastErrorStatus)
        assertEquals(beforeBounds, activity.controller.surfaces.first { it.id == pid }.bounds)
    }

    @Test
    fun malformedIntentExtrasFallBackSafelyWithoutCrashing() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        val throwingIntent = object : Intent(app, ShowcaseActivity::class.java) {
            override fun getIntExtra(name: String?, defaultValue: Int): Int {
                throw android.os.BadParcelableException("corrupt parcelable extra")
            }

            override fun getStringExtra(name: String?): String? {
                throw android.os.BadParcelableException("corrupt parcelable extra")
            }
        }
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java, throwingIntent).setup()
        val activity = controller.get()
        try {
            assertNull(activity.launchedSurfaceId)
            assertNull(activity.launchedSurfaceKey)
            assertNull(activity.launchedSurfaceTitle)
            val heading = (findByDesc(activity, ShowcaseActivity.TAG_HEADING) as TextView).text.toString()
            assertEquals("NV App Scene Showcase", heading)
        } finally {
            controller.destroy()
        }
    }

    @Test
    fun gracefulCloseUpdatesLastOperationForVetoedAndManualRespondModes() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()
        try {
            val pid = activity.controller.openPrimary()!!

            // 1. autoRespondCloseRequests = true, vetoCloseRequests = true -> "Vetoed close for #<id>".
            activity.controller.autoRespondCloseRequests = true
            activity.controller.vetoCloseRequests = true
            assertTrue(activity.controller.closeSurface(pid, force = false))
            assertEquals("Vetoed close for #$pid", activity.controller.lastOperation)
            assertTrue(activity.controller.surfaces.any { it.id == pid })
            assertFalse(activity.controller.surfaces.first { it.id == pid }.closePending)

            // 2. autoRespondCloseRequests = false -> "Close requested for #<id>" and closePending stays true.
            activity.controller.autoRespondCloseRequests = false
            assertTrue(activity.controller.closeSurface(pid, force = false))
            assertEquals("Close requested for #$pid", activity.controller.lastOperation)
            assertTrue(activity.controller.surfaces.first { it.id == pid }.closePending)

            // Explicit allow completes the pending close.
            assertTrue(activity.controller.respondCloseRequest(pid, allow = true))
            assertEquals("Allowed close for #$pid", activity.controller.lastOperation)
            assertFalse(activity.controller.surfaces.any { it.id == pid })
        } finally {
            controller.destroy()
        }
    }
}
