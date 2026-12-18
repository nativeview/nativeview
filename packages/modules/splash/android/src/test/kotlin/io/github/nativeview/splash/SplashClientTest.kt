package io.github.nativeview.splash

import android.app.Activity
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.SplashClient
import io.github.nativeview.hybrid.SplashDirectConstants
import io.github.nativeview.hybrid.SplashExit
import io.github.nativeview.hybrid.SplashExitKind
import io.github.nativeview.hybrid.SplashMetrics
import io.github.nativeview.hybrid.SplashState
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class SplashClientTest {
    @After
    fun tearDown() {
        NvServiceRegistry.clear()
    }

    private class MockSplashTransport : NvTransport {
        var currentState: SplashState = SplashState.Visible
        var preventCalls: Int = 0

        override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
            assertEquals(SplashDirectConstants.SERVICE_ID, serviceId)
            return when (methodId) {
                SplashDirectConstants.METHOD_PREVENT_AUTO_HIDE -> {
                    preventCalls += 1
                    ByteArray(0)
                }
                SplashDirectConstants.METHOD_HIDE -> {
                    val r = WireCodec.Reader(request)
                    val exit = SplashExit.decodeWire(r)
                    r.requireEnd()
                    if (exit.kind == SplashExitKind.Instant && exit.durationMs != 0) {
                        throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "instant requires 0ms")
                    }
                    currentState = SplashState.Hidden
                    ByteArray(0)
                }
                SplashDirectConstants.METHOD_STATE -> byteArrayOf(currentState.rawValue.toByte())
                SplashDirectConstants.METHOD_METRICS -> {
                    val w = WireCodec.Writer()
                    SplashMetrics(
                        visible = currentState != SplashState.Hidden,
                        hasIconRect = true,
                        iconX = 135f,
                        iconY = 362f,
                        iconWidth = 120f,
                        iconHeight = 120f,
                        viewportWidth = 390f,
                        viewportHeight = 844f,
                    ).encodeWire(w)
                    w.toByteArray()
                }
                else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
            }
        }

        override fun invokeAsync(
            serviceId: Int,
            methodId: Int,
            request: ByteArray,
            onDone: NvTransport.Completion,
        ): NvTransport.CancelHandle {
            onDone.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, null)
            return NvTransport.CancelHandle {}
        }

        override fun subscribeEvents(
            serviceId: Int,
            listener: NvTransport.EventListener,
        ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
    }

    @Test
    fun inProcessAndDefaultRegistryClientUsesAndroidSplashHost() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val config = SplashConfig(true, false, "#FFFFFF", "#0F172A", 120)
        val nativeHost = NativeSplashHost(activity, config, 34, false)
        nativeHost.attach()
        try {
            val host = AndroidSplashHost(nativeHost)
            NvServiceRegistry.registerProvider(SplashDirectConstants.SERVICE_ID, host)

            val client = SplashClient()
            assertEquals(SplashState.Visible, client.state())
            assertTrue(client.metrics().visible)

            client.preventAutoHide()
            nativeHost.notifyFirstFrame()
            assertEquals(SplashState.Visible, client.state())

            try {
                client.hide(SplashExit(SplashExitKind.Instant, 50, 1000))
                fail("expected INVALID_ARG")
            } catch (e: WireCodec.DirectException) {
                assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
            }

            client.hide(SplashExit(SplashExitKind.Instant, 0, 1000))
            assertEquals(SplashState.Hidden, client.state())
            assertFalse(client.metrics().visible)
        } finally {
            nativeHost.destroy()
        }
    }

    @Test
    fun mockTransportClientRoundTripsLifecycleAndErrors() {
        val mock = MockSplashTransport()
        val client = SplashClient(mock)

        assertEquals(SplashState.Visible, client.state())
        client.preventAutoHide()
        assertEquals(1, mock.preventCalls)
        assertTrue(client.metrics().visible)

        try {
            client.hide(SplashExit(SplashExitKind.Instant, 10, 1000))
            fail("expected INVALID_ARG")
        } catch (e: DirectException) {
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
        }

        client.hide(SplashExit(SplashExitKind.Fade, 240, 1000))
        assertEquals(SplashState.Hidden, client.state())
        assertFalse(client.metrics().visible)
    }
}
