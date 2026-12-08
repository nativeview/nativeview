package io.github.nativeview.appscene.showcase

import android.app.Application
import android.content.Intent
import android.content.pm.PackageManager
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
}
