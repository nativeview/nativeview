package io.github.nativeview.webauth

import android.app.Activity
import android.content.ComponentName
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ActivityInfo
import android.content.pm.ServiceInfo
import android.net.Uri
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.WebAuthClient
import io.github.nativeview.hybrid.WebAuthDirectConstants
import io.github.nativeview.hybrid.WebAuthOutcome
import io.github.nativeview.hybrid.WebAuthRequest
import io.github.nativeview.hybrid.WebAuthResult
import kotlinx.coroutines.async
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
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
class WebAuthClientTest {
    private lateinit var activity: Activity
    private val directExecutor = Executor { it.run() }

    @Before
    fun setUp() {
        activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val shadowPm = shadowOf(activity.packageManager)
        val pkg = "com.android.chrome"
        shadowPm.addOrUpdateActivity(ActivityInfo().apply {
            packageName = pkg
            name = "$pkg.BrowserActivity"
        })
        shadowPm.addIntentFilterForActivity(
            ComponentName(pkg, "$pkg.BrowserActivity"),
            IntentFilter(Intent.ACTION_VIEW).apply {
                addCategory(Intent.CATEGORY_BROWSABLE)
                addCategory(Intent.CATEGORY_DEFAULT)
                addDataScheme("https")
                addDataScheme("http")
            },
        )
        shadowPm.addOrUpdateService(ServiceInfo().apply {
            packageName = pkg
            name = "$pkg.CustomTabsService"
        })
        shadowPm.addIntentFilterForService(
            ComponentName(pkg, "$pkg.CustomTabsService"),
            IntentFilter(NativeWebAuthHost.ACTION_CUSTOM_TABS_SERVICE),
        )
    }

    @After
    fun tearDown() {
        NvServiceRegistry.clear()
    }

    private class MockWebAuthTransport : NvTransport {
        var cancelSessionCount = 0

        override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
            return when (methodId) {
                WebAuthDirectConstants.METHOD_CAN_AUTHENTICATE -> byteArrayOf(1)
                WebAuthDirectConstants.METHOD_CANCEL_SESSION -> {
                    cancelSessionCount += 1
                    ByteArray(0)
                }
                else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown")
            }
        }

        override fun invokeAsync(
            serviceId: Int,
            methodId: Int,
            request: ByteArray,
            onDone: NvTransport.Completion,
        ): NvTransport.CancelHandle {
            val r = WireCodec.Reader(request)
            val req = WebAuthRequest.decodeWire(r)
            r.requireEnd()
            if (!req.url.startsWith("https://")) {
                onDone.onComplete(WireCodec.ModStatus.INVALID_ARG.code, null)
                return NvTransport.CancelHandle {}
            }
            val w = WireCodec.Writer()
            WebAuthResult(
                outcome = WebAuthOutcome.Completed,
                callbackUrl = "${req.callbackScheme}://callback?code=mock-kt&state=1",
            ).encodeWire(w)
            onDone.onComplete(WireCodec.ModStatus.OK.code, w.toByteArray())
            return NvTransport.CancelHandle {}
        }

        override fun subscribeEvents(
            serviceId: Int,
            listener: NvTransport.EventListener,
        ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
    }

    @Test
    fun inProcessAndDefaultRegistryClientUsesAndroidWebAuthHost() = runTest {
        val host = AndroidWebAuthHost(activity, activity = activity, mainExecutor = directExecutor)
        try {
            NvServiceRegistry.registerProvider(WebAuthDirectConstants.SERVICE_ID, host)
            val client = WebAuthClient()
            assertTrue(client.canAuthenticate())

            val req = WebAuthRequest(
                url = "https://idp.example.com/authorize?state=s1",
                callbackScheme = "nvauth",
                ephemeralSession = true,
            )
            val deferred = async { client.authenticate(req) }
            testScheduler.runCurrent()
            assertTrue(host.deliverCallbackUri(Uri.parse("nvauth://callback?code=kt-live&state=s1")))
            val res = deferred.await()
            assertEquals(WebAuthOutcome.Completed, res.outcome)
            assertEquals("nvauth://callback?code=kt-live&state=s1", res.callbackUrl)

            val deferredCancel = async { client.authenticate(req) }
            testScheduler.runCurrent()
            client.cancelSession()
            val cancelled = deferredCancel.await()
            assertEquals(WebAuthOutcome.Cancelled, cancelled.outcome)
            assertNull(cancelled.callbackUrl)

            try {
                client.authenticate(WebAuthRequest(url = "javascript:alert(1)", callbackScheme = "nvauth", ephemeralSession = false))
                fail("expected INVALID_ARG")
            } catch (e: DirectException) {
                assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
            }
        } finally {
            host.dispose()
        }
    }

    @Test
    fun mockTransportClientRoundTripsAuthenticateAndCancelSession() = runTest {
        val tx = MockWebAuthTransport()
        val client = WebAuthClient(tx)
        assertTrue(client.canAuthenticate())

        val res = client.authenticate(
            WebAuthRequest(
                url = "https://idp.example.com/authorize",
                callbackScheme = "nvauth",
                ephemeralSession = true,
            ),
        )
        assertEquals(WebAuthOutcome.Completed, res.outcome)
        assertEquals("nvauth://callback?code=mock-kt&state=1", res.callbackUrl)

        client.cancelSession()
        assertEquals(1, tx.cancelSessionCount)
    }
}
