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
import android.os.Build
import android.os.Bundle
import androidx.test.core.app.ApplicationProvider
import com.google.firebase.messaging.RemoteMessage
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

/**
 * Taps on notifications Firebase displayed itself while the app was in the background. Tap intents
 * come from Firebase's own notification display (`FirebaseMessagingService.handleIntent` with the
 * app process in the background), not from a hand-built imitation.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class FcmLaunchTest {
    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val direct = Executor { it.run() }
    private val nm: NotificationManager get() = app.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    private val service by lazy { Robolectric.buildService(NvFirebaseMessagingService::class.java).create().get() }

    private fun reset() {
        NativeNotificationsHost.setPushTokenProvider(null)
        NativeNotificationsHost.clearPendingEvents()
        for (name in listOf("nv_notifications_push", "nv_notifications_launch")) {
            app.getSharedPreferences(name, Context.MODE_PRIVATE).edit().clear().commit()
        }
    }

    private fun setAppImportance(importance: Int) {
        Shadows.shadowOf(app.getSystemService(ActivityManager::class.java)).setProcesses(
            listOf(
                ActivityManager.RunningAppProcessInfo().apply {
                    processName = app.packageName
                    pid = android.os.Process.myPid()
                    this.importance = importance
                },
            ),
        )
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
        setAppImportance(ActivityManager.RunningAppProcessInfo.IMPORTANCE_CACHED)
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

    private fun receive(extras: Bundle, action: String = "com.google.android.c2dm.intent.RECEIVE") =
        Intent(action).setPackage(app.packageName).putExtras(extras)

    /** Delivers [extras] through the messaging service; returns the tap intent Firebase posted. */
    private fun display(extras: Bundle): Intent {
        val before = Shadows.shadowOf(nm).allNotifications.toSet()
        service.handleIntent(receive(extras))
        val shown = Shadows.shadowOf(nm).allNotifications.single { it !in before }
        return Intent(Shadows.shadowOf(shown.contentIntent).savedIntent)
    }

    /** A hand-built FCM-style tap intent, as another app could send to the exported Activity. */
    private fun forgedTap(extras: Bundle): Intent {
        val copy = Bundle(extras)
        for (key in extras.keySet().filter { it.startsWith("gcm.n.") }) copy.remove(key)
        return app.packageManager.getLaunchIntentForPackage(app.packageName)!!.putExtras(copy)
    }

    private fun NotificationEventRecord.sorted() = copy(data = data.sortedBy { it.key })

    @Test
    fun backgroundTapReportsARemoteForegroundClick() {
        FcmPushTokenProvider.install()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val tap = display(payload("0:1765%abc", "nv_id" to "order-7", "url" to "myapp://orders/7", "order" to "7"))
        assertTrue("onMessageReceived is not called", host.pollPushMessages(0L).isEmpty())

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
            host.pollEvents(0L).single().sorted(),
        )
        host.dispose()
    }

    @Test
    fun transportKeysNeverBecomeData() {
        FcmPushTokenProvider.install()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val tap = display(
            payload(
                "0:2%def",
                "google.c.a.c_id" to "campaign",
                "google.c.a.e" to "0",
                "gcm.custom" to "x",
                "message_type" to "gcm",
                "thread" to "ada",
            ),
        )
        assertTrue(host.handleLaunchIntent(tap))
        val rec = host.pollEvents(0L).single()
        assertEquals("message id is the default notification id", "0:2%def", rec.id)
        assertEquals(listOf(NotificationDataEntry(key = "thread", value = "ada")), rec.data)
        assertNull(rec.url)
        host.dispose()
    }

    @Test
    fun deepLinksFollowTheUrlKeyThenTheNotificationLink() {
        FcmPushTokenProvider.install()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val cases = listOf(
            payload("u-1", "url" to "javascript:alert(1)") to null,
            payload("u-2", "url" to " myapp://padded") to null,
            payload("u-3", "url" to "javascript:alert(1)", "gcm.n.link" to "myapp://orders/3") to "myapp://orders/3",
            payload("u-4", "url" to "myapp://data-wins", "gcm.n.link" to "myapp://orders/4") to "myapp://data-wins",
            payload("u-5", "gcm.n.link" to "javascript:alert(1)") to null,
            payload("u-6", "gcm.n.link" to "myapp://web", "gcm.n.link_android" to "myapp://android") to "myapp://android",
            // A click action replaces the link: Firebase's tap intent then carries no data URI.
            payload("u-7", "gcm.n.link" to "myapp://orders/7", "gcm.n.click_action" to "${app.packageName}.OPEN") to null,
            payload("u-8", "url" to "myapp://orders/8", "gcm.n.click_action" to "${app.packageName}.OPEN") to "myapp://orders/8",
        )
        for ((extras, expected) in cases) {
            val id = extras.getString("google.message_id")
            assertTrue(id, host.handleLaunchIntent(display(extras)))
            assertEquals(id, expected, host.pollEvents(0L).single().url)
        }
        host.dispose()
    }

    @Test
    fun eachTapIsReportedOnceAcrossRereadsRecreationAndRecents() {
        FcmPushTokenProvider.install()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val original = display(payload("0:3%ghi"))
        val recreated = Intent(original)
        val fromRecents = Intent(original).addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)

        assertFalse(host.handleLaunchIntent(fromRecents))
        assertTrue(host.handleLaunchIntent(original))
        assertFalse("onCreate + onNewIntent reading the same tap", host.handleLaunchIntent(original))
        assertFalse("Activity recreation re-delivers the original intent", host.handleLaunchIntent(recreated))
        val restarted = AndroidNotificationsHost(app, mainExecutor = direct)
        assertFalse("process restart", restarted.handleLaunchIntent(Intent(recreated)))
        assertEquals(1, host.pollEvents(0L).size)
        restarted.dispose()
        host.dispose()
    }

    @Test
    fun withoutInstallTapsAreIgnored() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val tap = display(payload("0:4%jkl", "url" to "myapp://x"))
        assertFalse(host.handleLaunchIntent(Intent(tap)))
        NativeNotificationsHost.setPushTokenProvider(FcmPushTokenProvider())
        NativeNotificationsHost.setPushTokenProvider(null)
        assertFalse("uninstalled", host.handleLaunchIntent(Intent(tap)))
        assertTrue(host.pollEvents(0L).isEmpty())
        host.dispose()
    }

    @Test
    fun forgedAndTamperedIntentsFromOtherAppsAreRejected() {
        FcmPushTokenProvider.install()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        // Never delivered by FCM: a guessed or made-up message id.
        assertFalse(host.handleLaunchIntent(forgedTap(payload("0:5%forged", "url" to "myapp://evil"))))
        // Data-only messages are never displayed by Firebase, so they cannot be "tapped".
        val silent = Bundle().apply {
            putString("google.message_id", "0:6%silent")
            putString("url", "myapp://evil")
        }
        service.handleIntent(receive(silent))
        assertFalse(host.handleLaunchIntent(forgedTap(silent)))
        // A genuine delivered message id with a tampered payload.
        val genuine = display(payload("0:7%real", "nv_id" to "order-1", "url" to "myapp://orders/1", "order" to "1"))
        val tampered = listOf(
            Intent(genuine).putExtra("url", "myapp://evil"),
            Intent(genuine).putExtra("nv_id", "order-2"),
            Intent(genuine).putExtra("order", "2"),
            Intent(genuine).putExtra("admin", "true"),
            Intent(genuine).apply { removeExtra("order") },
            Intent(genuine).setData(android.net.Uri.parse("myapp://evil")).apply { removeExtra("url") },
        )
        for ((i, t) in tampered.withIndex()) assertFalse("tampered $i", host.handleLaunchIntent(t))
        // Wrong types and blank ids.
        assertFalse(host.handleLaunchIntent(Intent(Intent.ACTION_MAIN).putExtra("google.message_id", 7L)))
        assertFalse(host.handleLaunchIntent(Intent(Intent.ACTION_MAIN).putExtra("google.message_id", " ")))
        assertFalse(host.handleLaunchIntent(Intent(Intent.ACTION_MAIN)))
        assertTrue(host.pollEvents(0L).isEmpty())

        assertTrue("the genuine tap still works", host.handleLaunchIntent(genuine))
        assertEquals("order-1", host.pollEvents(0L).single().id)
        host.dispose()
    }

    @Test
    fun foregroundDeliveriesAreNeverAcceptedAsBackgroundTaps() {
        FcmPushTokenProvider.install()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        setAppImportance(ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND)
        val extras = payload("0:8%fg", "url" to "myapp://orders/8")
        service.handleIntent(receive(extras))
        // Shown through the host (NativeView-signed taps), so its id must not open a forged tap.
        assertEquals("0:8%fg", host.pollPushMessages(0L).single().id)
        assertNotNull(Shadows.shadowOf(nm).getNotification("0:8%fg", "0:8%fg".hashCode() and 0x7FFFFFFF))
        assertFalse(host.handleLaunchIntent(forgedTap(extras)))
        assertTrue(host.pollEvents(0L).isEmpty())
        host.dispose()
    }

    @Test
    fun onlyDisplayableFirebaseMessagesAreRemembered() {
        FcmPushTokenProvider.install()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val rejected = listOf(
            receive(payload("r-1"), action = "com.example.SPOOFED"),
            receive(payload("r-2", "message_type" to "deleted_messages")),
            receive(payload("r-3", "message_type" to "send_event")),
            receive(payload("r-4", "gcm.n.noui" to "1")),
            receive(payload("r-5", "gcm.n.noui" to "true")),
            receive(payload("r-6", "gcm.notification.noui" to "1")),
            receive(Bundle().apply { putString("google.message_id", "r-7") }),
            Intent("com.google.android.c2dm.intent.RECEIVE"),
        )
        for (intent in rejected) FcmMessages.rememberDelivered(app, intent)
        FcmMessages.rememberDelivered(null, receive(payload("r-8")))
        FcmMessages.rememberDelivered(app, null)
        FcmMessages.forgetDelivered(null, null)
        for (id in listOf("r-1", "r-2", "r-3", "r-4", "r-5", "r-6", "r-7", "r-8")) {
            assertFalse(id, host.handleLaunchIntent(forgedTap(payload(id))))
        }
        assertFalse(FcmMessages.openLaunch(app, null))

        val directBoot = payload("r-9")
        FcmMessages.rememberDelivered(app, receive(directBoot, action = "com.google.firebase.messaging.RECEIVE_DIRECT_BOOT"))
        assertTrue("direct-boot delivery", host.handleLaunchIntent(forgedTap(directBoot)))
        assertTrue(host.pollEvents(0L).single().isRemote)
        host.dispose()
    }

    @Test
    fun tapsNeverCancelLocalNotifications() {
        FcmPushTokenProvider.install()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        host.scheduleOrShow(0L, NotificationRequest(id = "chat-1", title = "Ada", body = "Hi"))
        val tap = display(payload("0:9%mno", "nv_id" to "chat-1"))
        assertTrue(host.handleLaunchIntent(tap.putExtra("nv_notification_action_index", 0)))
        assertEquals("chat-1", host.pollEvents(0L).single().id)
        assertTrue(host.listDelivered(0L).contains("chat-1"))
        host.dispose()
    }

    @Test
    fun foregroundAndBackgroundDeliveriesShareTheNotificationId() {
        val host = NativeNotificationsHost(app)
        NvFirebaseMessagingService.forward(app, RemoteMessage(payload("0:10%pqr", "nv_id" to "order-9")), 1L)
        assertEquals("order-9", host.pollPushMessages().single().id)
        assertNotNull(Shadows.shadowOf(nm).getNotification("order-9", "order-9".hashCode() and 0x7FFFFFFF))
        host.dispose()
    }
}
