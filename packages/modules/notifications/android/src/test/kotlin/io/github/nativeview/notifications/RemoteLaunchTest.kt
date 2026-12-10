package io.github.nativeview.notifications

import android.app.Application
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.hybrid.NotificationAction
import io.github.nativeview.hybrid.NotificationDataEntry
import io.github.nativeview.hybrid.NotificationEventKind
import io.github.nativeview.hybrid.NotificationEventRecord
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.notifications.generated.NvNotificationsPolicy
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import java.util.concurrent.Executor

/** Taps on notifications a push transport displayed itself (e.g. FCM in the background). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class RemoteLaunchTest {
    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val direct = Executor { it.run() }

    /** Transport whose taps carry `msg` / `id` / `url` / `k:<key>` extras. */
    private class LaunchingProvider(private val throwOnLaunch: Boolean = false) : PushTokenProvider {
        val offered = ArrayList<Intent>()

        override fun getTransportKind(): Int = 6
        override fun registerToken(callback: PushTokenProvider.Callback) = callback.onComplete(0, "t")
        override fun unregisterToken(callback: PushTokenProvider.Callback) = callback.onComplete(0, null)

        override fun handleLaunchIntent(context: Context, intent: Intent): Boolean {
            offered.add(intent)
            if (throwOnLaunch) throw IllegalStateException("transport bug")
            val extras = intent.extras ?: return false
            val data = extras.keySet().filter { it.startsWith("k:") }.associate { it.removePrefix("k:") to extras.getString(it)!! }
            return NativeNotificationsHost.onRemoteNotificationOpened(
                context,
                extras.getString("msg"),
                extras.getString("id"),
                extras.getString("url"),
                data,
            )
        }
    }

    private fun tap(msg: String, id: String? = null, url: String? = null, data: Map<String, String> = emptyMap()) =
        Intent(Intent.ACTION_MAIN).apply {
            putExtra("msg", msg)
            id?.let { putExtra("id", it) }
            url?.let { putExtra("url", it) }
            for ((k, v) in data) putExtra("k:$k", v)
        }

    @Before
    fun setUp() {
        resetNotificationState(app)
        app.grantPostNotifications()
    }

    @After
    fun tearDown() = resetNotificationState(app)

    @Test
    fun withoutAProviderForeignLaunchIntentsAreIgnored() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        assertTrue(NativeNotificationsHost.onRemoteNotificationDelivered(app, "0:1%a"))
        val fcmStyle = Intent(Intent.ACTION_MAIN)
            .putExtra("google.message_id", "0:1%a")
            .putExtra("url", "myapp://evil")
        assertFalse(host.handleLaunchIntent(fcmStyle))
        assertTrue(host.pollEvents(0L).isEmpty())
        host.dispose()
    }

    @Test
    fun deliveredMessageOpensOnceAsRemoteForegroundBodyClick() {
        val provider = LaunchingProvider()
        NativeNotificationsHost.setPushTokenProvider(provider)
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        assertTrue(NativeNotificationsHost.onRemoteNotificationDelivered(app, "0:17%abc"))
        assertFalse("reported twice", NativeNotificationsHost.onRemoteNotificationDelivered(app, "0:17%abc"))

        val launch = tap("0:17%abc", id = "order-7", url = "myapp://orders/7", data = mapOf("order" to "7"))
        assertTrue(host.handleLaunchIntent(launch))
        assertEquals(
            NotificationEventRecord(
                kind = NotificationEventKind.Clicked,
                id = "order-7",
                actionId = null,
                actionIndex = null,
                url = "myapp://orders/7",
                data = listOf(NotificationDataEntry(key = "order", value = "7")),
                isRemote = true,
                foreground = true,
            ),
            host.pollEvents(0L).single(),
        )

        assertFalse("onCreate + onNewIntent reading the same tap", host.handleLaunchIntent(launch))
        assertFalse("Activity recreation re-delivers the original intent", host.handleLaunchIntent(Intent(launch)))
        val restarted = AndroidNotificationsHost(app, mainExecutor = direct)
        assertFalse("process restart", restarted.handleLaunchIntent(Intent(launch)))
        assertTrue(host.pollEvents(0L).isEmpty())
        assertEquals(4, provider.offered.size)
        restarted.dispose()
        host.dispose()
    }

    @Test
    fun undeliveredAndInvalidMessageIdsAreRejected() {
        NativeNotificationsHost.setPushTokenProvider(LaunchingProvider())
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        assertFalse("forged: never delivered", host.handleLaunchIntent(tap("0:99%guess", url = "myapp://evil")))
        for (bad in listOf("", " ", "a b", "a\nb", "x".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_ID_BYTES + 1))) {
            assertFalse("delivered '$bad'", NativeNotificationsHost.onRemoteNotificationDelivered(app, bad))
            assertFalse("opened '$bad'", NativeNotificationsHost.onRemoteNotificationOpened(app, bad, "id", null, null))
        }
        assertFalse(NativeNotificationsHost.onRemoteNotificationOpened(app, null, "id", null, null))
        assertTrue(host.pollEvents(0L).isEmpty())
        host.dispose()
    }

    @Test
    fun fieldsAreValidatedLikePostedNotifications() {
        NativeNotificationsHost.setPushTokenProvider(LaunchingProvider())
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val cases = listOf(
            tap("m-1", id = "bad id", url = "javascript:alert(1)", data = mapOf("ok" to "1", "bad key" to "x")),
            tap("m-2", id = "x".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_ID_BYTES + 1), url = " myapp://x"),
            tap("m-3", url = "data:text/html,hi", data = mapOf("big" to "v".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_DATA_VALUE_BYTES + 9))),
        )
        for (c in cases) {
            NativeNotificationsHost.onRemoteNotificationDelivered(app, c.getStringExtra("msg"))
            assertTrue(host.handleLaunchIntent(c))
        }
        val (first, second, third) = host.pollEvents(0L)
        assertEquals("invalid id falls back to the message id", "m-1", first.id)
        assertEquals(null, first.url)
        assertEquals(listOf(NotificationDataEntry(key = "ok", value = "1")), first.data)
        assertEquals("m-2", second.id)
        assertEquals(null, second.url)
        assertEquals(null, third.url)
        assertEquals(NvNotificationsPolicy.MAX_NOTIFICATION_DATA_VALUE_BYTES, third.data.single().value.length)

        val many = (0 until NvNotificationsPolicy.MAX_NOTIFICATION_DATA_ENTRIES + 5).associate { "k$it" to "$it" }
        NativeNotificationsHost.onRemoteNotificationDelivered(app, "m-4")
        assertTrue(NativeNotificationsHost.onRemoteNotificationOpened(app, "m-4", null, "myapp://ok", many))
        val capped = host.pollEvents(0L).single()
        assertEquals(NvNotificationsPolicy.MAX_NOTIFICATION_DATA_ENTRIES, capped.data.size)
        assertEquals("myapp://ok", capped.url)
        host.dispose()
    }

    @Test
    fun remoteTapsNeverCancelPostedNotifications() {
        app.registerLauncherActivity()
        NativeNotificationsHost.setPushTokenProvider(LaunchingProvider())
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "chat-1",
                title = "Ada",
                body = "Hi",
                actions = listOf(NotificationAction(id = "open", label = "Open", foreground = true)),
            ),
        )
        NativeNotificationsHost.onRemoteNotificationDelivered(app, "chat-1")
        // Same id as the local notification, and an action-index extra a forger might add.
        val launch = tap("chat-1", id = "chat-1").putExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, 0)
        assertTrue(host.handleLaunchIntent(launch))
        assertNotNull("local notification stays posted", app.posted("chat-1"))
        assertEquals(null, host.pollEvents(0L).single().actionIndex)
        host.dispose()
    }

    @Test
    fun nativeViewAndRecentsIntentsNeverReachTheProvider() {
        app.registerLauncherActivity()
        val provider = LaunchingProvider()
        NativeNotificationsHost.setPushTokenProvider(provider)
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        NativeNotificationsHost.onRemoteNotificationDelivered(app, "m-1")

        // A forged NativeView launch intent smuggling a delivered transport id.
        val forged = tap("m-1").putExtra(NotificationActionReceiver.EXTRA_LAUNCH, true)
        assertFalse(host.handleLaunchIntent(forged))
        val unmarked = tap("m-1").putExtra(NotificationActionReceiver.EXTRA_LAUNCH, false)
        assertFalse(host.handleLaunchIntent(unmarked))
        val fromRecents = tap("m-1").addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)
        assertFalse(host.handleLaunchIntent(fromRecents))
        assertFalse(host.handleLaunchIntent(null))
        assertTrue(provider.offered.isEmpty())

        // A genuine NativeView tap is handled locally even with a provider installed.
        host.scheduleOrShow(0L, NotificationRequest(id = "local-1", title = "Hi", body = "There"))
        assertTrue(host.handleLaunchIntent(Intent(Shadows.shadowOf(app.posted("local-1")!!.contentIntent).savedIntent)))
        assertTrue(provider.offered.isEmpty())
        assertFalse(host.pollEvents(0L).single().isRemote)

        assertTrue("still unopened", host.handleLaunchIntent(tap("m-1")))
        host.dispose()
    }

    @Test
    fun throwingProviderDeclinesWithoutCrashingTheActivity() {
        NativeNotificationsHost.setPushTokenProvider(LaunchingProvider(throwOnLaunch = true))
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        NativeNotificationsHost.onRemoteNotificationDelivered(app, "m-1")
        assertFalse(host.handleLaunchIntent(tap("m-1")))
        assertTrue(host.pollEvents(0L).isEmpty())
        host.dispose()
    }

    @Test
    fun deliveredIdsAreBoundedOldestFirst() {
        val ids = (0..64).map { "m-$it" }
        for (id in ids) assertTrue(NativeNotificationsHost.onRemoteNotificationDelivered(app, id))
        assertFalse("evicted", NativeNotificationsHost.onRemoteNotificationOpened(app, ids.first(), null, null, null))
        for (id in ids.drop(1)) assertTrue(id, NativeNotificationsHost.onRemoteNotificationOpened(app, id, null, null, null))
        assertEquals(64, NativeNotificationsHost(app).pollEvents().size)
    }
}
