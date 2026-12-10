package io.github.nativeview.notifications

import android.app.Application
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Parcel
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
            val p = Payload.of(intent) ?: return false
            return NativeNotificationsHost.onRemoteNotificationOpened(context, p.msg, p.id, p.url, p.data)
        }
    }

    private data class Payload(val msg: String?, val id: String?, val url: String?, val data: Map<String, String>) {
        fun intent(): Intent {
            val intent = Intent(Intent.ACTION_MAIN)
            msg?.let { intent.putExtra("msg", it) }
            id?.let { intent.putExtra("id", it) }
            url?.let { intent.putExtra("url", it) }
            for ((k, v) in data) intent.putExtra("k:$k", v)
            return intent
        }

        companion object {
            fun of(intent: Intent): Payload? {
                val extras = intent.extras ?: return null
                val data = extras.keySet().filter { it.startsWith("k:") }
                    .associate { it.removePrefix("k:") to extras.getString(it)!! }
                return Payload(extras.getString("msg"), extras.getString("id"), extras.getString("url"), data)
            }
        }
    }

    private fun payload(msg: String?, id: String? = null, url: String? = null, data: Map<String, String> = emptyMap()) =
        Payload(msg, id, url, data)

    private fun deliver(p: Payload) = NativeNotificationsHost.onRemoteNotificationDelivered(app, p.msg, p.id, p.url, p.data)

    /** Delivers [p] and returns its tap intent. */
    private fun delivered(p: Payload): Intent {
        assertTrue("deliver ${p.msg}", deliver(p))
        return p.intent()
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
        val p = payload("0:1%a", url = "myapp://evil")
        delivered(p)
        val fcmStyle = Intent(Intent.ACTION_MAIN).putExtra("google.message_id", "0:1%a").putExtra("msg", "0:1%a")
        assertFalse(host.handleLaunchIntent(fcmStyle))
        assertFalse(host.handleLaunchIntent(p.intent()))
        assertTrue(host.pollEvents(0L).isEmpty())
        host.dispose()
    }

    @Test
    fun deliveredPayloadOpensOnceAsRemoteForegroundBodyClick() {
        val provider = LaunchingProvider()
        NativeNotificationsHost.setPushTokenProvider(provider)
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val p = payload("0:17%abc", id = "order-7", url = "myapp://orders/7", data = mapOf("order" to "7", "a" to "1"))
        val launch = delivered(p)
        assertFalse("reported twice", deliver(p))
        assertFalse("data order is irrelevant", deliver(p.copy(data = p.data.toSortedMap(reverseOrder()))))

        assertTrue(host.handleLaunchIntent(launch))
        assertEquals(
            NotificationEventRecord(
                kind = NotificationEventKind.Clicked,
                id = "order-7",
                actionId = null,
                actionIndex = null,
                url = "myapp://orders/7",
                data = listOf(NotificationDataEntry(key = "a", value = "1"), NotificationDataEntry(key = "order", value = "7")),
                isRemote = true,
                foreground = true,
            ),
            host.pollEvents(0L).single().let { it.copy(data = it.data.sortedBy { e -> e.key }) },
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
    fun tamperedPayloadsWithAGenuineMessageIdAreRejected() {
        NativeNotificationsHost.setPushTokenProvider(LaunchingProvider())
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val genuine = payload("0:42%real", id = "order-1", url = "myapp://orders/1", data = mapOf("order" to "1"))
        delivered(genuine)
        val tampered = listOf(
            genuine.copy(url = "myapp://evil"),
            genuine.copy(url = null),
            genuine.copy(id = "order-2"),
            genuine.copy(id = null),
            genuine.copy(data = mapOf("order" to "2")),
            genuine.copy(data = mapOf("order" to "1", "admin" to "true")),
            genuine.copy(data = emptyMap()),
        )
        for ((i, t) in tampered.withIndex()) assertFalse("tampered $i", host.handleLaunchIntent(t.intent()))
        assertTrue(host.pollEvents(0L).isEmpty())
        assertTrue("the genuine payload is still unopened", host.handleLaunchIntent(genuine.intent()))
        assertEquals("myapp://orders/1", host.pollEvents(0L).single().url)
        host.dispose()
    }

    @Test
    fun undeliveredRevokedAndInvalidMessageIdsAreRejected() {
        NativeNotificationsHost.setPushTokenProvider(LaunchingProvider())
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        assertFalse("forged: never delivered", host.handleLaunchIntent(payload("0:99%guess", url = "myapp://evil").intent()))
        for (bad in listOf("", " ", "a b", "a\nb", "x".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_ID_BYTES + 1))) {
            assertFalse("delivered '$bad'", deliver(payload(bad)))
            assertFalse("opened '$bad'", NativeNotificationsHost.onRemoteNotificationOpened(app, bad, "id", null, null))
        }
        assertFalse(deliver(payload(null)))
        assertFalse(NativeNotificationsHost.onRemoteNotificationOpened(app, null, "id", null, null))

        val shownByHost = payload("0:5%fg", url = "myapp://x")
        delivered(shownByHost)
        assertTrue(NativeNotificationsHost.onRemoteNotificationRevoked(app, "0:5%fg", null, "myapp://x", emptyMap()))
        assertFalse("revoked once", NativeNotificationsHost.onRemoteNotificationRevoked(app, "0:5%fg", null, "myapp://x", null))
        assertFalse("revoked", host.handleLaunchIntent(shownByHost.intent()))
        assertTrue(host.pollEvents(0L).isEmpty())
        host.dispose()
    }

    @Test
    fun fieldsAreValidatedLikePostedNotifications() {
        NativeNotificationsHost.setPushTokenProvider(LaunchingProvider())
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val big = "v".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_DATA_VALUE_BYTES + 9)
        val cases = listOf(
            payload("m-1", id = "bad id", url = "javascript:alert(1)", data = mapOf("ok" to "1", "bad key" to "x")),
            payload("m-2", id = "x".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_ID_BYTES + 1), url = " myapp://x"),
            payload("m-3", url = "data:text/html,hi", data = mapOf("big" to big)),
        )
        for (c in cases) assertTrue(host.handleLaunchIntent(delivered(c)))
        val (first, second, third) = host.pollEvents(0L)
        assertEquals("invalid id falls back to the message id", "m-1", first.id)
        assertEquals(null, first.url)
        assertEquals(listOf(NotificationDataEntry(key = "ok", value = "1")), first.data)
        assertEquals("m-2", second.id)
        assertEquals(null, second.url)
        assertEquals(null, third.url)
        assertEquals(NvNotificationsPolicy.MAX_NOTIFICATION_DATA_VALUE_BYTES, third.data.single().value.length)

        val many = (0 until NvNotificationsPolicy.MAX_NOTIFICATION_DATA_ENTRIES + 5).associate { "k$it" to "$it" }
        assertTrue(deliver(payload("m-4", url = "myapp://ok", data = many)))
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
        // Same id as the local notification, and an action-index extra a forger might add.
        val launch = delivered(payload("chat-1", id = "chat-1")).putExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, 0)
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
        val p = payload("m-1")
        delivered(p)

        // Forged NativeView launch intents smuggling a delivered transport payload; each is read
        // twice (onCreate + onNewIntent), so a consumed marker must not open the provider path.
        val forged = p.intent().putExtra(NotificationActionReceiver.EXTRA_LAUNCH, true)
        val unmarked = p.intent().putExtra(NotificationActionReceiver.EXTRA_LAUNCH, false)
        val actionOnly = p.intent().setAction(NotificationActionReceiver.ACTION_LAUNCH)
        for (attempt in listOf(forged, unmarked, actionOnly)) {
            assertFalse(host.handleLaunchIntent(attempt))
            assertFalse("second read", host.handleLaunchIntent(attempt))
        }
        val fromRecents = p.intent().addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)
        assertFalse(host.handleLaunchIntent(fromRecents))
        assertFalse(host.handleLaunchIntent(null))
        assertTrue(provider.offered.isEmpty())

        // A genuine NativeView tap is handled locally, also when re-read, with a provider installed.
        host.scheduleOrShow(0L, NotificationRequest(id = "local-1", title = "Hi", body = "There"))
        val local = Intent(Shadows.shadowOf(app.posted("local-1")!!.contentIntent).savedIntent)
        assertTrue(host.handleLaunchIntent(local))
        assertFalse(host.handleLaunchIntent(local))
        assertFalse(host.handleLaunchIntent(Intent(local)))
        assertTrue(provider.offered.isEmpty())
        assertFalse(host.pollEvents(0L).single().isRemote)

        assertTrue("still unopened", host.handleLaunchIntent(p.intent()))
        host.dispose()
    }

    @Test
    fun malformedExtrasFromOtherAppsDispatchNothing() = assertMalformedExtrasDispatchNothing()

    /** Before API 33 a Bundle unparcels every value at the first access. */
    @Test
    @Config(sdk = [Build.VERSION_CODES.P])
    fun malformedExtrasDispatchNothingWithEagerUnparcelling() = assertMalformedExtrasDispatchNothing()

    private fun assertMalformedExtrasDispatchNothing() {
        val provider = LaunchingProvider()
        NativeNotificationsHost.setPushTokenProvider(provider)
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        // A parcel whose extras reference a class this app cannot load (BadParcelableException).
        for (marker in listOf(true, false)) {
            val parcel = Parcel.obtain()
            try {
                val sender = Intent(Intent.ACTION_MAIN).putExtra("evil", UnknownParcelable())
                if (marker) sender.putExtra(NotificationActionReceiver.EXTRA_LAUNCH, true)
                sender.writeToParcel(parcel, 0)
                val bytes = parcel.marshall()
                parcel.recycle()
                val incoming = Parcel.obtain()
                incoming.unmarshall(bytes, 0, bytes.size)
                incoming.setDataPosition(0)
                val received = Intent.CREATOR.createFromParcel(incoming)
                incoming.recycle()
                received.setExtrasClassLoader(object : ClassLoader(null) {})
                assertFalse(host.handleLaunchIntent(received))
            } catch (e: RuntimeException) {
                throw AssertionError("handleLaunchIntent must not throw", e)
            }
        }
        assertTrue(host.pollEvents(0L).isEmpty())
        host.dispose()
    }

    @Test
    fun throwingProviderDeclinesWithoutCrashingTheActivity() {
        NativeNotificationsHost.setPushTokenProvider(LaunchingProvider(throwOnLaunch = true))
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        assertFalse(host.handleLaunchIntent(delivered(payload("m-1"))))
        assertTrue(host.pollEvents(0L).isEmpty())
        host.dispose()
    }

    @Test
    fun deliveredPayloadsAreBoundedOldestFirst() {
        val ids = (0..64).map { "m-$it" }
        for (id in ids) assertTrue(deliver(payload(id)))
        assertFalse("evicted", NativeNotificationsHost.onRemoteNotificationOpened(app, ids.first(), null, null, null))
        for (id in ids.drop(1)) assertTrue(id, NativeNotificationsHost.onRemoteNotificationOpened(app, id, null, null, null))
        assertEquals(64, NativeNotificationsHost(app).pollEvents().size)
    }
}

/** Parcelable whose class is missing from the receiving class loader. */
private class UnknownParcelable : android.os.Parcelable {
    override fun describeContents() = 0
    override fun writeToParcel(dest: Parcel, flags: Int) = dest.writeInt(7)

    companion object {
        @JvmField
        val CREATOR = object : android.os.Parcelable.Creator<UnknownParcelable> {
            override fun createFromParcel(source: Parcel) = UnknownParcelable().also { source.readInt() }
            override fun newArray(size: Int) = arrayOfNulls<UnknownParcelable>(size)
        }
    }
}
