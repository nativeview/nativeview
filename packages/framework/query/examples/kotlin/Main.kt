package io.github.nativeview.query.example

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.QueryClient
import io.github.nativeview.hybrid.QueryClientConfig
import io.github.nativeview.hybrid.QueryDirectConstants
import io.github.nativeview.hybrid.QueryEntryState
import io.github.nativeview.hybrid.QueryOptions
import io.github.nativeview.hybrid.QuerySnapshot

/**
 * Minimal local wire [NvTransport] for standalone desktop JVM execution.
 * In Android apps, call `QueryModule.load()` and pass `JniNvTransport(runtimeHandle)`.
 */
private class LocalQueryTransport : NvTransport {
    private var nextClient = 0L
    private var nextSlot = 0L
    private val slotData = LinkedHashMap<Long, ByteArray>()
    private val keyToSlot = LinkedHashMap<String, Long>()
    private val slotTags = LinkedHashMap<Long, Set<String>>()
    private val staleSlots = HashSet<Long>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != QueryDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val r = WireCodec.Reader(request)
        val w = WireCodec.Writer()
        return when (methodId) {
            QueryDirectConstants.METHOD_CREATE_CLIENT -> {
                QueryClientConfig.decodeWire(r)
                w.putU64(++nextClient)
                w.toByteArray()
            }
            QueryDirectConstants.METHOD_DESTROY_CLIENT -> {
                r.readU64()
                ByteArray(0)
            }
            QueryDirectConstants.METHOD_SUBSCRIBE -> {
                r.readU64()
                val proc = r.readStr()
                val args = r.readBytes()
                val tagCount = r.readU32()
                val tags = HashSet<String>()
                for (i in 0 until tagCount) tags.add(r.readStr())
                QueryOptions.decodeWire(r)
                val key = "$proc:${String(args)}"
                val slot = keyToSlot.getOrPut(key) { ++nextSlot }
                slotTags[slot] = tags
                w.putU64(slot)
                w.toByteArray()
            }
            QueryDirectConstants.METHOD_SET_QUERY_DATA -> {
                r.readU64()
                val proc = r.readStr()
                val args = r.readBytes()
                val data = r.readBytes()
                val key = "$proc:${String(args)}"
                val slot = keyToSlot.getOrPut(key) { ++nextSlot }
                slotData[slot] = data
                staleSlots.remove(slot)
                ByteArray(0)
            }
            QueryDirectConstants.METHOD_READ -> {
                r.readU64()
                val slot = r.readU64()
                val data = slotData[slot]
                val state = when {
                    data == null -> QueryEntryState.Pending
                    staleSlots.contains(slot) -> QueryEntryState.Stale
                    else -> QueryEntryState.Fresh
                }
                QuerySnapshot(state, data, null, null, 1_000L, false).encodeWire(w)
                w.toByteArray()
            }
            QueryDirectConstants.METHOD_INVALIDATE_TAG -> {
                r.readU64()
                val tag = r.readStr()
                var count = 0
                for ((slot, tags) in slotTags) {
                    if (tags.contains(tag)) {
                        staleSlots.add(slot)
                        count++
                    }
                }
                w.putU32(count)
                w.toByteArray()
            }
            QueryDirectConstants.METHOD_DEHYDRATE -> {
                r.readU64()
                "NV0Q".toByteArray(Charsets.US_ASCII)
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

fun main() {
    val transport: NvTransport = LocalQueryTransport()

    // #region quickstart
    val query = QueryClient(transport)
    val client = query.createClient(
        QueryClientConfig(
            baseUrl = "https://api.example.com",
            rpcPrefix = "/rpc",
            defaultStaleTimeMs = 60_000L,
            defaultGcTimeMs = 300_000L,
            bearerToken = null,
            allowLoopback = false,
            timeoutMs = 10_000,
        ),
    )

    val opts = QueryOptions(
        staleTimeMs = 60_000L,
        gcTimeMs = 300_000L,
        retryCount = 0,
        refetchOnFocus = true,
        refetchOnReconnect = true,
    )
    val slot = query.subscribe(client, "app.v1.Users/Get", "id=42".toByteArray(), listOf("users"), opts)
    query.setQueryData(client, "app.v1.Users/Get", "id=42".toByteArray(), "alice".toByteArray())

    val snap = query.read(client, slot)
    val invalidated = query.invalidateTag(client, "users")
    val snapshotBytes = query.dehydrate(client)
    query.destroyClient(client)
    // #endregion quickstart

    check(snap.state == QueryEntryState.Fresh)
    check(invalidated == 1)
    check(String(snapshotBytes.copyOfRange(0, 4), Charsets.US_ASCII) == "NV0Q")
    println("Kotlin QueryClient example passed")
}
