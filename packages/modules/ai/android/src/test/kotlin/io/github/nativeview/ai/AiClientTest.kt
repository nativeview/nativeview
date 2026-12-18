package io.github.nativeview.ai

import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AiAvailability
import io.github.nativeview.hybrid.AiCapabilities
import io.github.nativeview.hybrid.AiClient
import io.github.nativeview.hybrid.AiDirectConstants
import io.github.nativeview.hybrid.AiGenerationRequest
import io.github.nativeview.hybrid.AiGenerationResponse
import io.github.nativeview.hybrid.AiLocality
import io.github.nativeview.hybrid.AiMessage
import io.github.nativeview.hybrid.AiMessageRole
import io.github.nativeview.hybrid.AiProvider
import io.github.nativeview.hybrid.SmartReplyEntry
import io.github.nativeview.hybrid.SmartReplyRequest
import io.github.nativeview.hybrid.SmartReplySuggestion
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

private class MemoryAiProvider : AiProvider {
    @Volatile var deferGenerate: Boolean = false
    val lastCancelled = AtomicLong(0L)
    private val pending = ConcurrentHashMap<Long, (Int, AiGenerationResponse?) -> Unit>()

    override fun availability(surfaceToken: Long) = AiAvailability.Available

    override fun capabilities(surfaceToken: Long) = AiCapabilities(
        onDevice = true,
        supportsRemote = false,
        supportsTextGeneration = true,
        supportsSmartReply = true,
        supportsStreaming = false,
        backendName = "kotlin-memory-ai",
    )

    override fun generateText(
        surfaceToken: Long,
        requestId: Long,
        request: AiGenerationRequest,
        onDone: (Int, AiGenerationResponse?) -> Unit,
    ) {
        if (request.locality == AiLocality.RemoteOnly) {
            onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
            return
        }
        if (deferGenerate) {
            pending[requestId] = onDone
            return
        }
        val content = request.messages.lastOrNull()?.content ?: "empty"
        onDone(
            WireCodec.ModStatus.OK.code,
            AiGenerationResponse(text = "echo:$content", model = "kotlin-memory-ai", finishReason = "stop"),
        )
    }

    override fun suggestReplies(
        surfaceToken: Long,
        requestId: Long,
        request: SmartReplyRequest,
        onDone: (Int, List<SmartReplySuggestion>?) -> Unit,
    ) {
        val limit = (if (request.maxSuggestions == 0) 3 else request.maxSuggestions).coerceAtLeast(1)
        val out = listOf(
            SmartReplySuggestion(text = "Sounds good!", confidence = 0.9f),
            SmartReplySuggestion(text = "Let me check.", confidence = 0.8f),
        ).take(limit)
        onDone(WireCodec.ModStatus.OK.code, out)
    }

    override fun cancel(surfaceToken: Long, requestId: Long) {
        lastCancelled.set(requestId)
        pending.remove(requestId)?.invoke(WireCodec.ModStatus.CANCELLED.code, null)
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class AiClientTest {
    @After
    fun tearDown() {
        NvServiceRegistry.clear()
    }

    @Test
    fun inProcessAndroidHostDefaultRegistryAndCancellation() = runBlocking {
        NvServiceRegistry.clear()

        // Real AndroidAiHost over Robolectric Context.
        val androidHost = AndroidAiHost(ApplicationProvider.getApplicationContext())
        try {
            val androidClient = AiClient(androidHost)
            assertEquals("android-text-classifier", androidClient.capabilities().backendName)
            try {
                androidClient.generateText(
                    AiGenerationRequest(messages = listOf(AiMessage(role = AiMessageRole.User, content = "hi")))
                )
                fail("AndroidAiHost should report UNSUPPORTED for generateText")
            } catch (e: DirectException) {
                assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode())
            }
        } finally {
            androidHost.close()
        }

        // Default registry with MemoryAiProvider + coroutine cancellation.
        val provider = MemoryAiProvider()
        NvServiceRegistry.registerProvider(AiDirectConstants.SERVICE_ID, provider)
        val client = AiClient()

        assertEquals(AiAvailability.Available, client.availability())
        assertTrue(client.capabilities().supportsTextGeneration)

        val gen = client.generateText(
            AiGenerationRequest(
                systemPrompt = "Be brief",
                messages = listOf(AiMessage(role = AiMessageRole.User, content = "Hello")),
                locality = AiLocality.LocalOnly,
            )
        )
        assertEquals("echo:Hello", gen.text)

        val replies = client.suggestReplies(
            SmartReplyRequest(
                entries = listOf(SmartReplyEntry(senderId = "sam", text = "Lunch?", isSelf = false, sentAtUnixMs = 1L)),
                maxSuggestions = 2,
            )
        )
        assertEquals(listOf("Sounds good!", "Let me check."), replies.map { it.text })

        provider.deferGenerate = true
        val job = async {
            client.generateText(
                AiGenerationRequest(messages = listOf(AiMessage(role = AiMessageRole.User, content = "slow")))
            )
        }
        delay(20)
        job.cancel()
        try {
            job.await()
            fail("expected cancellation")
        } catch (_: CancellationException) {
            // expected
        }
        assertTrue(provider.lastCancelled.get() != 0L)
    }

    @Test
    fun wireTransportRoundTrip() = runBlocking {
        val provider = MemoryAiProvider()
        val transport = object : NvTransport {
            override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
                require(serviceId == AiDirectConstants.SERVICE_ID)
                val w = WireCodec.Writer()
                when (methodId) {
                    AiDirectConstants.METHOD_AVAILABILITY -> w.putU8(provider.availability(0L).rawValue)
                    AiDirectConstants.METHOD_CAPABILITIES -> provider.capabilities(0L).encodeWire(w)
                    else -> throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown")
                }
                return w.toByteArray()
            }

            override fun invokeAsync(
                serviceId: Int,
                methodId: Int,
                request: ByteArray,
                onComplete: NvTransport.Completion,
            ): NvTransport.CancelHandle {
                require(serviceId == AiDirectConstants.SERVICE_ID)
                val r = WireCodec.Reader(request)
                when (methodId) {
                    AiDirectConstants.METHOD_GENERATE_TEXT -> {
                        val req = AiGenerationRequest.decodeWire(r)
                        r.requireEnd()
                        provider.generateText(0L, 1L, req) { st, resp ->
                            if (st != 0 || resp == null) {
                                onComplete.onComplete(st, null)
                            } else {
                                val w = WireCodec.Writer()
                                resp.encodeWire(w)
                                onComplete.onComplete(0, w.toByteArray())
                            }
                        }
                    }
                    AiDirectConstants.METHOD_SUGGEST_REPLIES -> {
                        val req = SmartReplyRequest.decodeWire(r)
                        r.requireEnd()
                        provider.suggestReplies(0L, 2L, req) { st, list ->
                            if (st != 0 || list == null) {
                                onComplete.onComplete(st, null)
                            } else {
                                val w = WireCodec.Writer()
                                w.putU32(list.size)
                                for (item in list) item.encodeWire(w)
                                onComplete.onComplete(0, w.toByteArray())
                            }
                        }
                    }
                    else -> onComplete.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, null)
                }
                return NvTransport.CancelHandle { provider.cancel(0L, 1L) }
            }

            override fun subscribeEvents(
                serviceId: Int,
                listener: NvTransport.EventListener,
            ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
        }

        val client = AiClient(transport)
        assertEquals(AiAvailability.Available, client.availability())
        assertEquals("echo:Wire", client.generateText(
            AiGenerationRequest(messages = listOf(AiMessage(role = AiMessageRole.User, content = "Wire")))
        ).text)
        val replies = client.suggestReplies(
            SmartReplyRequest(
                entries = listOf(SmartReplyEntry(senderId = "a", text = "Hi", isSelf = false, sentAtUnixMs = 1L)),
                maxSuggestions = 1,
            )
        )
        assertEquals(listOf("Sounds good!"), replies.map { it.text })
    }
}
