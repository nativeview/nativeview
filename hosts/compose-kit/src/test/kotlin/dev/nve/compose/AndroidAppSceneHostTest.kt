package dev.nve.compose

import android.app.Activity
import android.app.Application
import android.content.Intent
import android.content.res.Configuration
import androidx.activity.ComponentActivity
import androidx.test.core.app.ApplicationProvider
import dev.nve.appscene.AndroidAppSceneHost
import dev.nve.appscene.SheetPresenterDelegate
import dev.nve.host.WireCodec
import dev.nve.hybrid.AppPresence
import dev.nve.hybrid.DismissPolicy
import dev.nve.hybrid.FlyoutAnchorKind
import dev.nve.hybrid.SceneState
import dev.nve.hybrid.ScreenRect
import dev.nve.hybrid.SurfaceLifecycleKind
import dev.nve.hybrid.SurfaceOpenSpec
import dev.nve.hybrid.SurfaceRole
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class AndroidAppSceneHostTest {
    private val app: Application
        get() = ApplicationProvider.getApplicationContext()

    @Test
    fun capabilitiesReflectPhoneVsTabletAndDesktopModeHonestly() {
        val controller = Robolectric.buildActivity(ComponentActivity::class.java).create()
        val activity = controller.get()
        val host = AndroidAppSceneHost(app, activity)

        // Default phone config (< 600dp): multi-surface false, sheet + pip + badge true.
        activity.resources.configuration.smallestScreenWidthDp = 390
        val phoneCaps = host.capabilities(0L)
        assertFalse(phoneCaps.supportsAccessoryMode)
        assertFalse(phoneCaps.supportsStatusItemAnchor)
        assertTrue(phoneCaps.supportsSheet)
        assertTrue(phoneCaps.supportsPip)
        assertTrue(phoneCaps.supportsAppBadge)
        assertFalse(phoneCaps.supportsMultiSurface)

        // Tablet / unfolded foldable (>= 600dp): supportsMultiSurface == true.
        activity.resources.configuration.smallestScreenWidthDp = 720
        assertTrue(host.capabilities(0L).supportsMultiSurface)

        // Desktop / DeX UI mode also enables multi-surface.
        activity.resources.configuration.smallestScreenWidthDp = 400
        activity.resources.configuration.uiMode =
            (activity.resources.configuration.uiMode and Configuration.UI_MODE_TYPE_MASK.inv()) or
                Configuration.UI_MODE_TYPE_DESK
        assertTrue(host.capabilities(0L).supportsMultiSurface)

        controller.destroy()
    }

    @Test
    fun secondaryLaunchesAdjacentActivityAndPipEntersPictureInPicture() {
        val controller = Robolectric.buildActivity(ComponentActivity::class.java).create()
        val activity = controller.get()
        activity.resources.configuration.smallestScreenWidthDp = 800

        var launchedIntent: Intent? = null
        var pipDimensions: Pair<Float, Float>? = null
        val lifecycle = ArrayList<Pair<Int, SurfaceLifecycleKind>>()
        val host = AndroidAppSceneHost(
            context = app,
            activity = activity,
            secondaryLauncher = { _, intent -> launchedIntent = intent },
            pipLauncher = { _, w, h ->
                pipDimensions = Pair(w, h)
                true
            },
            lifecycleEmitter = { _, id, kind ->
                lifecycle.add(Pair(id, kind))
                WireCodec.ModStatus.OK.code
            },
        )

        val secId = host.openSurface(
            0L,
            SurfaceOpenSpec(
                surfaceKey = "settings",
                singleton = true,
                role = SurfaceRole.Secondary,
                title = "Settings",
                initialBounds = ScreenRect(0f, 0f, 640f, 480f),
            ),
        )
        assertTrue(secId > 0)
        val intent = launchedIntent
        assertNotNull("expected Secondary to launch adjacent Activity intent", intent)
        val expectedFlags = Intent.FLAG_ACTIVITY_LAUNCH_ADJACENT or Intent.FLAG_ACTIVITY_NEW_TASK
        assertEquals(expectedFlags, intent!!.flags and expectedFlags)
        assertEquals(secId, intent.getIntExtra(AndroidAppSceneHost.EXTRA_NVE_SURFACE_ID, -1))
        assertEquals("settings", intent.getStringExtra(AndroidAppSceneHost.EXTRA_NVE_SURFACE_KEY))

        val pipId = host.openSurface(
            0L,
            SurfaceOpenSpec(
                surfaceKey = "player",
                singleton = true,
                role = SurfaceRole.PictureInPicture,
                title = "Player",
                initialBounds = ScreenRect(0f, 0f, 320f, 180f),
            ),
        )
        assertTrue(pipId > secId)
        assertEquals(Pair(320f, 180f), pipDimensions)

        assertTrue(lifecycle.contains(Pair(secId, SurfaceLifecycleKind.Opened)))
        assertTrue(lifecycle.contains(Pair(pipId, SurfaceLifecycleKind.Opened)))
        controller.destroy()
    }

    @Test
    fun sheetToggleBadgeDisplaysAndUnsupportedPresenceHandledCleanly() {
        val controller = Robolectric.buildActivity(ComponentActivity::class.java).create()
        val activity = controller.get()

        val presentedSheets = ArrayList<Int>()
        val dismissedSheets = ArrayList<Int>()
        val sheetDelegate = object : SheetPresenterDelegate {
            override fun presentSheet(
                activity: Activity,
                surfaceId: Int,
                title: String,
                transientDismiss: Boolean,
                onDismiss: () -> Unit,
            ) {
                presentedSheets.add(surfaceId)
            }

            override fun dismissSheet(surfaceId: Int) {
                dismissedSheets.add(surfaceId)
            }
        }
        val badges = ArrayList<Pair<String?, Int>>()
        val states = ArrayList<Pair<Int, SceneState>>()
        val host = AndroidAppSceneHost(
            context = app,
            activity = activity,
            badgeHelper = { _, label, count -> badges.add(Pair(label, count)) },
            sheetPresenter = sheetDelegate,
            stateEmitter = { _, id, st ->
                states.add(Pair(id, st))
                WireCodec.ModStatus.OK.code
            },
        )

        // Accessory/Adaptive presence must be honestly rejected.
        host.setAppPresence(0L, AppPresence.Standard)
        try {
            host.setAppPresence(0L, AppPresence.Accessory)
            fail("Accessory presence must be UNSUPPORTED on Android")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode())
        }

        // Badge updates & validation.
        host.setAppBadge(0L, "12")
        host.setAppBadge(0L, "NEW")
        host.setAppBadge(0L, null)
        assertEquals(listOf(Pair("12", 12), Pair("NEW", 1), Pair(null, 0)), badges)
        try {
            host.setAppBadge(0L, "bad\u0000ctl")
            fail("control chars in badge must be rejected")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
        }

        // StatusItem anchor is honestly UNSUPPORTED on Android.
        try {
            host.openSurface(
                0L,
                SurfaceOpenSpec(
                    surfaceKey = "tray",
                    role = SurfaceRole.AnchoredFlyout,
                    anchorKind = FlyoutAnchorKind.StatusItem,
                    anchorId = 1,
                    initialBounds = ScreenRect(0f, 0f, 300f, 200f),
                ),
            )
            fail("StatusItem flyout must be UNSUPPORTED on Android")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode())
        }

        // Primary + Sheet toggle open / close cycle.
        val rootId = host.openSurface(
            0L,
            SurfaceOpenSpec(
                surfaceKey = "root",
                singleton = true,
                role = SurfaceRole.Primary,
                title = "App",
                initialBounds = ScreenRect(0f, 0f, 400f, 800f),
            ),
        )
        val sheetSpec = SurfaceOpenSpec(
            surfaceKey = "details",
            singleton = true,
            role = SurfaceRole.Sheet,
            title = "Details",
            parentSurfaceId = rootId,
            dismiss = DismissPolicy.Transient,
            initialBounds = ScreenRect(0f, 0f, 400f, 360f),
        )
        val sheetId = host.toggleSurface(0L, sheetSpec)
        assertNotNull(sheetId)
        assertEquals(listOf(sheetId!!), presentedSheets)
        assertNull(host.toggleSurface(0L, sheetSpec))
        assertEquals(listOf(sheetId), dismissedSheets)

        // listDisplays returns at least one primary display with positive metrics.
        val displays = host.listDisplays(0L)
        assertTrue(displays.isNotEmpty())
        assertTrue(displays[0].isPrimary)
        assertTrue(displays[0].boundsWidth > 0f && displays[0].boundsHeight > 0f)
        assertTrue(displays[0].scaleFactor > 0f)

        controller.destroy()
    }
}
