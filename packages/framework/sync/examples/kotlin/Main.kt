package io.github.nativeview.sync.example

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.Utf8
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.SyncClient
import io.github.nativeview.hybrid.SyncDirectConstants
import io.github.nativeview.hybrid.SyncOpId
import io.github.nativeview.hybrid.SyncValue

/**
 * Minimal local wire [NvTransport] for standalone desktop JVM execution.
 * In Android apps, call `SyncModule.load()` and pass `JniNvTransport(runtimeHandle)`.
 */
private class LocalSyncTransport : NvTransport {
    private var nextRoom = 0L
    private var seq = 0L
    private val values = LinkedHashMap<String, SyncValue>()
    private val counters = LinkedHashMap<String, Long>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != SyncDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val r = WireCodec.Reader(request)
        val w = WireCodec.Writer()
        return when (methodId) {
            SyncDirectConstants.METHOD_CREATE_ROOM -> {
                if (request.isEmpty() || !Utf8.isValid(request, 0, request.size)) {
                    throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "expected a nonempty UTF-8 room name")
                }
                w.putU64(++nextRoom)
                w.toByteArray()
            }
            SyncDirectConstants.METHOD_DESTROY_ROOM -> {
                r.readU64()
                ByteArray(0)
            }
            SyncDirectConstants.METHOD_SET_LWW -> {
                r.readU64()
                val key = r.readStr()
                val value = SyncValue.decodeWire(r)
                r.readU64()
                values[key] = value
                SyncOpId(1L, ++seq).encodeWire(w)
                w.toByteArray()
            }
            SyncDirectConstants.METHOD_GET_LWW -> {
                r.readU64()
                val key = r.readStr()
                val v = values[key]
                if (v == null) {
                    w.putU8(0)
                } else {
                    w.putU8(1)
                    v.encodeWire(w)
                }
                w.toByteArray()
            }
            SyncDirectConstants.METHOD_COUNTER_INCREMENT -> {
                r.readU64()
                val key = r.readStr()
                val delta = r.readU64()
                counters[key] = (counters[key] ?: 0L) + delta
                SyncOpId(1L, ++seq).encodeWire(w)
                w.toByteArray()
            }
            SyncDirectConstants.METHOD_COUNTER_VALUE -> {
                r.readU64()
                val key = r.readStr()
                w.putI64(counters[key] ?: 0L)
                w.toByteArray()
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
    val transport = LocalSyncTransport()
    NvServiceRegistry.setDefaultTransport(transport)
    try {
        // #region quickstart
        val (title, votes) = SyncClient().use { sync ->
            sync.createRoom("design-review").use { room ->
                sync.setLww(room, "doc.title", SyncValue.Text("Launch Plan"), 1_000L)
                sync.counterIncrement(room, "votes", 3L)
                sync.getLww(room, "doc.title") to sync.counterValue(room, "votes")
            }
        }
        // #endregion quickstart

        val invalid = runCatching {
            transport.invokeSync(SyncDirectConstants.SERVICE_ID, SyncDirectConstants.METHOD_CREATE_ROOM, byteArrayOf(-1))
        }.exceptionOrNull()
        check(invalid is DirectException && invalid.status() == WireCodec.ModStatus.INVALID_ARG) {
            "Expected INVALID_ARG for malformed UTF-8, got ${(invalid as? DirectException)?.status()}"
        }
        check(title == SyncValue.Text("Launch Plan"))
        check(votes == 3L)
        println("Kotlin SyncClient example passed")
    } finally {
        NvServiceRegistry.clear()
    }
}
