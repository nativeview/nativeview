package io.github.nativeview.linking

import android.os.Build
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AppClipOverlayPosition
import io.github.nativeview.hybrid.LinkingClient
import io.github.nativeview.hybrid.LinkingDirectConstants
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger

private class MockLinkingTransport : NvTransport {
    val opened = mutableListOf<String>()
    val pending = ArrayDeque<String>()

    private data class Sub(val serviceId: Int, val listener: NvTransport.EventListener)
    private val subs = CopyOnWriteArrayList<Sub>()
    val unsubscribeCount = AtomicInteger(0)
    val activeSubscribers: Int get() = subs.size

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != LinkingDirectConstants.SERVICE_ID) {
            throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        return when (methodId) {
            LinkingDirectConstants.METHOD_OPEN_URL -> {
                val url = String(request, Charsets.UTF_8)
                UrlValidator.validateOutgoingUrl(url, true)
                opened.add(url)
                ByteArray(0)
            }
            LinkingDirectConstants.METHOD_CAN_OPEN_URL -> {
                val url = String(request, Charsets.UTF_8)
                val validated = UrlValidator.validateOutgoingUrl(url, false)
                val ok = !UrlValidator.isDangerousOutgoingUrl(validated) &&
                    (validated.startsWith("https://") || validated.startsWith("nvdemo://"))
                WireCodec.Writer().apply { putBool(ok) }.toByteArray()
            }
            LinkingDirectConstants.METHOD_TAKE_PENDING_URL -> {
                val next = pending.removeFirstOrNull() ?: return byteArrayOf(0)
                val b = next.toByteArray(Charsets.UTF_8)
                ByteArray(1 + b.size).also { it[0] = 1; System.arraycopy(b, 0, it, 1, b.size) }
            }
            LinkingDirectConstants.METHOD_IS_APP_CLIP ->
                WireCodec.Writer().apply { putBool(false) }.toByteArray()
            LinkingDirectConstants.METHOD_PRESENT_APP_CLIP_OVERLAY,
            LinkingDirectConstants.METHOD_DISMISS_APP_CLIP_OVERLAY ->
                throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "not iOS")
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
    ): NvTransport.EventSubscription {
        val entry = Sub(serviceId, listener)
        subs.add(entry)
        return NvTransport.EventSubscription {
            if (subs.remove(entry)) unsubscribeCount.incrementAndGet()
        }
    }

    fun emitRaw(eventId: Int, payload: ByteArray = ByteArray(0)) {
        for (s in subs) {
            if (s.serviceId == LinkingDirectConstants.SERVICE_ID) {
                s.listener.onEvent(eventId, 0, payload)
            }
        }
    }

    fun enqueueAndWake(url: String) {
        pending.addLast(url)
        emitRaw(LinkingDirectConstants.EVENT_URL_RECEIVED)
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.TIRAMISU])
class LinkingClientTest {
    @Test
    fun inProcessAndDefaultRegistryClientUsesAndroidLinkingHost() {
        val opened = mutableListOf<String>()
        val opener = object : LinkingNative.Opener {
            override fun open(url: String): Int {
                opened.add(url)
                return WireCodec.ModStatus.OK.code
            }
            override fun canOpen(url: String): Int =
                if (url.startsWith("https://") || url.startsWith("nvdemo://")) 1 else 0
        }
        val host = AndroidLinkingHost(opener)
        assertTrue(host.deliverLaunchUrl("nvdemo://launch/42"))
        assertTrue(host.handleIncomingUrl("nvdemo://inbox/1"))

        NvServiceRegistry.registerProvider(LinkingDirectConstants.SERVICE_ID, host)
        try {
            val client = LinkingClient()
            assertTrue(client.canOpenUrl("https://nativeview.dev"))
            assertFalse(client.canOpenUrl("javascript:alert(1)"))
            client.openUrl("https://nativeview.dev/docs")
            assertEquals(listOf("https://nativeview.dev/docs"), opened)

            assertEquals("nvdemo://launch/42", client.takePendingUrl())
            assertEquals("nvdemo://inbox/1", client.takePendingUrl())
            assertNull(client.takePendingUrl())
            assertFalse(client.isAppClip())

            try {
                client.openUrl("javascript:alert(1)")
                fail("expected DirectException")
            } catch (ex: DirectException) {
                assertEquals(WireCodec.ModStatus.INVALID_ARG.code, ex.statusCode())
            }
            try {
                client.presentAppClipOverlay(AppClipOverlayPosition.Bottom)
                fail("expected DirectException")
            } catch (ex: DirectException) {
                assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, ex.statusCode())
            }
        } finally {
            NvServiceRegistry.unregisterProvider(LinkingDirectConstants.SERVICE_ID)
        }
    }

    @Test
    fun mockTransportFlowFanoutUnsubscribeBufferingMalformedAndStress() = runBlocking {
        val tx = MockLinkingTransport()
        val client = LinkingClient(tx)

        assertTrue(client.canOpenUrl("https://nativeview.dev"))
        client.openUrl("https://nativeview.dev")
        assertEquals(listOf("https://nativeview.dev"), tx.opened)

        var wakesA = 0
        var wakesB = 0
        val jobA = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
            client.urlReceived.collect { wakesA += 1 }
        }
        val jobB = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
            client.urlReceived.collect { wakesB += 1 }
        }
        assertEquals(2, tx.activeSubscribers)

        // Malformed non-empty payload must be dropped silently.
        tx.emitRaw(LinkingDirectConstants.EVENT_URL_RECEIVED, byteArrayOf(0xFF.toByte()))
        tx.enqueueAndWake("nvdemo://one")
        tx.enqueueAndWake("nvdemo://two")
        assertEquals(2, wakesA)
        assertEquals(2, wakesB)
        assertEquals("nvdemo://one", client.takePendingUrl())
        assertEquals("nvdemo://two", client.takePendingUrl())

        jobA.cancel()
        jobA.join()
        assertEquals(1, tx.activeSubscribers)
        tx.enqueueAndWake("nvdemo://three")
        assertEquals(2, wakesA)
        assertEquals(3, wakesB)

        jobB.cancel()
        jobB.join()
        assertEquals(0, tx.activeSubscribers)
        assertEquals(2, tx.unsubscribeCount.get())

        // Bounded DROP_OLDEST buffering under burst load.
        val collected = mutableListOf<Int>()
        val gate = CompletableDeferred<Unit>()
        var seq = 0
        val bufJob = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
            client.urlReceived
                .buffer(capacity = 2, onBufferOverflow = BufferOverflow.DROP_OLDEST)
                .take(3)
                .collect {
                    collected.add(++seq)
                    if (collected.size == 1) gate.await()
                }
        }
        tx.emitRaw(LinkingDirectConstants.EVENT_URL_RECEIVED)
        repeat(4) { tx.emitRaw(LinkingDirectConstants.EVENT_URL_RECEIVED) }
        gate.complete(Unit)
        bufJob.join()
        assertEquals(3, collected.size)
        assertEquals(0, tx.activeSubscribers)

        // Rapid subscribe/emit/cancel stress loop.
        var stressHits = 0
        repeat(100) {
            val j = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                client.urlReceived.collect { stressHits += 1 }
            }
            tx.emitRaw(LinkingDirectConstants.EVENT_URL_RECEIVED)
            j.cancel()
            j.join()
        }
        assertEquals(100, stressHits)
        assertEquals(0, tx.activeSubscribers)
    }
}
