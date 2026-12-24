package io.github.nativeview.query

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.QueryClient
import io.github.nativeview.hybrid.QueryClientConfig
import io.github.nativeview.hybrid.QueryDirectConstants
import io.github.nativeview.hybrid.QueryDirtyEvent
import io.github.nativeview.hybrid.QueryEntryState
import io.github.nativeview.hybrid.QueryOptions
import io.github.nativeview.hybrid.QuerySlotsChangedEvent
import io.github.nativeview.hybrid.QuerySnapshot
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import java.io.BufferedInputStream
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicBoolean

private fun findRepoRoot(): File? {
    var cur: File? = File(System.getProperty("user.dir") ?: ".").canonicalFile
    while (cur != null) {
        if (File(cur, "Cargo.lock").isFile) return cur
        cur = cur.parentFile
    }
    return null
}

private fun dylibName(stem: String): String {
    val os = (System.getProperty("os.name") ?: "").lowercase()
    return when {
        os.contains("win") -> "$stem.dll"
        os.contains("mac") -> "lib$stem.dylib"
        else -> "lib$stem.so"
    }
}

private class LoopbackQueryWireTransport : NvTransport {
    private val listeners = CopyOnWriteArrayList<NvTransport.EventListener>()
    private var nextClient = 0L
    private var nextSlot = 0L
    private val liveClients = HashSet<Long>()
    private val slotData = HashMap<Long, ByteArray>()
    private val staleSlots = HashSet<Long>()

    private fun emitDirty(clientId: Long, slot: Long) {
        val w = WireCodec.Writer()
        QueryDirtyEvent(clientId, listOf(slot)).encodeWire(w)
        val payload = w.toByteArray()
        for (l in listeners) {
            l.onEvent(QueryDirectConstants.EVENT_SLOTS_CHANGED, 0, payload)
        }
    }

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != QueryDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val r = WireCodec.Reader(request)
        val w = WireCodec.Writer()
        return when (methodId) {
            QueryDirectConstants.METHOD_CREATE_CLIENT -> {
                QueryClientConfig.decodeWire(r)
                val id = ++nextClient
                liveClients.add(id)
                w.putU64(id)
                w.toByteArray()
            }
            QueryDirectConstants.METHOD_DESTROY_CLIENT -> {
                val id = r.readU64()
                liveClients.remove(id)
                ByteArray(0)
            }
            QueryDirectConstants.METHOD_LIVE_CLIENT_COUNT -> {
                w.putU32(liveClients.size)
                w.toByteArray()
            }
            QueryDirectConstants.METHOD_SUBSCRIBE -> {
                r.readU64()
                r.readStr()
                r.readBytes()
                val n = r.readU32()
                for (i in 0 until n) r.readStr()
                QueryOptions.decodeWire(r)
                val slot = ++nextSlot
                w.putU64(slot)
                w.toByteArray()
            }
            QueryDirectConstants.METHOD_SET_QUERY_DATA -> {
                val cid = r.readU64()
                r.readStr()
                r.readBytes()
                val data = r.readBytes()
                val slot = nextSlot
                slotData[slot] = data
                staleSlots.remove(slot)
                emitDirty(cid, slot)
                ByteArray(0)
            }
            QueryDirectConstants.METHOD_READ -> {
                r.readU64()
                val slot = r.readU64()
                val data = slotData[slot]
                val st = when {
                    data == null -> QueryEntryState.Pending
                    staleSlots.contains(slot) -> QueryEntryState.Stale
                    else -> QueryEntryState.Fresh
                }
                QuerySnapshot(st, data, null, null, 1_000L, false).encodeWire(w)
                w.toByteArray()
            }
            QueryDirectConstants.METHOD_IS_STALE -> {
                r.readU64()
                val slot = r.readU64()
                w.putBool(staleSlots.contains(slot))
                w.toByteArray()
            }
            QueryDirectConstants.METHOD_INVALIDATE_TAG -> {
                val cid = r.readU64()
                r.readStr()
                staleSlots.add(nextSlot)
                emitDirty(cid, nextSlot)
                w.putU32(1)
                w.toByteArray()
            }
            QueryDirectConstants.METHOD_DEHYDRATE -> {
                r.readU64()
                "NV0Q".toByteArray(Charsets.US_ASCII)
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method $methodId")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        val r = WireCodec.Reader(request)
        return when (methodId) {
            QueryDirectConstants.METHOD_FETCH -> {
                val cid = r.readU64()
                val slot = r.readU64()
                val body = "user:alice-wire".toByteArray(Charsets.UTF_8)
                slotData[slot] = body
                staleSlots.remove(slot)
                emitDirty(cid, slot)
                val w = WireCodec.Writer()
                QuerySnapshot(QueryEntryState.Fresh, body, null, null, 1_000L, false).encodeWire(w)
                onComplete.onComplete(0, w.toByteArray())
                NvTransport.CancelHandle {}
            }
            QueryDirectConstants.METHOD_RUN_ACTION -> {
                val cid = r.readU64()
                r.readStr()
                r.readBytes()
                staleSlots.add(nextSlot)
                emitDirty(cid, nextSlot)
                onComplete.onComplete(0, "updated-wire".toByteArray(Charsets.UTF_8))
                NvTransport.CancelHandle {}
            }
            else -> {
                onComplete.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, ByteArray(0))
                NvTransport.CancelHandle {}
            }
        }
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription {
        listeners.add(listener)
        return NvTransport.EventSubscription { listeners.remove(listener) }
    }
}

private class LoopbackRpcServer : AutoCloseable {
    private val socket = ServerSocket(0, 16, InetAddress.getByName("127.0.0.1"))
    private val running = AtomicBoolean(true)
    val baseUrl: String = "http://127.0.0.1:${socket.localPort}"

    private val thread = Thread {
        while (running.get()) {
            val client = try {
                socket.accept()
            } catch (_: Throwable) {
                break
            }
            client.use { conn ->
                conn.soTimeout = 5_000
                val input = BufferedInputStream(conn.getInputStream())
                val headerBuf = StringBuilder()
                while (true) {
                    val b = input.read()
                    if (b < 0) break
                    headerBuf.append(b.toChar())
                    val len = headerBuf.length
                    if (len >= 4 &&
                        headerBuf[len - 4] == '\r' &&
                        headerBuf[len - 3] == '\n' &&
                        headerBuf[len - 2] == '\r' &&
                        headerBuf[len - 1] == '\n'
                    ) break
                }
                val firstLine = headerBuf.toString().substringBefore("\r\n")
                val (extra, body) = if (firstLine.contains("UpdateUser")) {
                    "Nv-Invalidate: users\r\n" to "updated-kt"
                } else {
                    "" to "user:alice-kt"
                }
                val bodyBytes = body.toByteArray(Charsets.UTF_8)
                val resp = "HTTP/1.1 200 OK\r\nContent-Type: application/cbor\r\n$extra" +
                    "Content-Length: ${bodyBytes.size}\r\nConnection: close\r\n\r\n"
                val out = conn.getOutputStream()
                out.write(resp.toByteArray(Charsets.US_ASCII))
                out.write(bodyBytes)
                out.flush()
            }
        }
    }.apply {
        isDaemon = true
        start()
    }

    override fun close() {
        running.set(false)
        try { socket.close() } catch (_: Throwable) {}
        thread.join(2_000)
    }
}

/** Collectors on `runBlocking`'s loop take turns with their caller: after a few turns each has subscribed and seen what was sent. */
private suspend fun letCollectorsRun() = repeat(8) { yield() }

class QueryClientTest {
    @Test
    fun queryClientWireCodecAsyncAndFlowRoundTrip() = runBlocking {
        val tx = LoopbackQueryWireTransport()
        QueryClient(tx).use { query ->
            val ev1 = CopyOnWriteArrayList<QuerySlotsChangedEvent>()
            val ev2 = CopyOnWriteArrayList<QuerySlotsChangedEvent>()
            val job1 = launch { query.slotsChanged.collect { ev1.add(it) } }
            val job2 = launch { query.slotsChanged.collect { ev2.add(it) } }
            letCollectorsRun()

            try {
                val cfg = QueryClientConfig(
                    baseUrl = "https://api.example.com",
                    rpcPrefix = "/rpc",
                    defaultStaleTimeMs = 60_000L,
                    defaultGcTimeMs = 300_000L,
                    bearerToken = "kt-tok",
                    allowLoopback = true,
                    timeoutMs = 5_000,
                )
                val opts = QueryOptions(60_000L, 300_000L, 0, true, true)
                query.createClient(cfg).use { h ->
                    assertEquals(1, query.liveClientCount())
                    val slot = query.subscribe(h, "app.v1.Users/Get", "id=1".toByteArray(), listOf("users"), opts)
                    val fetched = query.fetch(h, slot)
                    assertEquals(QueryEntryState.Fresh, fetched.state)
                    assertEquals("user:alice-wire", String(fetched.dataBytes!!, Charsets.UTF_8))

                    val actionOut = query.runAction(h, "app.v1.Users/UpdateUser", "patch".toByteArray())
                    assertEquals("updated-wire", String(actionOut, Charsets.UTF_8))
                    assertTrue(query.isStale(h, slot))
                    assertEquals("NV0Q", String(query.dehydrate(h).copyOfRange(0, 4), Charsets.US_ASCII))

                    letCollectorsRun()
                    assertTrue(ev1.isNotEmpty() && ev2.isNotEmpty())
                    val c1Before = ev1.size
                    job2.cancel()
                    letCollectorsRun()
                    val c2Frozen = ev2.size

                    for (i in 0 until 25) {
                        query.setQueryData(h, "app.v1.Users/Get", "id=1".toByteArray(), "v-$i".toByteArray())
                    }
                    letCollectorsRun()
                    assertTrue(ev1.size >= c1Before + 25)
                    assertEquals(c2Frozen, ev2.size)
                }
                assertEquals(0, query.liveClientCount())
            } finally {
                job1.cancel()
                job2.cancel()
            }
        }
    }

    @Test
    fun queryClientOverLiveJniNvTransportCallsRustEngine() = runBlocking {
        val repoRoot = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repoRoot?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_QUERY_LIB")
            ?: System.getenv("NV_QUERY_DYLIB")
            ?: repoRoot?.let { File(it, "target/debug/${dylibName("nativeview_query")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build query` to run live JniNvTransport test",
        )

        LoopbackRpcServer().use { server ->
            QueryModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)
            val handle = NativeRuntime.create(1, 390f, 844f, 2f)
            assertTrue(handle != 0L, "NativeRuntime.create failed")
            try {
                JniNvTransport(handle).use { tx ->
                    QueryClient(tx).use { query ->
                        val ev1 = CopyOnWriteArrayList<QuerySlotsChangedEvent>()
                        val job1 = launch { query.slotsChanged.collect { ev1.add(it) } }
                        letCollectorsRun()
                        try {
                            val cfg = QueryClientConfig(
                                baseUrl = server.baseUrl,
                                rpcPrefix = "/rpc",
                                defaultStaleTimeMs = 60_000L,
                                defaultGcTimeMs = 300_000L,
                                bearerToken = "kt-tok",
                                allowLoopback = true,
                                timeoutMs = 5_000,
                            )
                            val opts = QueryOptions(60_000L, 300_000L, 0, true, true)
                            query.createClient(cfg).use { h ->
                                val slot = query.subscribe(h, "app.v1.Users/Get", "id=1".toByteArray(), listOf("users"), opts)
                                val fetched = query.fetch(h, slot)
                                assertEquals(QueryEntryState.Fresh, fetched.state)
                                assertEquals("user:alice-kt", String(fetched.dataBytes!!, Charsets.UTF_8))
                                assertFalse(query.isStale(h, slot))

                                val act = query.runAction(h, "app.v1.Users/UpdateUser", "patch".toByteArray())
                                assertEquals("updated-kt", String(act, Charsets.UTF_8))
                                assertTrue(query.isStale(h, slot))
                                assertTrue(query.onFocus(h).contains(slot))
                                assertTrue(query.onReconnect(h).contains(slot))

                                val nv0q = query.dehydrate(h)
                                assertEquals("NV0Q", String(nv0q.copyOfRange(0, 4), Charsets.US_ASCII))
                            }
                            // The engine publishes from its own thread.
                            withTimeout(5_000) { while (ev1.isEmpty()) delay(5) }
                            assertEquals(0, query.liveClientCount())
                        } finally {
                            job1.cancel()
                        }
                    }
                }
            } finally {
                NativeRuntime.destroy(handle)
            }
        }
    }
}
