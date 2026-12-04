package io.github.nativeview.compose

import android.app.Activity
import android.app.Application
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.os.Handler
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.appscene.AndroidAppSceneHost
import io.github.nativeview.appscene.SheetPresenterDelegate
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AppPresence
import io.github.nativeview.hybrid.DismissPolicy
import io.github.nativeview.hybrid.FlyoutAnchorKind
import io.github.nativeview.hybrid.NvAppSceneSurfacePolicy
import io.github.nativeview.hybrid.SceneState
import io.github.nativeview.hybrid.ScreenRect
import io.github.nativeview.hybrid.SurfaceLifecycleKind
import io.github.nativeview.hybrid.SurfaceOpenSpec
import io.github.nativeview.hybrid.SurfaceRole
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
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowDialog
import org.robolectric.shadows.ShadowLooper
import java.util.concurrent.Executor
import java.util.concurrent.atomic.AtomicInteger

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class AndroidAppSceneHostTest {
    private val app: Application
        get() = ApplicationProvider.getApplicationContext()

    @Test
    fun capabilitiesReflectPhoneVsTabletAndPipFeatureHonestly() {
        val controller = Robolectric.buildActivity(ComponentActivity::class.java).create()
        val activity = controller.get()
        val pmShadow = shadowOf(app.packageManager)
        pmShadow.setSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE, false)
        val host = AndroidAppSceneHost(app, activity)

        // Default phone config (< 600dp) without PiP feature: multi-surface, flyout & pip all false.
        activity.resources.configuration.smallestScreenWidthDp = 390
        val phoneCaps = host.capabilities(0L)
        assertFalse(phoneCaps.supportsAccessoryMode)
        assertFalse(phoneCaps.supportsStatusItemAnchor)
        assertTrue(phoneCaps.supportsSheet)
        assertFalse(phoneCaps.supportsPip)
        assertTrue(phoneCaps.supportsAppBadge)
        assertFalse(phoneCaps.supportsMultiSurface)
        assertFalse(phoneCaps.supportsAnchoredFlyout)

        // AnchoredFlyout and PiP must be rejected honestly when capabilities are false.
        try {
            host.openSurface(
                0L,
                SurfaceOpenSpec(
                    surfaceKey = "pip",
                    role = SurfaceRole.PictureInPicture,
                    initialBounds = ScreenRect(0f, 0f, 320f, 180f),
                ),
            )
            fail("PiP must fail UNSUPPORTED when FEATURE_PICTURE_IN_PICTURE is absent")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode())
        }

        // Enabling FEATURE_PICTURE_IN_PICTURE flips supportsPip to true.
        pmShadow.setSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE, true)
        assertTrue(host.capabilities(0L).supportsPip)

        // Tablet / unfolded foldable (>= 600dp): supportsMultiSurface & supportsAnchoredFlyout == true.
        activity.resources.configuration.smallestScreenWidthDp = 720
        val tabletCaps = host.capabilities(0L)
        assertTrue(tabletCaps.supportsMultiSurface)
        assertTrue(tabletCaps.supportsAnchoredFlyout)

        // Desktop / DeX UI mode also enables multi-surface.
        activity.resources.configuration.smallestScreenWidthDp = 400
        activity.resources.configuration.uiMode =
            (activity.resources.configuration.uiMode and Configuration.UI_MODE_TYPE_MASK.inv()) or
                Configuration.UI_MODE_TYPE_DESK
        assertTrue(host.capabilities(0L).supportsMultiSurface)

        host.close()
        controller.destroy()
    }

    @Test
    fun secondaryLaunchesAdjacentActivityAndPipEntersPictureInPicture() {
        val controller = Robolectric.buildActivity(ComponentActivity::class.java).create()
        val activity = controller.get()
        activity.resources.configuration.smallestScreenWidthDp = 800
        shadowOf(app.packageManager).setSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE, true)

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
        val expectedFlags = Intent.FLAG_ACTIVITY_LAUNCH_ADJACENT or
            Intent.FLAG_ACTIVITY_NEW_TASK or
            Intent.FLAG_ACTIVITY_MULTIPLE_TASK
        assertEquals(expectedFlags, intent!!.flags and expectedFlags)
        assertEquals(secId, intent.getIntExtra(AndroidAppSceneHost.EXTRA_NV_SURFACE_ID, -1))
        assertEquals("settings", intent.getStringExtra(AndroidAppSceneHost.EXTRA_NV_SURFACE_KEY))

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

        // Direct PiP aspect-ratio helper handles degenerate (0, 0) and extreme ratios without NaN.
        val zeroRatio = AndroidAppSceneHost.clampPipAspectRatio(0, 0)
        assertEquals(1, zeroRatio.numerator)
        assertEquals(1, zeroRatio.denominator)
        assertEquals(android.util.Rational(235, 100), AndroidAppSceneHost.clampPipAspectRatio(1000, 100))
        assertEquals(android.util.Rational(42, 100), AndroidAppSceneHost.clampPipAspectRatio(100, 1000))

        // Exercise real enterActivityPip path without panicking under Robolectric.
        host.enterActivityPip(activity, 320f, 180f)

        assertTrue(lifecycle.contains(Pair(secId, SurfaceLifecycleKind.Opened)))
        assertTrue(lifecycle.contains(Pair(pipId, SurfaceLifecycleKind.Opened)))
        host.close()
        controller.destroy()
    }

    @Test
    fun sheetToggleBadgeDisplaysPolicyValidationAndUnsupportedPresence() {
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
        val host = AndroidAppSceneHost(
            context = app,
            activity = activity,
            badgeHelper = { _, label, count -> badges.add(Pair(label, count)) },
            sheetPresenter = sheetDelegate,
        )

        // Accessory/Adaptive presence must be honestly rejected.
        host.setAppPresence(0L, AppPresence.Standard)
        try {
            host.setAppPresence(0L, AppPresence.Accessory)
            fail("Accessory presence must be UNSUPPORTED on Android")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode())
        }

        // Badge updates, overflow clamping, negative handling, and validation.
        host.setAppBadge(0L, "12")
        host.setAppBadge(0L, "NEW")
        host.setAppBadge(0L, "-5")
        host.setAppBadge(0L, "99999999999999999999")
        host.setAppBadge(0L, null)
        assertEquals(
            listOf(
                Pair("12", 12),
                Pair("NEW", 1),
                Pair("-5", 1),
                Pair("99999999999999999999", Int.MAX_VALUE),
                Pair(null, 0),
            ),
            badges,
        )
        try {
            host.setAppBadge(0L, "bad\u0000ctl")
            fail("control chars in badge must be rejected")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
        }

        // Default broadcast badge path works without custom badgeHelper.
        val defaultBadgeHost = AndroidAppSceneHost(app, activity)
        defaultBadgeHost.setAppBadge(0L, "7")
        assertEquals(7, defaultBadgeHost.lastBadgeCount)
        defaultBadgeHost.close()

        // Single-source policy validation rejects over-long surfaceKey and unknown WindowFlags bits.
        try {
            host.openSurface(
                0L,
                SurfaceOpenSpec(
                    surfaceKey = "k".repeat(NvAppSceneSurfacePolicy.MAX_SURFACE_KEY_BYTES + 1),
                    initialBounds = ScreenRect(0f, 0f, 300f, 200f),
                ),
            )
            fail("over-long surfaceKey must fail INVALID_ARG")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
        }
        try {
            host.openSurface(
                0L,
                SurfaceOpenSpec(
                    surfaceKey = "flags",
                    flags = 0x1000,
                    initialBounds = ScreenRect(0f, 0f, 300f, 200f),
                ),
            )
            fail("unknown flags bits must fail INVALID_ARG")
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

        // listDisplays returns at least one display and strictly one primary display.
        val displays = host.listDisplays(0L)
        assertTrue(displays.isNotEmpty())
        assertEquals(1, displays.count { it.isPrimary })
        assertTrue(displays[0].boundsWidth > 0f && displays[0].boundsHeight > 0f)
        assertTrue(displays[0].scaleFactor > 0f)

        host.close()
        controller.destroy()
    }

    @Test
    fun defaultDialogOutsideDismissHibernationTeardownAndOffMainThreadMarshaling() {
        val controller = Robolectric.buildActivity(ComponentActivity::class.java).create().start().resume()
        val activity = controller.get()

        val lifecycle = ArrayList<Pair<Int, SurfaceLifecycleKind>>()
        val states = ArrayList<Pair<Int, SceneState>>()
        val marshaledCalls = AtomicInteger(0)
        val mainHandler = Handler(Looper.getMainLooper())
        val countingMainExecutor = Executor { r ->
            marshaledCalls.incrementAndGet()
            mainHandler.post(r)
        }

        val host = AndroidAppSceneHost(
            context = app,
            activity = activity,
            lifecycleEmitter = { _, id, kind ->
                lifecycle.add(Pair(id, kind))
                WireCodec.ModStatus.OK.code
            },
            stateEmitter = { _, id, st ->
                states.add(Pair(id, st))
                WireCodec.ModStatus.OK.code
            },
            mainExecutor = countingMainExecutor,
        )

        val rootId = host.openSurface(
            0L,
            SurfaceOpenSpec(
                surfaceKey = "root",
                singleton = true,
                role = SurfaceRole.Primary,
                title = "Main",
                initialBounds = ScreenRect(0f, 0f, 400f, 800f),
            ),
        )

        // 1. Default Dialog presentation + outside dismiss respecting hibernateOnDismiss (B7).
        val sheetSpec = SurfaceOpenSpec(
            surfaceKey = "inspector",
            singleton = true,
            hibernateOnDismiss = true,
            role = SurfaceRole.Sheet,
            title = "Inspector",
            parentSurfaceId = rootId,
            dismiss = DismissPolicy.Transient,
            initialBounds = ScreenRect(0f, 0f, 400f, 320f),
        )
        val sheetId = host.openSurface(0L, sheetSpec)
        assertEquals(1, host.activeDialogCount())
        val firstDialog = ShadowDialog.getLatestDialog()
        assertNotNull(firstDialog)
        assertTrue(firstDialog.isShowing)

        // Outside dismiss hibernates (not deletes) and clears activeDialogCount.
        firstDialog.dismiss()
        ShadowLooper.runUiThreadTasks()
        assertEquals(0, host.activeDialogCount())
        assertTrue(lifecycle.contains(Pair(sheetId, SurfaceLifecycleKind.DismissedOutside)))
        assertTrue(states.contains(Pair(sheetId, SceneState.Hibernated)))
        assertTrue(lifecycle.contains(Pair(sheetId, SurfaceLifecycleKind.Hibernated)))

        // Re-opening hibernated singleton reuses ID and re-presents a fresh Dialog (B7).
        val reopenedId = host.openSurface(0L, sheetSpec)
        assertEquals(sheetId, reopenedId)
        assertEquals(1, host.activeDialogCount())
        val secondDialog = ShadowDialog.getLatestDialog()
        assertTrue(secondDialog !== firstDialog)
        assertTrue(secondDialog.isShowing)

        // setSurfaceState(Hibernated -> Normal) also dismisses then re-presents Dialog (B7).
        host.setSurfaceState(0L, sheetId, SceneState.Hibernated)
        ShadowLooper.runUiThreadTasks()
        assertEquals(0, host.activeDialogCount())
        host.setSurfaceState(0L, sheetId, SceneState.Normal)
        assertEquals(1, host.activeDialogCount())
        assertTrue(ShadowDialog.getLatestDialog().isShowing)

        // 2. attachActivity(null) dismisses active Dialogs to prevent WindowLeaked / Activity leak (B5).
        val leakedCandidate = ShadowDialog.getLatestDialog()
        host.attachActivity(null)
        ShadowLooper.runUiThreadTasks()
        assertEquals(0, host.activeDialogCount())
        assertFalse(leakedCandidate.isShowing)

        // 3. Off-main-thread UI call marshals cleanly onto mainExecutor (B5).
        host.attachActivity(activity)
        val bgErr = java.util.concurrent.atomic.AtomicReference<Throwable?>()
        val bgThread = Thread {
            try {
                host.setSurfaceTitle(0L, rootId, "Updated From Worker")
                val bgSheet = host.openSurface(
                    0L,
                    SurfaceOpenSpec(
                        surfaceKey = "worker-sheet",
                        role = SurfaceRole.Sheet,
                        title = "Worker",
                        parentSurfaceId = rootId,
                        initialBounds = ScreenRect(0f, 0f, 360f, 240f),
                    ),
                )
                host.closeSurface(0L, bgSheet, force = true)
            } catch (t: Throwable) {
                bgErr.set(t)
            }
        }
        bgThread.start()
        val deadline = System.currentTimeMillis() + 5_000L
        while (bgThread.isAlive && System.currentTimeMillis() < deadline) {
            ShadowLooper.runUiThreadTasks()
            Thread.sleep(10L)
        }
        ShadowLooper.runUiThreadTasks()
        assertFalse("worker thread must complete", bgThread.isAlive)
        assertNull("off-main-thread UI mutation must not throw: ${bgErr.get()}", bgErr.get())
        assertTrue("expected mainExecutor marshaling", marshaledCalls.get() >= 2)
        assertEquals("Updated From Worker", activity.title.toString())

        // 4. host.close() dismisses remaining dialogs cleanly (B5).
        host.openSurface(0L, sheetSpec.copy(surfaceKey = "final-sheet", singleton = false))
        assertEquals(1, host.activeDialogCount())
        val finalDlg = ShadowDialog.getLatestDialog()
        host.close()
        ShadowLooper.runUiThreadTasks()
        assertEquals(0, host.activeDialogCount())
        assertFalse(finalDlg.isShowing)

        controller.destroy()
    }
}
