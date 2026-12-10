package io.github.nativeview.notifications.fcm

import android.Manifest
import android.app.Activity
import android.app.ActivityManager
import android.app.Application
import android.app.NotificationManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.hybrid.NotificationDataEntry
import io.github.nativeview.hybrid.NotificationEventKind
import io.github.nativeview.hybrid.NotificationEventRecord
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.notifications.AndroidNotificationsHost
import io.github.nativeview.notifications.NativeNotificationsHost
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import java.util.concurrent.Executor

/** Taps on notifications Firebase displayed itself while the app was in the background. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class FcmLaunchTest {
    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val direct = Executor { it.run() }
    private val nm: NotificationManager get() = app.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

    private fun reset() {
        NativeNotificationsHost.setPushTokenProvider(null)
        NativeNotificationsHost.clearPendingEvents()
        for (name in listOf("nv_notifications_push", "nv_notifications_launch")) {
            app.getSharedPreferences(name, Context.MODE_PRIVATE).edit().clear().commit()
        }
    }

    @Before
    fun setUp() {
        reset()
        Shadows.shadowOf(app).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        val component = ComponentName(app.packageName, Activity::class.java.name)
        val pm = Shadows.shadowOf(app.packageManager)
        pm.addActivityIfNotPresent(component)
        pm.addIntentFilterForActivity(
            component,
            IntentFilter(Intent.ACTION_MAIN).apply { addCategory(Intent.CATEGORY_LAUNCHER) },
        )
    }

    @After
    fun tearDown() = reset()

    /** The FCM wire payload of a `notification` message as delivered to the messaging service. */
    private fun payload(messageId: String, vararg data: Pair<String, String>) = Bundle().apply {
        putString("google.message_id", messageId)
        putString("google.sent_time", "1765400000000")
        putString("google.ttl", "2419200")
        putString("google.original_priority", "high")
        putString("google.delivered_priority", "high")
        putString("google.c.sender.id", "1234567890")
        putString("from", "1234567890")
        putString("collapse_key", app.packageName)
        putString("gcm.n.e", "1")
        putString("gcm.n.title", "Order shipped")
        putString("gcm.n.body", "Arrives Friday")
        for ((k, v) in data) putString(k, v)
    }

    private fun receive(extras: Bundle) =
        Intent("com.google.android.c2dm.intent.RECEIVE").setPackage(app.packageName).putExtras(extras)

    /**
     * The launch intent Firebase attaches to a notification it displays: the payload without the
     * `gcm.n.*` display keys, plus analytics extras.
     */
    private fun fcmTap(extras: Bundle, link: String? = null): Intent {
        val tap = if (link != null) {
            Intent(Intent.ACTION_VIEW, Uri.parse(link)).setPackage(app.packageName)
        } else {
            app.packageManager.getLaunchIntentForPackage(app.packageName)!!
        }
        val copy = Bundle(extras)
        for (key in extras.keySet().filter { it.startsWith("gcm.n.") }) copy.remove(key)
        copy.putBundle("gcm.n.analytics_data", Bundle().apply { putString("google.c.a.e", "1") })
        return tap.addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP).putExtras(copy)
    }

    /** Delivers [extras] through the messaging service so its message id is remembered. */
    private fun deliver(extras: Bundle) {
        FcmMessages.rememberDelivered(app, receive(extras))
    }

    @Test
    fun backgroundTapReportsARemoteForegroundClick() {
        FcmPushTokenProvider.install()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val extras = payload("0:1765%abc", "nv_id" to "order-7", "url" to "myapp://orders/7", "order" to "7")
        deliver(extras)

        val tap = fcmTap(extras)
        assertTrue(host.handleLaunchIntent(tap))
        assertFalse("marker stripped", tap.hasExtra("google.message_id"))
        assertEquals(
            NotificationEventRecord(
                kind = NotificationEventKind.Clicked,
                id = "order-7",
                url = "myapp://orders/7",
                data = listOf(
                    NotificationDataEntry(key = "nv_id", value = "order-7"),
                    NotificationDataEntry(key = "order", value = "7"),
                    NotificationDataEntry(key = "url", value = "myapp://orders/7"),
                ),
                isRemote = true,
                foreground = true,
            ),
            host.pollEvents(0L).single().let { it.copy(data = it.data.sortedBy { e -> e.key }) },
        )
        host.dispose()
    }

    @Test
    fun transportKeysNeverBecomeData() {
        FcmPushTokenProvider.install()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val extras = payload(
            "0:2%def",
            "google.c.a.c_id" to "campaign",
            "gcm.notification.title" to "legacy",
            "gcm.custom" to "x",
            "message_type" to "gcm",
            "thread" to "ada",
        )
        deliver(extras)
        assertTrue(host.handleLaunchIntent(fcmTap(extras)))
        val rec = host.pollEvents(0L).single()
        assertEquals("message id is the default notification id", "0:2%def", rec.id)
        assertEquals(listOf(NotificationDataEntry(key = "thread", value = "ada")), rec.data)
        assertNull(rec.url)
        host.dispose()
    }

    @Test
    fun forbiddenUrlsAreRejectedAndTheLinkIsTheFallback() {
        FcmPushTokenProvider.install()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val cases = listOf(
            payload("m-1", "url" to "javascript:alert(1)") to null,
            payload("m-2", "url" to " myapp://padded") to null,
            payload("m-3", "url" to "javascript:alert(1)") to "myapp://orders/3",
            payload("m-4", "url" to "myapp://data-wins") to "myapp://orders/4",
            payload("m-5") to "javascript:alert(1)",
        )
        for ((extras, link) in cases) {
            deliver(extras)
            assertTrue(host.handleLaunchIntent(fcmTap(extras, link)))
        }
        assertEquals(
            listOf(null, null, "myapp://orders/3", "myapp://data-wins", null),
            host.pollEvents(0L).map { it.url },
        )
        host.dispose()
    }

    @Test
    fun eachTapIsReportedOnceAcrossRereadsRecreationAndRecents() {
        FcmPushTokenProvider.install()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val extras = payload("0:3%ghi")
        deliver(extras)
        val original = fcmTap(extras)
        val recreated = Intent(original)
        val fromRecents = Intent(original).addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)

        assertFalse(host.handleLaunchIntent(fromRecents))
        assertTrue(host.handleLaunchIntent(original))
        assertFalse("onCreate + onNewIntent reading the same tap", host.handleLaunchIntent(original))
        assertFalse("Activity recreation re-delivers the original intent", host.handleLaunchIntent(recreated))
        val restarted = AndroidNotificationsHost(app, mainExecutor = direct)
        assertFalse("process restart", restarted.handleLaunchIntent(fcmTap(extras)))
        assertEquals(1, host.pollEvents(0L).size)
        restarted.dispose()
        host.dispose()
    }

    @Test
    fun withoutInstallTapsAreIgnored() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val extras = payload("0:4%jkl", "url" to "myapp://x")
        deliver(extras)
        assertFalse(host.handleLaunchIntent(fcmTap(extras)))
        NativeNotificationsHost.setPushTokenProvider(FcmPushTokenProvider())
        NativeNotificationsHost.setPushTokenProvider(null)
        assertFalse("uninstalled", host.handleLaunchIntent(fcmTap(extras)))
        assertTrue(host.pollEvents(0L).isEmpty())
        host.dispose()
    }

    @Test
    fun forgedIntentsFromOtherAppsAreRejected() {
        FcmPushTokenProvider.install()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        // Never delivered by FCM: a guessed or made-up message id.
        assertFalse(host.handleLaunchIntent(fcmTap(payload("0:5%forged", "url" to "myapp://evil"))))
        // Data-only messages are never displayed by Firebase, so they cannot be "tapped".
        val silent = Bundle().apply {
            putString("google.message_id", "0:6%silent")
            putString("url", "myapp://evil")
        }
        deliver(silent)
        assertFalse(host.handleLaunchIntent(fcmTap(silent)))
        // Wrong types and blank ids.
        assertFalse(host.handleLaunchIntent(Intent(Intent.ACTION_MAIN).putExtra("google.message_id", 7L)))
        assertFalse(host.handleLaunchIntent(Intent(Intent.ACTION_MAIN).putExtra("google.message_id", " ")))
        assertFalse(host.handleLaunchIntent(Intent(Intent.ACTION_MAIN)))
        assertTrue(host.pollEvents(0L).isEmpty())
        host.dispose()
    }

    @Test
    fun tapsNeverCancelLocalNotifications() {
        FcmPushTokenProvider.install()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        host.scheduleOrShow(0L, NotificationRequest(id = "chat-1", title = "Ada", body = "Hi"))
        val extras = payload("0:7%mno", "nv_id" to "chat-1")
        deliver(extras)
        assertTrue(host.handleLaunchIntent(fcmTap(extras).putExtra("nv_action_index", 0)))
        assertEquals("chat-1", host.pollEvents(0L).single().id)
        assertEquals(listOf("chat-1"), host.listDelivered(0L))
        host.dispose()
    }

    @Test
    fun foregroundAndBackgroundDeliveriesShareTheNotificationId() {
        val host = NativeNotificationsHost(app)
        NvFirebaseMessagingService.forward(
            app,
            com.google.firebase.messaging.RemoteMessage(payload("0:8%pqr", "nv_id" to "order-9")),
            1L,
        )
        assertEquals("order-9", host.pollPushMessages().single().id)
        assertNotNull(Shadows.shadowOf(nm).getNotification("order-9", "order-9".hashCode() and 0x7FFFFFFF))
        host.dispose()
    }

    @Test
    fun messagingServiceRemembersDisplayedMessagesEndToEnd() {
        FcmPushTokenProvider.install()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val service = Robolectric.buildService(NvFirebaseMessagingService::class.java).create().get()
        val extras = payload("0:9%stu", "url" to "myapp://orders/9")
        // App in the background: Firebase displays the notification itself.
        Shadows.shadowOf(app.getSystemService(ActivityManager::class.java)).setProcesses(
            listOf(
                ActivityManager.RunningAppProcessInfo().apply {
                    processName = app.packageName
                    pid = android.os.Process.myPid()
                    importance = ActivityManager.RunningAppProcessInfo.IMPORTANCE_CACHED
                },
            ),
        )
        service.handleIntent(receive(extras))
        assertTrue("onMessageReceived is not called", host.pollPushMessages(0L).isEmpty())

        // Firebase displayed the notification itself (the app is in the background); tap it.
        val shown = Shadows.shadowOf(nm).allNotifications.single()
        val tap = Intent(Shadows.shadowOf(shown.contentIntent).savedIntent)
        assertEquals("0:9%stu", tap.getStringExtra("google.message_id"))
        assertTrue(host.handleLaunchIntent(tap))
        val rec = host.pollEvents(0L).single()
        assertEquals("0:9%stu", rec.id)
        assertEquals("myapp://orders/9", rec.url)
        assertTrue(rec.isRemote && rec.foreground)
        assertFalse(host.handleLaunchIntent(Intent(Shadows.shadowOf(shown.contentIntent).savedIntent)))
        host.dispose()
    }
}
