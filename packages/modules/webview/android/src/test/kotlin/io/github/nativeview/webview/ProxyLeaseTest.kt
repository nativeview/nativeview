package io.github.nativeview.webview

import android.content.Context
import android.webkit.WebView
import androidx.webkit.ProxyConfig
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.util.concurrent.Executor

private class FakeProxyBackend(
    var proxySupported: Boolean = true,
    var docStartSupported: Boolean = true,
    var failOnSet: Boolean = false,
) : ProxyBackend {
    val installedScripts = mutableListOf<Pair<String, Set<String>>>()
    val pendingSets = mutableListOf<Runnable>()
    val pendingClears = mutableListOf<Runnable>()
    var blockStateDuringScriptInstall: Boolean? = null

    override fun isProxyOverrideSupported(): Boolean = proxySupported
    override fun isDocumentStartScriptSupported(): Boolean = docStartSupported

    override fun addDocumentStartJavaScript(view: WebView, script: String, allowedOriginRules: Set<String>) {
        blockStateDuringScriptInstall = view.settings.blockNetworkLoads
        installedScripts.add(script to allowedOriginRules)
    }

    override fun setProxyOverride(config: ProxyConfig, executor: Executor, listener: Runnable) {
        if (failOnSet) throw RuntimeException("proxy override failed")
        pendingSets.add(listener)
    }

    override fun clearProxyOverride(executor: Executor, listener: Runnable) {
        pendingClears.add(listener)
    }
}

private class RecordingAuthHandler(private val retryAllowed: Boolean) : ProxyAuthChallenge {
    var proceeded = 0
    var cancelled = 0
    override fun useHttpAuthUsernamePassword(): Boolean = retryAllowed
    override fun proceed(username: String, password: String) { proceeded++ }
    override fun cancel() { cancelled++ }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ProxyLeaseTest {
    private val context: Context = RuntimeEnvironment.getApplication()

    @After
    fun tearDown() {
        ProxyLease.resetForTest()
    }

    @Test
    fun onlyEphemeralGuestCanSupplyAuthenticatedLoopbackProxy() {
        val route = "http://user:secret@127.0.0.1:8137/challenge/origin"
        assertNull(ProxyLease.parse(route, false))
        assertNull(ProxyLease.parse("origin", true))
        val parsed = requireNotNull(ProxyLease.parse(route, true))
        assertEquals(8137, parsed.port)
        assertEquals("origin", parsed.lastPathSegment)
        for (invalid in listOf(
            "http://user:secret@10.0.0.1:80/challenge/origin",
            "http://127.0.0.1:80/challenge/origin",
            "http://user:secret@127.0.0.1:0/challenge/origin",
            "http://user:secret@127.0.0.1:80/challenge/..",
            "http://user:secret@127.0.0.1:80/challenge/a/b",
        )) assertThrows(DirectException::class.java) { ProxyLease.parse(invalid, true) }
    }

    @Test
    fun documentStartWebRtcScriptIsRequiredAndInstalledBeforeUnblockingNetwork() {
        val route = requireNotNull(ProxyLease.parse("http://user:secret@127.0.0.1:8137/realm/origin", true))
        val unsupported = FakeProxyBackend(docStartSupported = false)
        ProxyLease.resetForTest(unsupported)
        val err = assertThrows(DirectException::class.java) {
            ProxyLease.acquire(WebView(context), route, javascriptEnabled = true)
        }
        assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, err.statusCode())

        val ok = FakeProxyBackend()
        ProxyLease.resetForTest(ok)
        val wv = WebView(context)
        val lease = ProxyLease.acquire(wv, route, javascriptEnabled = true)
        assertEquals(true, ok.blockStateDuringScriptInstall)
        assertTrue(wv.settings.blockNetworkLoads)
        assertEquals(1, ok.installedScripts.size)
        assertTrue(ok.installedScripts[0].first.contains("RTCPeerConnection"))
        assertEquals(setOf("*"), ok.installedScripts[0].second)
        ok.pendingSets.removeAt(0).run()
        assertFalse(wv.settings.blockNetworkLoads)
        lease.release()
    }

    @Test
    fun hostPreemptsActiveGuestAndDeferredFailureIsSurfaced() {
        val fake = FakeProxyBackend()
        ProxyLease.resetForTest(fake)
        val route = requireNotNull(ProxyLease.parse("http://user:secret@127.0.0.1:8137/realm/origin", true))
        var preempted = false
        var guestLease: ProxyLease? = null
        guestLease = ProxyLease.acquire(
            view = WebView(context),
            route = route,
            onPreempt = {
                preempted = true
                guestLease?.release()
            },
        )
        fake.pendingSets.removeAt(0).run()

        // Host acquires while guest is active -> guest preempted, host waits until clear finishes.
        val hostView = WebView(context)
        var hostLoaded = false
        val hostLease = ProxyLease.acquire(hostView, null)
        assertTrue(preempted)
        assertFalse(hostLease.canNavigate())
        hostLease.whenReady { hostLoaded = true }
        assertFalse(hostLoaded)
        fake.pendingClears.removeAt(0).run()
        assertTrue(hostLease.canNavigate())
        assertTrue(hostLoaded)
        hostLease.release()

        // Deferred install failure after clear surfaces via callback instead of being swallowed.
        val guestA = ProxyLease.acquire(WebView(context), route)
        fake.pendingSets.removeAt(0).run()
        guestA.release()
        fake.failOnSet = true
        var failureMsg: String? = null
        val guestB = ProxyLease.acquire(WebView(context), route, onDeferredFailure = { failureMsg = it })
        fake.pendingClears.removeAt(0).run()
        assertEquals("proxy override failed", failureMsg)
        assertFalse(guestB.canNavigate())
    }

    @Test
    fun authChallengesAreBoundedAndCancelRepeatedFailures() {
        val fake = FakeProxyBackend()
        ProxyLease.resetForTest(fake)
        val route = requireNotNull(ProxyLease.parse("http://user:secret@127.0.0.1:8137/realm/origin", true))
        val lease = ProxyLease.acquire(WebView(context), route)
        fake.pendingSets.removeAt(0).run()

        val first = RecordingAuthHandler(retryAllowed = true)
        lease.authenticateChallenge(first, "127.0.0.1", "realm")
        assertEquals(1, first.proceeded)
        assertEquals(0, first.cancelled)

        // Repeated challenge with retryAllowed=false is immediately cancelled.
        val retry = RecordingAuthHandler(retryAllowed = false)
        lease.authenticateChallenge(retry, "127.0.0.1", "realm")
        assertEquals(0, retry.proceeded)
        assertEquals(1, retry.cancelled)

        // Even with retryAllowed=true, challenges are capped at 4 attempts before reset.
        lease.resetAuthAttempts()
        val repeated = RecordingAuthHandler(retryAllowed = true)
        repeat(6) { lease.authenticateChallenge(repeated, "127.0.0.1", "realm") }
        assertEquals(4, repeated.proceeded)
        assertEquals(2, repeated.cancelled)
        lease.release()
    }
}
