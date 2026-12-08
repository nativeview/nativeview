package io.github.nativeview.webauth

import android.app.Activity
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ActivityInfo
import android.content.pm.ResolveInfo
import android.content.pm.ServiceInfo
import android.net.Uri
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.WebAuthDirectConstants
import io.github.nativeview.hybrid.WebAuthOutcome
import io.github.nativeview.hybrid.WebAuthRequest
import io.github.nativeview.hybrid.WebAuthResult
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class AndroidWebAuthHostTest {
    private lateinit var activity: Activity
    private val directExecutor = Executor { it.run() }

    @Before
    fun setUp() {
        activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        registerBrowser(customTabs = true)
    }

    private fun registerBrowser(customTabs: Boolean, pkg: String = "com.android.chrome") {
        val shadowPm = shadowOf(activity.packageManager)
        val actComp = android.content.ComponentName(pkg, "$pkg.BrowserActivity")
        val actInfo = ActivityInfo().apply {
            packageName = pkg
            name = "$pkg.BrowserActivity"
        }
        shadowPm.addOrUpdateActivity(actInfo)
        val viewFilter = IntentFilter(Intent.ACTION_VIEW).apply {
            addCategory(Intent.CATEGORY_BROWSABLE)
            addCategory(Intent.CATEGORY_DEFAULT)
            addDataScheme("https")
            addDataScheme("http")
        }
        shadowPm.addIntentFilterForActivity(actComp, viewFilter)
        if (customTabs) {
            val svcComp = android.content.ComponentName(pkg, "$pkg.CustomTabsService")
            val svcInfo = ServiceInfo().apply {
                packageName = pkg
                name = "$pkg.CustomTabsService"
            }
            shadowPm.addOrUpdateService(svcInfo)
            shadowPm.addIntentFilterForService(
                svcComp,
                IntentFilter(NativeWebAuthHost.ACTION_CUSTOM_TABS_SERVICE),
            )
        }
    }

    @Test
    fun serviceIdAndCustomTabsIntentExtras() {
        assertEquals(0x001F, WebAuthDirectConstants.SERVICE_ID)
        val host = AndroidWebAuthHost(activity, activity = activity, mainExecutor = directExecutor)
        assertTrue(host.canAuthenticate(1L))

        val intent = host.nativeHost.buildAuthIntent("https://idp.example.com/authorize", true)
        assertEquals(Intent.ACTION_VIEW, intent.action)
        assertEquals("https://idp.example.com/authorize", intent.dataString)
        assertTrue(intent.extras?.containsKey(NativeWebAuthHost.EXTRA_CUSTOM_TABS_SESSION) == true)
        assertEquals("com.android.chrome", intent.`package`)
        assertNotNull(intent.getParcelableExtra<Uri>(Intent.EXTRA_REFERRER))
        assertTrue((intent.flags and Intent.FLAG_ACTIVITY_NO_HISTORY) != 0)
        host.dispose()
    }

    @Test
    fun authenticateDeliversCallbackIgnoresWrongSchemeAndRejectsConcurrent() {
        val host = AndroidWebAuthHost(activity, activity = activity, mainExecutor = directExecutor)
        var status = -999
        var result: WebAuthResult? = null

        host.authenticate(
            1L,
            10L,
            WebAuthRequest(
                url = "https://idp.example.com/authorize?state=xyz",
                callbackScheme = "nvauth",
                ephemeralSession = false,
            ),
        ) { st, res ->
            status = st
            result = res
        }

        val launched = shadowOf(activity).nextStartedActivity
        assertNotNull(launched)
        assertEquals("https://idp.example.com/authorize?state=xyz", launched.dataString)

        // Second concurrent authenticate must reject with INVALID_ARG without disturbing session 1.
        var dupStatus = 0
        host.authenticate(
            1L,
            11L,
            WebAuthRequest(url = "https://idp.example.com/second", callbackScheme = "nvauth"),
        ) { st, _ -> dupStatus = st }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, dupStatus)

        // Wrong scheme must be ignored.
        assertFalse(host.deliverCallbackUri(Uri.parse("other://callback?code=nope")))
        assertEquals(-999, status)

        // Matching scheme completes session.
        assertTrue(host.deliverCallbackUri(Uri.parse("nvauth://callback?code=ok&state=xyz")))
        assertEquals(WireCodec.ModStatus.OK.code, status)
        assertEquals(WebAuthOutcome.Completed, result?.outcome)
        assertEquals("nvauth://callback?code=ok&state=xyz", result?.callbackUrl)
        host.dispose()
    }

    @Test
    fun onHostResumeAndCancelSessionResolveCancelled() {
        val host = AndroidWebAuthHost(activity, activity = activity, mainExecutor = directExecutor)

        var res1: WebAuthResult? = null
        host.authenticate(
            1L,
            20L,
            WebAuthRequest(url = "https://idp.example.com/authorize", callbackScheme = "nvauth"),
        ) { _, res -> res1 = res }
        host.onHostResume()
        assertEquals(WebAuthOutcome.Cancelled, res1?.outcome)
        assertNull(res1?.callbackUrl)

        var res2: WebAuthResult? = null
        host.authenticate(
            1L,
            21L,
            WebAuthRequest(url = "http://127.0.0.1:8080/authorize", callbackScheme = "http"),
        ) { _, res -> res2 = res }
        host.cancelSession(1L)
        assertEquals(WebAuthOutcome.Cancelled, res2?.outcome)
        assertNull(res2?.callbackUrl)
        host.dispose()
    }

    @Test
    fun rejectsUnsafeUrlsAndDangerousSchemes() {
        val host = AndroidWebAuthHost(activity, activity = activity, mainExecutor = directExecutor)
        val cases = listOf(
            "javascript:alert(1)" to "nvauth",
            "file:///etc/passwd" to "nvauth",
            "http://evil.example.com/oauth" to "nvauth",
            "https://idp.example.com/oauth" to "javascript",
            "https://idp.example.com/oauth" to "1bad",
        )
        for ((idx, pair) in cases.withIndex()) {
            var gotStatus = 0
            host.authenticate(
                1L,
                100L + idx,
                WebAuthRequest(url = pair.first, callbackScheme = pair.second),
            ) { st, _ -> gotStatus = st }
            assertEquals(
                "expected INVALID_ARG for ${pair.first} / ${pair.second}",
                WireCodec.ModStatus.INVALID_ARG.code,
                gotStatus,
            )
        }
        host.dispose()
    }
}
