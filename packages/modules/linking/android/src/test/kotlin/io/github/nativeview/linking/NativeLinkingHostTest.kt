package io.github.nativeview.linking

import android.app.Application
import android.content.ComponentName
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ActivityInfo
import android.net.Uri
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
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

    private fun assertInvalidArg(url: String, denyDangerous: Boolean = true) {
        try {
            UrlValidator.validateOutgoingUrl(url, denyDangerous)
            throw AssertionError("Expected DirectException(INVALID_ARG) for: $url")
        } catch (e: DirectException) {
            assertEquals("Expected INVALID_ARG for: $url", WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
        }
    }

    @Test
    fun urlValidatorEnforcesGeneratedPolicyCapsAndDangerousSchemes() {
        assertEquals(16, UrlValidator.maxPendingUrls())
        assertEquals(8192, UrlValidator.maxUrlBytes())
        assertEquals("https://nativeview.dev/docs", UrlValidator.validateContractUrl("  https://nativeview.dev/docs \r\n"))
        assertNull(UrlValidator.validateContractUrl("   "))
        assertNull(UrlValidator.validateContractUrl("https://example.com/" + "a".repeat(UrlValidator.maxUrlBytes())))
        assertNull(UrlValidator.validateContractUrl("https://example.com/a\u0000b"))
        assertNull(UrlValidator.validateContractUrl("https://example.com/has space"))
        assertNull(UrlValidator.validateContractUrl("no-scheme.dev/docs"))
        assertNull(UrlValidator.validateContractUrl("1abc://bad-scheme"))
        assertNull(UrlValidator.validateContractUrl("https:"))

        // Valid RFC 3986 outgoing URLs including query backslashes, pipes in path, IPv6/IPvFuture, and custom schemes.
        assertEquals("https://nativeview.dev/docs", UrlValidator.validateOutgoingUrl("https://nativeview.dev/docs", true))
        assertEquals("https://example.com/?q=a\\b", UrlValidator.validateOutgoingUrl("https://example.com/?q=a\\b", true))
        assertEquals("https://example.com/a|b", UrlValidator.validateOutgoingUrl("https://example.com/a|b", true))
        assertEquals("https://[::]/ok", UrlValidator.validateOutgoingUrl("https://[::]/ok", true))
        assertEquals("https://[::1]:443/ok", UrlValidator.validateOutgoingUrl("https://[::1]:443/ok", true))
        assertEquals("https://[::1]:8080/ok", UrlValidator.validateOutgoingUrl("https://[::1]:8080/ok", true))
        assertEquals("https://[::1]/ok", UrlValidator.validateOutgoingUrl("https://[::1]/ok", true))
        assertEquals("https://[2001:db8::1]/ok", UrlValidator.validateOutgoingUrl("https://[2001:db8::1]/ok", true))
        assertEquals("https://[2001:db8::]/ok", UrlValidator.validateOutgoingUrl("https://[2001:db8::]/ok", true))
        assertEquals("https://[::192.0.2.128]/ok", UrlValidator.validateOutgoingUrl("https://[::192.0.2.128]/ok", true))
        assertEquals("https://[1::2:1.2.3.4]/ok", UrlValidator.validateOutgoingUrl("https://[1::2:1.2.3.4]/ok", true))
        assertEquals("https://[::ffff:192.0.2.128]/ok", UrlValidator.validateOutgoingUrl("https://[::ffff:192.0.2.128]/ok", true))
        assertEquals("https://[1:2:3:4:5:6:192.0.2.128]/ok", UrlValidator.validateOutgoingUrl("https://[1:2:3:4:5:6:192.0.2.128]/ok", true))
        assertEquals("https://[2001:db8:0:0:0:0:2:1]/ok", UrlValidator.validateOutgoingUrl("https://[2001:db8:0:0:0:0:2:1]/ok", true))
        assertEquals("https://[fe80::1%25en0]/ok", UrlValidator.validateOutgoingUrl("https://[fe80::1%25en0]/ok", true))
        assertEquals("https://[fe80::1%25en0]:8443/ok", UrlValidator.validateOutgoingUrl("https://[fe80::1%25en0]:8443/ok", true))
        assertEquals("https://[fe80::1%25Local%20Area]/ok", UrlValidator.validateOutgoingUrl("https://[fe80::1%25Local%20Area]/ok", true))
        assertEquals("https://[v7.fe80::a]/ok", UrlValidator.validateOutgoingUrl("https://[v7.fe80::a]/ok", true))
        assertEquals("https://[V1f.fe80::a+b]/ok", UrlValidator.validateOutgoingUrl("https://[V1f.fe80::a+b]/ok", true))
        assertEquals("https://user:pass@example.com:8443/ok", UrlValidator.validateOutgoingUrl("https://user:pass@example.com:8443/ok", true))
        assertEquals("mailto:hello@nativeview.dev", UrlValidator.validateOutgoingUrl("mailto:hello@nativeview.dev", true))
        assertEquals("nvdemo://room/42?tab=chat", UrlValidator.validateOutgoingUrl("nvdemo://room/42?tab=chat", true))

        // Empty-host & malformed http(s) authorities rejected even when denyDangerousSchemes=false.
        for (badAuth in listOf(
            "https://:8080/path",
            "https://user@/path",
            "https://@/path",
            "https:///path",
            "https://",
            "http:example.com",
            "https://[]/ok",
            "https://[foo]/ok",
            "https://[not-an-ipv6]/ok",
            "https://[deadbeef]/ok",
            "https://[:]/ok",
            "https://[:::]/ok",
            "https://[1::2::3]/ok",
            "https://[12345::1]/ok",
            "https://[1:2:3:4:5:6:7:8:9]/ok",
            "https://[1:2:3:4:5:6:7:8::]/ok",
            "https://[::1:2:3:4:5:6:7:8]/ok",
            "https://[a:b]/ok",
            "https://[:1]/ok",
            "https://[1:]/ok",
            "https://[.:.]/ok",
            "https://[192.0.2.128]/ok",
            "https://[::999.999.999.999]/ok",
            "https://[::01.2.3.4]/ok",
            "https://[::ffff:dead.beef]/ok",
            "https://[::ffff:192.0.2.128:1]/ok",
            "https://[1:2:3:4:5:6:7:192.0.2.128]/ok",
            "https://[1:2:3:4:5:6::192.0.2.128]/ok",
            "https://[1::2:3:4:5:6:192.0.2.128]/ok",
            "https://[:%25en0]/ok",
            "https://[%25en0]/ok",
            "https://[fe80::1%25]/ok",
            "https://[fe80::1%en0]/ok",
            "https://[fe80::1%25en0!]/ok",
            "https://[fe80::1%25en%2]/ok",
            "https://[fe80::1%25en%ZZ]/ok",
            "https://[v.abc]/ok",
            "https://[v7.]/ok",
            "https://[vZ.abc]/ok",
            "https://[::1]extra/ok",
            "https://[::1]:abc/ok",
            "https://[::1]:99999/ok",
            "https://[foo[bar]/ok",
            "https://[invalid!]/ok",
            "https://example.com:abc/ok",
            "https://example.com:99999/ok",
        )) {
            assertInvalidArg(badAuth, denyDangerous = false)
            assertInvalidArg(badAuth, denyDangerous = true)
        }

        // Backslash before query/fragment rejected when denyDangerousSchemes=true.
        assertInvalidArg("https://example.com\\evil/path", denyDangerous = true)
        assertInvalidArg("https://example.com/a\\b?q=1", denyDangerous = true)
        assertTrue(UrlValidator.isDangerousOutgoingUrl("https://example.com/a\\b?q=1"))

        // All 22 denied schemes (including newly synced Office/search schemes) and single-letter drives rejected.
        for (denied in listOf(
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,hi",
            "vbscript:msgbox(1)",
            "cmd:calc",
            "shell:desktop",
            "ms-msdt:/id",
            "search:query=foo",
            "search-ms:query=foo",
            "ms-cxh:oob",
            "ms-officecmd:open",
            "ms-appinstaller:?source=https://evil.example/app.appinstaller",
            "ms-word:ofe|u|https://evil.example/doc.docx",
            "ms-excel:ofe|u|https://evil.example/sheet.xlsx",
            "ms-powerpoint:ofe|u|https://evil.example/deck.pptx",
            "ms-access:ofe|u|https://evil.example/db.accdb",
            "ms-visio:ofe|u|https://evil.example/diag.vsdx",
            "ms-project:ofe|u|https://evil.example/plan.mpp",
            "mhtml:https://evil.example/a.mht",
            "jscript:alert(1)",
            "wsh:run",
            "powershell:calc",
            "c:windows/system32",
        )) {
            assertInvalidArg(denied, denyDangerous = true)
            assertTrue("Expected dangerous flag for: $denied", UrlValidator.isDangerousOutgoingUrl(denied))
        }
    }
}
