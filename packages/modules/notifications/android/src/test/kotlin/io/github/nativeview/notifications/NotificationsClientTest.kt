package io.github.nativeview.notifications

import android.Manifest
import android.app.Application
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NotificationChannelSpec
import io.github.nativeview.hybrid.NotificationEventKind
import io.github.nativeview.hybrid.NotificationEventRecord
import io.github.nativeview.hybrid.NotificationPermission
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.NotificationUrgency
import io.github.nativeview.hybrid.NotificationsClient
import io.github.nativeview.hybrid.NotificationsDirectConstants
import io.github.nativeview.hybrid.PushMessageRecord
import io.github.nativeview.hybrid.PushRegistration
import io.github.nativeview.hybrid.PushTransportKind
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import java.nio.charset.StandardCharsets
import java.util.concurrent.CopyOnWriteArrayList

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NotificationsClientTest {
    @After
    fun tearDown() {
        NvServiceRegistry.clear()
    }

    private class MockNotificationsTransport : NvTransport {
        private val listeners = CopyOnWriteArrayList<NvTransport.EventListener>()
        private val retained = LinkedHashMap<Int, ByteArray>()

        override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
            if (serviceId != NotificationsDirectConstants.SERVICE_ID) {
                throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "wrong service")
            }
            return when (methodId) {
                NotificationsDirectConstants.METHOD_CHECK_PERMISSION ->
                    byteArrayOf(NotificationPermission.Granted.rawValue.toByte())
                NotificationsDirectConstants.METHOD_CANCEL_ALL -> ByteArray(0)
                else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
            }
        }

        override fun invokeAsync(
            serviceId: Int,
            methodId: Int,
            request: ByteArray,
            onDone: NvTransport.Completion,
        ): NvTransport.CancelHandle {
            if (methodId == NotificationsDirectConstants.METHOD_REQUEST_PERMISSION) {
                onDone.onComplete(
                    WireCodec.ModStatus.OK.code,
                    byteArrayOf(NotificationPermission.Granted.rawValue.toByte()),
                )
            } else {
                onDone.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, null)
            }
            return NvTransport.CancelHandle {}
        }

        override fun subscribeEvents(
            serviceId: Int,
            listener: NvTransport.EventListener,
        ): NvTransport.EventSubscription {
            if (serviceId != NotificationsDirectConstants.SERVICE_ID) return NvTransport.EventSubscription {}
            listeners.add(listener)
            val snap = synchronized(retained) { retained.entries.map { it.key to it.value } }
            for ((eid, pay) in snap) {
                listener.onEvent(eid, 1, pay)
            }
            return NvTransport.EventSubscription { listeners.remove(listener) }
        }

        fun emit(eventId: Int, payload: ByteArray, retain: Boolean = false) {
            if (retain) synchronized(retained) { retained[eventId] = payload }
            val flags = if (retain) 1 else 0
            for (l in listeners) l.onEvent(eventId, flags, payload)
        }
    }

    @Test
    fun inProcessAndDefaultRegistryClientUsesAndroidNotificationsHost() {
        val ctx = ApplicationProvider.getApplicationContext<Application>()
        Shadows.shadowOf(ctx).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        val host = AndroidNotificationsHost(ctx)
        try {
            NvServiceRegistry.registerProvider(NotificationsDirectConstants.SERVICE_ID, host)
            val client = NotificationsClient()
            val caps = client.capabilities()
            assertTrue(caps.supportsChannels)

            client.upsertChannel(
                NotificationChannelSpec(
                    id = "client-test-ch",
                    name = "Client Test",
                    urgency = NotificationUrgency.Normal,
                ),
            )
            client.scheduleOrShow(
                NotificationRequest(
                    id = "kt-client-1",
                    title = "Client Hello",
                    body = "Posted via NotificationsClient",
                    channelId = "client-test-ch",
                ),
            )
            client.cancelNotification("kt-client-1")
            client.cancelAll()
            client.deleteChannel("client-test-ch")
        } finally {
            host.dispose()
        }
    }

    @Test
    fun mockTransportCoversAllSixEventsFanOutUnsubscribeRetainedMalformedAndStress() = runTest {
        val tx = MockNotificationsTransport()
        val client = NotificationsClient(tx)
        assertEquals(NotificationPermission.Granted, client.checkPermission())
        assertEquals(NotificationPermission.Granted, client.requestPermission())

        // Retained pushTokenChanged & livePushToStartToken emitted before subscribing.
        run {
            val w = WireCodec.Writer()
            PushRegistration(
                transport = PushTransportKind.Fcm,
                token = "fcm-retained-1",
            ).encodeWire(w)
            tx.emit(NotificationsDirectConstants.EVENT_PUSH_TOKEN_CHANGED, w.toByteArray(), retain = true)
            tx.emit(
                NotificationsDirectConstants.EVENT_LIVE_PUSH_TO_START_TOKEN,
                "pts-kt-hex".toByteArray(StandardCharsets.UTF_8),
                retain = true,
            )
        }
        assertEquals("fcm-retained-1", client.pushTokenChanged.first().registration.token)
        assertEquals("pts-kt-hex", client.livePushToStartToken.first().tokenHex)

        // Fan-out + unsubscribe on dismissed.
        val s1 = mutableListOf<String>()
        val s2 = mutableListOf<String>()
        val j1 = launch {
            client.dismissed.take(1).collect { s1.add(it.id) }
        }
        val j2 = launch {
            client.dismissed.take(2).collect { s2.add(it.id) }
        }
        testScheduler.runCurrent()
        tx.emit(NotificationsDirectConstants.EVENT_DISMISSED, "d-1".toByteArray(StandardCharsets.UTF_8))
        testScheduler.runCurrent()
        j1.join()
        tx.emit(NotificationsDirectConstants.EVENT_DISMISSED, "d-2".toByteArray(StandardCharsets.UTF_8))
        testScheduler.runCurrent()
        j2.join()
        assertEquals(listOf("d-1"), s1)
        assertEquals(listOf("d-1", "d-2"), s2)

        // Malformed payload resilience + clicked + pushReceived + livePushToken.
        val clickedDef = CompletableDeferred<String>()
        val pushDef = CompletableDeferred<String>()
        val liveDef = CompletableDeferred<String>()
        val jc = launch { clickedDef.complete(client.clicked.first().event.id) }
        val jp = launch { pushDef.complete(client.pushReceived.first().message.id) }
        val jl = launch {
            val ev = client.livePushToken.first()
            liveDef.complete("${ev.id}:${ev.tokenHex}")
        }
        testScheduler.runCurrent()

        tx.emit(NotificationsDirectConstants.EVENT_CLICKED, byteArrayOf(-1, -2, -3))
        run {
            val w = WireCodec.Writer()
            NotificationEventRecord(
                kind = NotificationEventKind.Clicked,
                id = "click-ok",
                foreground = true,
            ).encodeWire(w)
            tx.emit(NotificationsDirectConstants.EVENT_CLICKED, w.toByteArray())
        }
        run {
            val w = WireCodec.Writer()
            PushMessageRecord(id = "push-9", title = "Hi", receivedUnixMs = 1L).encodeWire(w)
            tx.emit(NotificationsDirectConstants.EVENT_PUSH_RECEIVED, w.toByteArray())
        }
        run {
            val w = WireCodec.Writer()
            w.putStr("dl-7")
            w.putStr("beef")
            tx.emit(NotificationsDirectConstants.EVENT_LIVE_PUSH_TOKEN, w.toByteArray())
        }
        testScheduler.runCurrent()
        jc.join(); jp.join(); jl.join()
        assertEquals("click-ok", clickedDef.await())
        assertEquals("push-9", pushDef.await())
        assertEquals("dl-7:beef", liveDef.await())

        // Stress: 200 rapid dismissed events in FIFO order, draining in batches within callbackFlow's buffer.
        val stress = CompletableDeferred<List<String>>()
        val js = launch {
            stress.complete(client.dismissed.take(200).toList().map { it.id })
        }
        testScheduler.runCurrent()
        for (i in 0 until 200) {
            tx.emit(NotificationsDirectConstants.EVENT_DISMISSED, "s-$i".toByteArray(StandardCharsets.UTF_8))
            if ((i + 1) % 32 == 0) testScheduler.runCurrent()
        }
        testScheduler.runCurrent()
        js.join()
        val list = stress.await()
        assertEquals(200, list.size)
        assertEquals("s-0", list.first())
        assertEquals("s-199", list.last())
    }
}
