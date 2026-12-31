package io.github.nativeview.android

import android.app.Activity
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.os.Bundle
import android.os.Looper
import android.view.WindowManager
import io.github.nativeview.android.internal.NvKeyboardReveal
import io.github.nativeview.android.internal.NvPrivacyScreen
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Unit tests for [NvPrivacyScreen] manifest metadata parsing and programmatic `FLAG_SECURE` toggling. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvPrivacyScreenTest {
    private fun setActivityMeta(activity: Activity, meta: Bundle?) {
        val comp = activity.componentName
        val info = runCatching {
            ActivityInfo(activity.packageManager.getActivityInfo(comp, PackageManager.GET_META_DATA))
        }.getOrElse {
            ActivityInfo().apply {
                packageName = comp.packageName
                name = comp.className
                applicationInfo = activity.applicationInfo
            }
        }
        info.metaData = meta
        Shadows.shadowOf(activity.packageManager).addOrUpdateActivity(info)
    }

    private fun setAppMeta(activity: Activity, meta: Bundle?) {
        val pkgInfo = activity.packageManager.getPackageInfo(
            activity.packageName,
            PackageManager.GET_META_DATA or PackageManager.GET_ACTIVITIES,
        )
        pkgInfo.applicationInfo?.metaData = meta
        Shadows.shadowOf(activity.packageManager).installPackage(pkgInfo)
    }

    @Test
    fun defaultsDisabledWhenMetadataAbsentAndLeavesFlagSecureClear() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        assertFalse(NvPrivacyScreen.readActivityEnabled(activity))
        assertFalse(NvPrivacyScreen.applyFromActivity(activity))
        assertFalse(NvPrivacyScreen.isPrivacyScreenEnabled(activity))

        // NvKeyboardReveal.applyFromActivity must not set FLAG_SECURE by default.
        NvKeyboardReveal.applyFromActivity(activity)
        assertFalse(NvPrivacyScreen.isPrivacyScreenEnabled(activity))
        assertFalse((activity.window.attributes.flags and WindowManager.LayoutParams.FLAG_SECURE) != 0)
    }

    @Test
    fun activityAndApplicationMetadataEnableFlagSecureAndActivityFalseOverridesAppTrue() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        setAppMeta(activity, Bundle().apply { putString(NvPrivacyScreen.META_PRIVACY_SCREEN, "true") })
        assertTrue(NvPrivacyScreen.readActivityEnabled(activity))

        // NvKeyboardReveal.applyFromActivity (used by both NvHostActivity & NvMainActivity) wires it in.
        NvKeyboardReveal.applyFromActivity(activity)
        assertTrue(NvPrivacyScreen.isPrivacyScreenEnabled(activity))

        // Explicit activity-level false overrides application-level true.
        setActivityMeta(activity, Bundle().apply { putBoolean(NvPrivacyScreen.META_PRIVACY_SCREEN, false) })
        assertFalse(NvPrivacyScreen.readActivityEnabled(activity))

        // Activity-level boolean true enables FLAG_SECURE.
        NvPrivacyScreen.setPrivacyScreenEnabled(activity, false)
        assertFalse(NvPrivacyScreen.isPrivacyScreenEnabled(activity))
        setActivityMeta(activity, Bundle().apply { putBoolean(NvPrivacyScreen.META_PRIVACY_SCREEN, true) })
        assertTrue(NvPrivacyScreen.applyFromActivity(activity))
        assertTrue(NvPrivacyScreen.isPrivacyScreenEnabled(activity))
    }

    @Test
    fun programmaticToggleWorksOnWindowActivityAndSurfaceAndHandlesNullsSafely() {
        NvPrivacyScreen.setPrivacyScreenEnabled(null as Activity?, true)
        assertFalse(NvPrivacyScreen.readActivityEnabled(null))
        assertFalse(NvPrivacyScreen.applyFromActivity(null))
        assertFalse(NvPrivacyScreen.isPrivacyScreenEnabled(null as Activity?))

        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val surface = NvAndroidViewSurface(activity, 1, FakeSurfaceBackend())
        assertFalse(NvPrivacyScreen.isPrivacyScreenEnabled(activity))

        surface.setPrivacyScreenEnabled(true)
        assertTrue(NvPrivacyScreen.isPrivacyScreenEnabled(activity))
        assertTrue((activity.window.attributes.flags and WindowManager.LayoutParams.FLAG_SECURE) != 0)

        surface.setPrivacyScreenEnabled(false)
        assertFalse(NvPrivacyScreen.isPrivacyScreenEnabled(activity))
        assertFalse((activity.window.attributes.flags and WindowManager.LayoutParams.FLAG_SECURE) != 0)

        // Off-main-thread toggle marshals to main looper instead of mutating Window off UI thread.
        val done = CountDownLatch(1)
        val worker = Thread {
            NvPrivacyScreen.setPrivacyScreenEnabled(activity, true)
            done.countDown()
        }
        worker.start()
        assertTrue(done.await(5, TimeUnit.SECONDS))
        assertFalse("off-thread call must post to main looper", NvPrivacyScreen.isPrivacyScreenEnabled(activity))
        Shadows.shadowOf(Looper.getMainLooper()).idle()
        assertTrue("main looper applies posted FLAG_SECURE", NvPrivacyScreen.isPrivacyScreenEnabled(activity))

        // Saved-state persistence preserves programmatic override (both true and false) across recreation.
        val saved = Bundle()
        assertNull(NvPrivacyScreen.restoreFromSavedState(activity, saved))
        NvPrivacyScreen.saveToInstanceState(saved, false)
        assertEquals(false, NvPrivacyScreen.restoreFromSavedState(activity, saved))
        assertFalse(NvPrivacyScreen.isPrivacyScreenEnabled(activity))
        NvPrivacyScreen.saveToInstanceState(saved, true)
        assertEquals(true, NvPrivacyScreen.restoreFromSavedState(activity, saved))
        assertTrue(NvPrivacyScreen.isPrivacyScreenEnabled(activity))

        // Shared metadata reader also works for NvKeyboardReveal on Robolectric SDK 34.
        setActivityMeta(activity, Bundle().apply { putString(NvKeyboardReveal.META_KEYBOARD_MODE, "resize") })
        assertEquals(NvKeyboardReveal.MODE_RESIZE, NvKeyboardReveal.readActivityMode(activity))

        surface.destroy()
    }

    @Test
    fun recentsModeUsesRecentsScreenshotProtectionWithoutFlagSecureOnApi33Plus() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        setAppMeta(activity, Bundle().apply { putString(NvPrivacyScreen.META_PRIVACY_SCREEN, "recents") })
        assertEquals(NvPrivacyScreen.MODE_RECENTS, NvPrivacyScreen.readActivityMode(activity))
        assertTrue(NvPrivacyScreen.readActivityEnabled(activity))
        assertTrue(NvPrivacyScreen.applyFromActivity(activity))
        assertFalse(
            "recents mode on API 33+ must leave FLAG_SECURE clear while disabling recents screenshots",
            NvPrivacyScreen.isPrivacyScreenEnabled(activity),
        )
    }
}
