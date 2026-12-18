package io.github.nativeview.haptics

import android.content.Context
import android.os.Build
import android.view.View
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.HapticStyle
import io.github.nativeview.hybrid.HapticsClient
import io.github.nativeview.hybrid.HapticsDirectConstants
import io.github.nativeview.hybrid.ImpactStyle
import io.github.nativeview.hybrid.InteractionHaptic
import io.github.nativeview.hybrid.NotificationHaptic
import org.junit.Assert.assertEquals
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

private class MockHapticsTransport : NvTransport {
    val log = mutableListOf<String>()
    var failUnsupported: Boolean = false

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != HapticsDirectConstants.SERVICE_ID) {
            throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        if (failUnsupported) {
            throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "no vibrator")
        }
        val r = WireCodec.Reader(request)
        when (methodId) {
            HapticsDirectConstants.METHOD_IMPACT -> {
                val style = ImpactStyle.fromRaw(r.readU8())
                r.requireEnd()
                log.add("impact:${style.name}")
            }
            HapticsDirectConstants.METHOD_NOTIFICATION -> {
                val kind = NotificationHaptic.fromRaw(r.readU8())
                r.requireEnd()
                log.add("notification:${kind.name}")
            }
            HapticsDirectConstants.METHOD_SELECTION -> {
                r.requireEnd()
                log.add("selection")
            }
            HapticsDirectConstants.METHOD_INTERACTION -> {
                val kind = InteractionHaptic.fromRaw(r.readU8())
                r.requireEnd()
                log.add("interaction:${kind.name}")
            }
            HapticsDirectConstants.METHOD_PREPARE -> {
                val style = HapticStyle.fromRaw(r.readU8())
                r.requireEnd()
                log.add("prepare:${style.name}")
            }
            else -> throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
        }
        return ByteArray(0)
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        try {
            onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
        } catch (e: WireCodec.DirectException) {
            onComplete.onComplete(e.statusCode(), null)
        }
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class HapticsClientTest {
    private class RecordingView(context: Context) : View(context) {
        val constants = mutableListOf<Int>()
        override fun performHapticFeedback(feedbackConstant: Int): Boolean {
            constants.add(feedbackConstant)
            return true
        }
    }

    @Test
    fun inProcessAndDefaultRegistryClientDispatchesToAndroidHapticsHost() {
        val ctx: Context = ApplicationProvider.getApplicationContext()
        val host = AndroidHapticsHost(ctx)
        val view = RecordingView(ctx)
        host.attachView(0L, view)

        NvServiceRegistry.registerProvider(HapticsDirectConstants.SERVICE_ID, host)
        try {
            val client = HapticsClient()
            client.prepare(HapticStyle.ImpactMedium)
            client.impact(ImpactStyle.Medium)
            client.notification(NotificationHaptic.Success)
            client.selection()
            client.interaction(InteractionHaptic.ToggleOn)

            assertEquals(
                listOf(
                    AndroidHapticsHost.viewFeedbackConstant(HapticStyle.ImpactMedium, Build.VERSION.SDK_INT),
                    AndroidHapticsHost.viewFeedbackConstant(HapticStyle.NotificationSuccess, Build.VERSION.SDK_INT),
                    AndroidHapticsHost.viewFeedbackConstant(HapticStyle.Selection, Build.VERSION.SDK_INT),
                    AndroidHapticsHost.viewFeedbackConstant(HapticStyle.ToggleOn, Build.VERSION.SDK_INT),
                ),
                view.constants,
            )
        } finally {
            NvServiceRegistry.unregisterProvider(HapticsDirectConstants.SERVICE_ID)
        }
    }

    @Test
    fun mockTransportClientRoundTripsAllMethodsAndErrors() {
        val tx = MockHapticsTransport()
        val client = HapticsClient(tx)

        client.prepare(HapticStyle.ImpactHeavy)
        client.impact(ImpactStyle.Heavy)
        client.notification(NotificationHaptic.Warning)
        client.selection()
        client.interaction(InteractionHaptic.LongPress)

        assertEquals(
            listOf("prepare:ImpactHeavy", "impact:Heavy", "notification:Warning", "selection", "interaction:LongPress"),
            tx.log,
        )

        tx.failUnsupported = true
        try {
            client.selection()
            fail("expected DirectException")
        } catch (ex: DirectException) {
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, ex.statusCode())
        }
    }
}
