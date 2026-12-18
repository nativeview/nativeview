package io.github.nativeview.modules.widgets

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ActiveLiveActivityInfo
import io.github.nativeview.hybrid.ActiveWidgetInfo
import io.github.nativeview.hybrid.LiveActivityCapabilities
import io.github.nativeview.hybrid.LiveActivityDismissalPolicy
import io.github.nativeview.hybrid.LiveActivityEndRequest
import io.github.nativeview.hybrid.LiveActivityStartRequest
import io.github.nativeview.hybrid.LiveActivityUpdateRequest
import io.github.nativeview.hybrid.WidgetsHostClient
import io.github.nativeview.hybrid.WidgetsHostDirectConstants
import io.github.nativeview.hybrid.WidgetsHostLiveActivityActionEvent
import io.github.nativeview.hybrid.WidgetsHostLiveActivityPushTokenEvent
import io.github.nativeview.hybrid.WidgetsHostProvider
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger

private class MemoryWidgetsHostProvider : WidgetsHostProvider {
    val reloads = mutableListOf<String?>()
    val activities = linkedMapOf<String, ActiveLiveActivityInfo>()
    private var nextId = 1

    override fun reloadTimelines(surfaceToken: Long, kind: String?) {
        reloads.add(kind)
    }

    override fun activeWidgets(surfaceToken: Long): List<ActiveWidgetInfo> = listOf(
        ActiveWidgetInfo(kind = "todos", family = 1, instanceId = "todos:0", configId = "work")
    )

    override fun sharedContainerDir(surfaceToken: Long): String = "/tmp/nv-widgets-shared"

    override fun startLiveActivity(surfaceToken: Long, req: LiveActivityStartRequest): String {
        if (req.kind.isEmpty()) throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "empty")
        val id = "act-${nextId++}"
        activities[id] = ActiveLiveActivityInfo(id, req.kind, req.rev, true)
        return id
    }

    override fun updateLiveActivity(surfaceToken: Long, req: LiveActivityUpdateRequest) {
        val cur = activities[req.activityId]
            ?: throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "unknown")
        activities[req.activityId] = cur.copy(rev = req.rev)
    }

    override fun endLiveActivity(surfaceToken: Long, req: LiveActivityEndRequest) {
        if (activities.remove(req.activityId) == null) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "unknown")
        }
    }

    override fun liveActivityCapabilities(surfaceToken: Long) = LiveActivityCapabilities(
        supported = true,
        enabled = true,
        promotedEnabled = true,
        supportsProgressStyle = true,
        supportsRemotePush = true,
        reserved0 = 0,
        reserved1 = 0,
        reserved2 = 0,
    )

    override fun activeLiveActivities(surfaceToken: Long): List<ActiveLiveActivityInfo> =
        activities.values.toList()
}

private class WireWidgetsTransport : NvTransport {
    val backend = MemoryWidgetsHostProvider()
    private val listeners = CopyOnWriteArrayList<NvTransport.EventListener>()
    val unsubCount = AtomicInteger(0)

    val subscriberCount: Int get() = listeners.size

    fun emit(eventId: Int, payload: ByteArray) {
        for (fn in listeners) fn.onEvent(eventId, 0, payload)
    }

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val w = WireCodec.Writer()
        return when (methodId) {
            WidgetsHostDirectConstants.METHOD_RELOAD_TIMELINES -> {
                backend.reloadTimelines(0L, WireCodec.decodeOptRawStr(request))
                ByteArray(0)
            }
            WidgetsHostDirectConstants.METHOD_SHARED_CONTAINER_DIR ->
                WireCodec.utf8BytesStrict(backend.sharedContainerDir(0L))
            WidgetsHostDirectConstants.METHOD_LIVE_ACTIVITY_CAPABILITIES -> {
                backend.liveActivityCapabilities(0L).encodeWire(w)
                w.toByteArray()
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unsupported")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        onComplete.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, null)
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription {
        listeners.add(listener)
        return NvTransport.EventSubscription {
            if (listeners.remove(listener)) unsubCount.incrementAndGet()
        }
    }
}

class WidgetsHostClientTest {
    @AfterEach
    fun tearDown() {
        NvServiceRegistry.clear()
    }

    @Test
    fun inProcessAndDefaultRegistry() {
        NvServiceRegistry.clear()
        val provider = MemoryWidgetsHostProvider()
        NvServiceRegistry.registerProvider(WidgetsHostDirectConstants.SERVICE_ID, provider)

        val client = WidgetsHostClient()
        client.reloadTimelines("todos")
        client.reloadTimelines(null)
        assertEquals(listOf("todos", null), provider.reloads)
        assertEquals("todos", client.activeWidgets().single().kind)
        assertEquals("/tmp/nv-widgets-shared", client.sharedContainerDir())
        assertTrue(client.liveActivityCapabilities().supported)

        val aid = client.startLiveActivity(
            LiveActivityStartRequest("celestial", "main", 1L, byteArrayOf(1, 2, 3), null, 90.0, null)
        )
        assertEquals("act-1", aid)
        client.updateLiveActivity(
            LiveActivityUpdateRequest(aid, 2L, byteArrayOf(4, 5), null, 95.0, null)
        )
        assertEquals(2L, client.activeLiveActivities().single().rev)
        client.endLiveActivity(
            LiveActivityEndRequest(aid, 3L, byteArrayOf(6), LiveActivityDismissalPolicy.Immediate, null, null)
        )
        assertTrue(client.activeLiveActivities().isEmpty())
    }

    @Test
    fun wireTransportEventsFanOutUnsubscribeAndMalformed() = runBlocking {
        val tx = WireWidgetsTransport()
        val client = WidgetsHostClient(tx)

        client.reloadTimelines("focus")
        assertEquals("/tmp/nv-widgets-shared", client.sharedContainerDir())
        assertTrue(client.liveActivityCapabilities().supported)

        val changedA = async { client.widgetsChanged.take(2).toList() }
        val changedB = async { client.widgetsChanged.take(1).toList() }
        val pushTok = async { client.liveActivityPushToken.first() }
        val ptsTok = async { client.liveActivityPushToStartToken.first() }
        val action = async { client.liveActivityAction.first() }

        var spins = 0
        while (tx.subscriberCount < 5 && spins < 50) {
            yield()
            spins++
        }
        assertEquals(5, tx.subscriberCount)

        // Malformed payloads are ignored cleanly.
        tx.emit(WidgetsHostDirectConstants.EVENT_WIDGETS_CHANGED, byteArrayOf(0x01))
        tx.emit(WidgetsHostDirectConstants.EVENT_LIVE_ACTIVITY_ACTION, byteArrayOf(0xFF.toByte()))

        tx.emit(WidgetsHostDirectConstants.EVENT_WIDGETS_CHANGED, ByteArray(0))
        val wTok = WireCodec.Writer().also {
            WidgetsHostLiveActivityPushTokenEvent("act-1", "deadbeef").encodeWire(it)
        }
        tx.emit(WidgetsHostDirectConstants.EVENT_LIVE_ACTIVITY_PUSH_TOKEN, wTok.toByteArray())
        tx.emit(
            WidgetsHostDirectConstants.EVENT_LIVE_ACTIVITY_PUSH_TO_START_TOKEN,
            WireCodec.utf8BytesStrict("cafebabe"),
        )
        val wAct = WireCodec.Writer().also {
            WidgetsHostLiveActivityActionEvent("act-1", "toggle", "nv://toggle").encodeWire(it)
        }
        tx.emit(WidgetsHostDirectConstants.EVENT_LIVE_ACTIVITY_ACTION, wAct.toByteArray())

        assertEquals(1, changedB.await().size)
        tx.emit(WidgetsHostDirectConstants.EVENT_WIDGETS_CHANGED, ByteArray(0))

        assertEquals(2, changedA.await().size)
        assertEquals("deadbeef", pushTok.await().tokenHex)
        assertEquals("cafebabe", ptsTok.await().tokenHex)
        assertEquals("toggle", action.await().actionId)
        assertEquals(0, tx.subscriberCount)
        assertEquals(5, tx.unsubCount.get())
    }
}
