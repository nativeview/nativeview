package io.github.nativeview.share

import android.content.Context
import android.os.Build
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ShareClient
import io.github.nativeview.hybrid.ShareDirectConstants
import io.github.nativeview.hybrid.ShareOutcome
import io.github.nativeview.hybrid.SharePayload
import io.github.nativeview.hybrid.ShareResult
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.Executor
import java.util.concurrent.atomic.AtomicBoolean

private class MockShareTransport : NvTransport {
    val shared = mutableListOf<SharePayload>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != ShareDirectConstants.SERVICE_ID) {
            throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        return when (methodId) {
            ShareDirectConstants.METHOD_CAN_SHARE ->
                WireCodec.Writer().apply { putBool(true) }.toByteArray()
            ShareDirectConstants.METHOD_SHARE -> {
                val r = WireCodec.Reader(request)
                val payload = SharePayload.decodeWire(r)
                r.requireEnd()
                if (payload.text == null && payload.url == null && payload.filePaths.isEmpty()) {
                    throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "empty payload")
                }
                shared.add(payload)
                val w = WireCodec.Writer()
                ShareResult(outcome = ShareOutcome.Completed, activityType = "mock.share").encodeWire(w)
                w.toByteArray()
            }
            else -> throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
        }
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
@Config(sdk = [Build.VERSION_CODES.TIRAMISU])
class ShareClientTest {
    private val directExecutor = Executor { it.run() }

    @Test
    fun inProcessAndDefaultRegistryClientValidatesThroughAndroidShareHost() = runBlocking {
        val ctx: Context = ApplicationProvider.getApplicationContext()
        val host = AndroidShareHost(ctx, mainExecutor = directExecutor)
        NvServiceRegistry.registerProvider(ShareDirectConstants.SERVICE_ID, host)
        try {
            val client = ShareClient()
            // Validation rejection happens directly inside AndroidShareHost.
            try {
                client.share(SharePayload(title = null, text = null, url = null, filePaths = emptyList(), subject = null))
                fail("expected DirectException")
            } catch (ex: DirectException) {
                assertEquals(WireCodec.ModStatus.INVALID_ARG.code, ex.statusCode())
            }
            try {
                client.share(SharePayload(title = null, text = null, url = "javascript:alert(1)", filePaths = emptyList(), subject = null))
                fail("expected DirectException")
            } catch (ex: DirectException) {
                assertEquals(WireCodec.ModStatus.INVALID_ARG.code, ex.statusCode())
            }
        } finally {
            NvServiceRegistry.unregisterProvider(ShareDirectConstants.SERVICE_ID)
            host.dispose()
        }
    }

    @Test
    fun mockTransportClientRoundTripsAsyncAndCancellation() = runBlocking {
        val tx = MockShareTransport()
        val client = ShareClient(tx)

        assertTrue(client.canShare())
        val res = client.share(
            SharePayload(
                title = "NativeView",
                text = "Hello Kotlin",
                url = "https://nativeview.dev",
                filePaths = listOf("/tmp/a.pdf"),
                subject = "Docs",
            ),
        )
        assertEquals(ShareOutcome.Completed, res.outcome)
        assertEquals("mock.share", res.activityType)
        assertEquals(1, tx.shared.size)

        try {
            client.share(SharePayload(title = null, text = null, url = null, filePaths = emptyList(), subject = null))
            fail("expected DirectException")
        } catch (ex: DirectException) {
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, ex.statusCode())
        }

        val cancelled = AtomicBoolean(false)
        val hangingTx = object : NvTransport {
            override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray = ByteArray(0)
            override fun invokeAsync(
                serviceId: Int,
                methodId: Int,
                request: ByteArray,
                onComplete: NvTransport.Completion,
            ): NvTransport.CancelHandle = NvTransport.CancelHandle { cancelled.set(true) }
            override fun subscribeEvents(serviceId: Int, listener: NvTransport.EventListener) =
                NvTransport.EventSubscription {}
        }
        val cancelClient = ShareClient(hangingTx)
        var sawCancel = false
        val job = launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                cancelClient.share(SharePayload(title = null, text = "wait", url = null, filePaths = emptyList(), subject = null))
            } catch (_: CancellationException) {
                sawCancel = true
            }
        }
        job.cancel()
        job.join()
        assertTrue(cancelled.get())
        assertTrue(sawCancel)
        assertNull(tx.shared.first().title.takeIf { it == "nope" })
    }
}
