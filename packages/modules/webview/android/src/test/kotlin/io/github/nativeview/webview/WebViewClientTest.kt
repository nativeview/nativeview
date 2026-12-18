package io.github.nativeview.webview

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.WebViewClient
import io.github.nativeview.hybrid.WebViewConfig
import io.github.nativeview.hybrid.WebViewDirectConstants
import io.github.nativeview.hybrid.WebViewErrorEvent
import io.github.nativeview.hybrid.WebViewLoadEndEvent
import io.github.nativeview.hybrid.WebViewLoadStartEvent
import io.github.nativeview.hybrid.WebViewMessageEvent
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger

private class MemoryWebViewTransport(
    private val host: AndroidWebViewHost,
    private val surfaceToken: Long = 1L,
) : NvTransport {
    private data class Sub(val serviceId: Int, val listener: NvTransport.EventListener)
    private val subs = CopyOnWriteArrayList<Sub>()
    val unsubCount = AtomicInteger(0)
    val activeSubscribers: Int get() = subs.size

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != WebViewDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val r = WireCodec.Reader(request)
        val w = WireCodec.Writer()
        when (methodId) {
            WebViewDirectConstants.METHOD_CAPABILITIES -> host.capabilities(surfaceToken).encodeWire(w)
            WebViewDirectConstants.METHOD_CREATE_SESSION ->
                w.putU32(host.createSession(surfaceToken, WebViewConfig.decodeWire(r)))
            WebViewDirectConstants.METHOD_CLOSE_SESSION -> host.closeSession(surfaceToken, r.readU32())
            WebViewDirectConstants.METHOD_NAVIGATE -> host.navigate(surfaceToken, r.readU32(), r.readStr())
            WebViewDirectConstants.METHOD_NAVIGATION_STATE -> host.navigationState(surfaceToken, r.readU32()).encodeWire(w)
            WebViewDirectConstants.METHOD_CURRENT_URL ->
                return host.currentUrl(surfaceToken, r.readU32()).toByteArray(Charsets.UTF_8)
            WebViewDirectConstants.METHOD_POST_MESSAGE -> host.postMessage(surfaceToken, r.readU32(), r.readStr())
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
        }
        return w.toByteArray()
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        if (methodId == WebViewDirectConstants.METHOD_EVALUATE_SCRIPT) {
            val r = WireCodec.Reader(request)
            r.readU32()
            val script = r.readStr()
            onComplete.onComplete(0, "eval:$script".toByteArray(Charsets.UTF_8))
            return NvTransport.CancelHandle {}
        }
        onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(serviceId: Int, listener: NvTransport.EventListener): NvTransport.EventSubscription {
        val entry = Sub(serviceId, listener)
        subs.add(entry)
        return NvTransport.EventSubscription {
            if (subs.remove(entry)) unsubCount.incrementAndGet()
        }
    }

    fun emitRaw(eventId: Int, payload: ByteArray) {
        for (s in subs) {
            if (s.serviceId == WebViewDirectConstants.SERVICE_ID) {
                s.listener.onEvent(eventId, 0, payload)
            }
        }
    }

    fun emitLoadStart(sid: Int, url: String) {
        val w = WireCodec.Writer()
        WebViewLoadStartEvent(sid, url).encodeWire(w)
        emitRaw(WebViewDirectConstants.EVENT_LOAD_START, w.toByteArray())
    }

    fun emitLoadEnd(sid: Int, url: String) {
        val w = WireCodec.Writer()
        WebViewLoadEndEvent(sid, url, canGoBack = true, canGoForward = false).encodeWire(w)
        emitRaw(WebViewDirectConstants.EVENT_LOAD_END, w.toByteArray())
    }

    fun emitMessage(sid: Int, body: String) {
        val w = WireCodec.Writer()
        WebViewMessageEvent(sid, body).encodeWire(w)
        emitRaw(WebViewDirectConstants.EVENT_MESSAGE, w.toByteArray())
    }

    fun emitError(sid: Int, code: Int, message: String) {
        val w = WireCodec.Writer()
        WebViewErrorEvent(sid, code, message).encodeWire(w)
        emitRaw(WebViewDirectConstants.EVENT_ERROR, w.toByteArray())
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class WebViewClientTest {
    @Test
    fun inProcessAndroidHostAndDefaultRegistryWork() {
        val host = AndroidWebViewHost(RuntimeEnvironment.getApplication())
        NvServiceRegistry.registerProvider(WebViewDirectConstants.SERVICE_ID, host)
        try {
            val client = WebViewClient()
            assertTrue(client.capabilities().supported)
            val sid = client.createSession(WebViewConfig(initialUrl = "https://example.com/"))
            client.navigate(sid, "https://example.com/docs")
            try {
                client.navigate(sid, "javascript:alert(1)")
                fail("expected blocked url")
            } catch (e: DirectException) {
                assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
            }
            client.closeSession(sid)
        } finally {
            NvServiceRegistry.unregisterProvider(WebViewDirectConstants.SERVICE_ID)
            host.close()
        }
    }

    @Test
    fun wireTransportAndEventFlowsCoverAllEventsFanOutBufferingAndUnsubscribe() = runBlocking {
        val host = AndroidWebViewHost(RuntimeEnvironment.getApplication())
        val tx = MemoryWebViewTransport(host)
        val client = WebViewClient(tx)
        try {
            val sid = client.createSession(WebViewConfig(initialUrl = "https://example.com/"))
            assertEquals("eval:2+2", client.evaluateScript(sid, "2+2"))

            val endA = mutableListOf<String>()
            val endB = mutableListOf<String>()
            val starts = mutableListOf<String>()
            val msgs = mutableListOf<String>()
            val errs = mutableListOf<Int>()

            val jobA = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                client.loadEnd.collect { endA.add(it.url) }
            }
            val jobB = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                client.loadEnd.collect { endB.add(it.url) }
            }
            val jobS = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                client.loadStart.collect { starts.add(it.url) }
            }
            val jobM = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                client.message.collect { msgs.add(it.body) }
            }
            val jobE = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                client.error.collect { errs.add(it.code) }
            }

            assertEquals(5, tx.activeSubscribers)
            tx.emitRaw(WebViewDirectConstants.EVENT_LOAD_END, byteArrayOf(0x7F))
            tx.emitLoadStart(sid, "https://example.com/1")
            tx.emitLoadEnd(sid, "https://example.com/1")
            tx.emitMessage(sid, "ping")
            tx.emitError(sid, WireCodec.ModStatus.IO_ERROR.code, "net")

            jobA.cancel(); jobA.join()
            tx.emitLoadEnd(sid, "https://example.com/2")

            assertEquals(listOf("https://example.com/1"), endA)
            assertEquals(listOf("https://example.com/1", "https://example.com/2"), endB)
            assertEquals(listOf("https://example.com/1"), starts)
            assertEquals(listOf("ping"), msgs)
            assertEquals(listOf(WireCodec.ModStatus.IO_ERROR.code), errs)

            jobB.cancel(); jobS.cancel(); jobM.cancel(); jobE.cancel()
            jobB.join(); jobS.join(); jobM.join(); jobE.join()
            assertEquals(0, tx.activeSubscribers)

            val buffered = mutableListOf<String>()
            val gate = CompletableDeferred<Unit>()
            val bufJob = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                client.message
                    .buffer(capacity = 2, onBufferOverflow = BufferOverflow.DROP_OLDEST)
                    .take(3)
                    .collect { ev ->
                        buffered.add(ev.body)
                        if (buffered.size == 1) gate.await()
                    }
            }
            tx.emitMessage(sid, "m1")
            for (m in listOf("m2", "m3", "m4", "m5")) tx.emitMessage(sid, m)
            gate.complete(Unit)
            bufJob.join()
            assertEquals(listOf("m1", "m4", "m5"), buffered)
            assertEquals(0, tx.activeSubscribers)
            client.closeSession(sid)
        } finally {
            host.close()
        }
    }
}
