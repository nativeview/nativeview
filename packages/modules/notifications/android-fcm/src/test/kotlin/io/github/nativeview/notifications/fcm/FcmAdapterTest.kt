package io.github.nativeview.notifications.fcm

import android.Manifest
import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.os.Build
import android.os.Bundle
import androidx.test.core.app.ApplicationProvider
import com.google.firebase.messaging.RemoteMessage
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.PushRegisterConfig
import io.github.nativeview.hybrid.PushRegistration
import io.github.nativeview.hybrid.PushTransportKind
import io.github.nativeview.notifications.AndroidNotificationsHost
import io.github.nativeview.notifications.NativeNotificationsHost
import io.github.nativeview.notifications.NotificationChannels
import io.github.nativeview.notifications.NotificationEvents
import io.github.nativeview.notifications.NotificationLivePush
import io.github.nativeview.notifications.PushTokenProvider
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class FcmAdapterTest {
    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val direct = Executor { it.run() }

    private class FakeSource(var token: String?, var status: Int = NativeNotificationsHost.STATUS_OK) :
        FcmPushTokenProvider.TokenSource {
        var deletes = 0
        override fun getToken(callback: PushTokenProvider.Callback) = callback.onComplete(status, token)
        override fun deleteToken(callback: PushTokenProvider.Callback) {
            deletes++
            callback.onComplete(status, null)
        }
    }

    private fun reset() {
        NativeNotificationsHost.setPushTokenProvider(null)
        NativeNotificationsHost.clearPendingEvents()
        app.getSharedPreferences("nv_notifications_push", Context.MODE_PRIVATE).edit().clear().commit()
    }

    @Before
    fun setUp() {
        reset()
        Shadows.shadowOf(app).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
    }

    @After
    fun tearDown() = reset()

    @Test
    fun providerRegistersAndUnregistersThroughTheCoreHost() {
        val source = FakeSource("fcm-token-1")
        NativeNotificationsHost.setPushTokenProvider(FcmPushTokenProvider(source))
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        assertEquals(PushTransportKind.Fcm, host.capabilities(0L).pushTransport)

        var reg: PushRegistration? = null
        host.registerPush(0L, 1L, PushRegisterConfig()) { _, r -> reg = r }
        assertEquals(PushRegistration(transport = PushTransportKind.Fcm, token = "fcm-token-1"), reg)

        var status = 1
        host.unregisterPush(0L, 2L) { status = it }
        assertEquals(WireCodec.ModStatus.OK.code, status)
        assertEquals(1, source.deletes)
        assertNull(host.currentPushRegistration(0L))

        source.status = NativeNotificationsHost.STATUS_IO_ERROR
        host.registerPush(0L, 3L, PushRegisterConfig()) { st, _ -> status = st }
        assertEquals(WireCodec.ModStatus.IO_ERROR.code, status)
        host.dispose()
    }

    @Test
    fun withoutFirebaseConfigurationRegistrationReportsUnsupported() {
        val installed = FcmPushTokenProvider.install()
        assertSame(installed, NativeNotificationsHost.getPushTokenProvider())
        var status = 0
        installed.registerToken { st, token ->
            status = st
            assertNull(token)
        }
        assertEquals(NativeNotificationsHost.STATUS_UNSUPPORTED, status)
    }

    @Test
    fun serviceForwardsTokenRotationAndMessages() {
        val service = Robolectric.buildService(NvFirebaseMessagingService::class.java).create().get()
        val host = NativeNotificationsHost(app)
        val tokens = ArrayList<String?>()
        host.setListener(object : NotificationEvents.Listener {
            override fun onNotificationEvent(record: NotificationEvents.Record) {}
            override fun onPushTokenChanged(transport: Int, token: String?) {
                assertEquals(FcmPushTokenProvider.TRANSPORT_FCM, transport)
                tokens.add(token)
            }
        })

        service.onNewToken("rotated-1")
        service.onNewToken("rotated-2")
        assertEquals(listOf("rotated-1", "rotated-2"), tokens)
        val current = host.currentPushRegistration()!!
        assertEquals("rotated-2", current.token)
        assertEquals(FcmPushTokenProvider.TRANSPORT_FCM, current.transport)

        // Data-only message: silent, queued, never shown.
        service.onMessageReceived(
            RemoteMessage.Builder("sender@fcm.googleapis.com")
                .setMessageId("data-1")
                .addData("url", "myapp://sync")
                .addData("kind", "sync")
                .build(),
        )
        val nm = app.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        assertTrue(nm.activeNotifications.isEmpty())

        // Notification payload (foreground delivery): shown through the core host.
        service.onMessageReceived(
            RemoteMessage(
                Bundle().apply {
                    putString("google.message_id", "visible-1")
                    putString("gcm.n.e", "1")
                    putString("gcm.n.title", "Order shipped")
                    putString("gcm.n.body", "Arrives Friday")
                    putString("gcm.n.link", "myapp://orders/7")
                    putString("order", "7")
                },
            ),
        )

        val messages = host.pollPushMessages()
        assertEquals(2, messages.size)
        val silent = messages[0]
        assertEquals("data-1", silent.id)
        assertTrue(silent.silent)
        assertEquals("myapp://sync", silent.url)
        assertEquals(setOf("url", "kind"), silent.data.map { it.key }.toSet())
        val visible = messages[1]
        assertEquals("visible-1", visible.id)
        assertFalse(visible.silent)
        assertEquals("Order shipped", visible.title)
        assertEquals("Arrives Friday", visible.body)
        assertEquals("myapp://orders/7", visible.url)
        assertEquals(listOf("order" to "7"), visible.data.map { it.key to it.value })

        val shown = Shadows.shadowOf(nm).getNotification("visible-1", "visible-1".hashCode() and 0x7FFFFFFF)
        assertEquals("Order shipped", shown.extras.getCharSequence(Notification.EXTRA_TITLE).toString())
        assertEquals(listOf("visible-1"), host.listDelivered())
        host.dispose()
    }

    @Test
    fun invalidUrlDataFallsBackToTheNotificationLink() {
        val host = NativeNotificationsHost(app)
        for ((i, bad) in listOf("", " javascript:alert(1)", "javascript:x").withIndex()) {
            NvFirebaseMessagingService.forward(
                app,
                RemoteMessage(
                    Bundle().apply {
                        putString("google.message_id", "m$i")
                        putString("gcm.n.e", "1")
                        putString("gcm.n.title", "Hi")
                        putString("gcm.n.link", "myapp://safe/$i")
                        putString("url", bad)
                    },
                ),
                1L,
            )
        }
        assertEquals(listOf("myapp://safe/0", "myapp://safe/1", "myapp://safe/2"), host.pollPushMessages().map { it.url })
    }

    @Test
    fun liveDataPushUpdatesNotificationDirectlyThroughFcmService() {
        val service = Robolectric.buildService(NvFirebaseMessagingService::class.java).create().get()
        val host = NativeNotificationsHost(app)

        service.onMessageReceived(
            RemoteMessage.Builder("sender@fcm.googleapis.com")
                .setMessageId("live-fcm-1")
                .addData(NotificationLivePush.KEY_OP, "start")
                .addData(NotificationLivePush.KEY_ID, "trip-7")
                .addData(NotificationLivePush.KEY_REV, "1")
                .addData(NotificationLivePush.KEY_TITLE, "Driver en route")
                .addData(NotificationLivePush.KEY_BODY, "ETA 3 min")
                .addData(NotificationLivePush.KEY_PROGRESS, "0.5")
                .build(),
        )

        val nm = app.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        val posted = Shadows.shadowOf(nm).getNotification("trip-7", "trip-7".hashCode() and 0x7FFFFFFF)
        assertEquals(NotificationChannels.CHANNEL_LIVE, posted.channelId)
        assertEquals("Driver en route", posted.extras.getCharSequence(Notification.EXTRA_TITLE).toString())
        assertTrue((posted.flags and Notification.FLAG_ONGOING_EVENT) != 0)
        assertTrue("live push does not enqueue generic push messages", host.pollPushMessages().isEmpty())
        host.cancel("trip-7")
        host.dispose()
    }
}
