package io.github.nativeview.linking

import android.app.Application
import android.content.ComponentName
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ActivityInfo
import android.net.Uri
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.WireCodec
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/**
 * Android half of the Linking leaf under Robolectric: the launch-intent replay policy and the
 * `Intent.ACTION_VIEW` / `PackageManager` opener. The JNI half (queue, recreation, wake-ups) runs
 * against the real `libnv_android_shell` in `hosts/android-shell`'s `android_direct_ffi_jni_test`.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NativeLinkingHostTest {
    private val app: Application
        get() = ApplicationProvider.getApplicationContext()

    private fun view(url: String) = Intent(Intent.ACTION_VIEW, Uri.parse(url))

    @Test
    fun launchUrlReplaysEveryFreshRuntimeExceptRecentsRelaunches() {
        assertEquals("nv://launch?a=1", ActivityLinking.launchUrl(view("nv://launch?a=1")))
        // Recreation (rotation, dark mode, process death) carries no special marker: replayed.
        val recreated = view("nv://launch").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        assertEquals("nv://launch", ActivityLinking.launchUrl(recreated))
        // Recents relaunches the stale original intent: never replayed.
        assertNull(ActivityLinking.launchUrl(view("nv://launch").addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)))
        assertNull(ActivityLinking.launchUrl(Intent(Intent.ACTION_MAIN)))
        assertNull(ActivityLinking.launchUrl(null))
    }

    @Test
    fun intentOpenerResolvesAndStartsActionView() {
        val pm = shadowOf(app.packageManager)
        val browser = ActivityInfo().apply {
            packageName = app.packageName
            name = "io.github.nativeview.test.BrowserActivity"
        }
        pm.addOrUpdateActivity(browser)
        pm.addIntentFilterForActivity(
            ComponentName(browser.packageName, browser.name),
            IntentFilter(Intent.ACTION_VIEW).apply {
                addCategory(Intent.CATEGORY_DEFAULT)
                addCategory(Intent.CATEGORY_BROWSABLE)
                addDataScheme("https")
            },
        )
        val opener = NativeLinkingHost.IntentOpener(app)
        assertEquals(1, opener.canOpen("https://example.com"))
        assertEquals(0, opener.canOpen("nv-unregistered-scheme://foo"))

        assertEquals(WireCodec.ModStatus.OK.code, opener.open("https://example.com/docs"))
        val started = shadowOf(app).nextStartedActivity
        assertNotNull(started)
        assertEquals(Intent.ACTION_VIEW, started.action)
        assertEquals("https://example.com/docs", started.dataString)
        assertTrue(started.hasCategory(Intent.CATEGORY_BROWSABLE))
        assertTrue("application context needs NEW_TASK", started.flags and Intent.FLAG_ACTIVITY_NEW_TASK != 0)

        shadowOf(app).checkActivities(true)
        assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, opener.open("nv-unregistered-scheme://foo"))
    }

    @Test
    fun urlValidatorEnforcesGeneratedPolicyCapsAndDangerousSchemes() {
        assertEquals(16, UrlValidator.maxPendingUrls())
        assertEquals(8192, UrlValidator.maxUrlBytes())
        assertEquals("https://nativeview.dev/docs", UrlValidator.validateContractUrl("  https://nativeview.dev/docs \r\n"))
        assertNull(UrlValidator.validateContractUrl("   "))
        assertNull(UrlValidator.validateContractUrl("https://example.com/" + "a".repeat(UrlValidator.maxUrlBytes())))
        assertNull(UrlValidator.validateContractUrl("https://example.com/a\u0000b"))
        assertEquals("https://nativeview.dev/docs", UrlValidator.validateOutgoingUrl("https://nativeview.dev/docs", true))
        try {
            UrlValidator.validateOutgoingUrl("javascript:alert(1)", true)
            throw AssertionError("Expected DirectException")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
        }
    }
}
