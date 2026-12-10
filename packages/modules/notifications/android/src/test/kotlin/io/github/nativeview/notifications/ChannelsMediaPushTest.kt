package io.github.nativeview.notifications

import android.app.ActivityManager
import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.graphics.Bitmap
import android.os.Build
import android.os.Process
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ForegroundPresentation
import io.github.nativeview.hybrid.NotificationAttachment
import io.github.nativeview.hybrid.NotificationAttachmentKind
import io.github.nativeview.hybrid.NotificationChannelSpec
import io.github.nativeview.hybrid.NotificationDataEntry
import io.github.nativeview.hybrid.NotificationEventKind
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.NotificationUrgency
import io.github.nativeview.hybrid.PushRegisterConfig
import io.github.nativeview.hybrid.PushRegistration
import io.github.nativeview.hybrid.PushTransportKind
import io.github.nativeview.notifications.generated.NvNotificationsPolicy
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class ChannelsMediaPushTest {
    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val direct = Executor { it.run() }
    private val fcm = PushTransportKind.Fcm.rawValue

    @Before
    fun setUp() {
        resetNotificationState(app)
        app.grantPostNotifications()
    }

    @After
    fun tearDown() = resetNotificationState(app)

    private fun show(host: AndroidNotificationsHost, id: String, block: NotificationRequest.() -> NotificationRequest = { this }) =
        host.scheduleOrShow(0L, NotificationRequest(id = id, title = "T $id", body = "B $id").block())

    private fun setForeground(foreground: Boolean) {
        val info = ActivityManager.RunningAppProcessInfo().apply {
            pid = Process.myPid()
            processName = app.packageName
            importance = if (foreground) {
                ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND
            } else {
                ActivityManager.RunningAppProcessInfo.IMPORTANCE_CACHED
            }
        }
        Shadows.shadowOf(app.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager).setProcesses(listOf(info))
    }

    @Test
    fun customChannelsAndGroupsUpsertDeleteAndRoute() {
        val nm = app.notificationManager()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        host.upsertChannel(
            0L,
            NotificationChannelSpec(
                id = "chat",
                name = "Chats\u0007",
                description = "Direct messages",
                urgency = NotificationUrgency.Critical,
                vibration = true,
                showBadge = false,
                groupId = "social",
            ),
        )
        val chat = nm.getNotificationChannel("chat")!!
        assertEquals("Chats", chat.name.toString())
        assertEquals("Direct messages", chat.description)
        assertEquals(NotificationManager.IMPORTANCE_HIGH, chat.importance)
        assertEquals("social", chat.group)
        assertTrue(chat.shouldVibrate())
        assertFalse(chat.canShowBadge())
        assertNotNull(nm.getNotificationChannelGroup("social"))

        host.upsertChannel(0L, NotificationChannelSpec(id = "digest", name = "Digest", silent = true))
        assertNull(nm.getNotificationChannel("digest")!!.sound)
        assertEquals(NotificationManager.IMPORTANCE_LOW, nm.getNotificationChannel("digest")!!.importance)
        // Upsert updates the user-visible name.
        host.upsertChannel(0L, NotificationChannelSpec(id = "digest", name = "Daily digest", silent = true))
        assertEquals("Daily digest", nm.getNotificationChannel("digest")!!.name.toString())

        show(host, "msg") { copy(channelId = "chat") }
        assertEquals("chat", app.posted("msg")!!.channelId)
        show(host, "plain") { copy(urgency = NotificationUrgency.Low) }
        assertEquals(NotificationChannels.CHANNEL_LOW, app.posted("plain")!!.channelId)

        for (bad in listOf(
            NotificationChannelSpec(id = NotificationChannels.CHANNEL_NORMAL, name = "Hijack"),
            NotificationChannelSpec(id = "blank", name = " \u200B "),
            NotificationChannelSpec(id = "has space", name = "X"),
            NotificationChannelSpec(id = "g", name = "X", groupId = "bad group"),
            NotificationChannelSpec(id = "d", name = "X", description = "d".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_CHANNEL_DESC_BYTES + 1)),
        )) {
            assertDirectError(WireCodec.ModStatus.INVALID_ARG) { host.upsertChannel(0L, bad) }
        }
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) { host.deleteChannel(0L, NotificationChannels.CHANNEL_SILENT) }
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) { host.deleteChannel(0L, "") }

        host.deleteChannel(0L, "chat")
        assertNull(nm.getNotificationChannel("chat"))
        assertDirectError(WireCodec.ModStatus.NOT_FOUND) { show(host, "orphan") { copy(channelId = "chat") } }
        host.dispose()
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun localImageAttachmentBecomesBoundedBigPictureAndLargeIcon() {
        val file = File(app.filesDir, "huge.png")
        Bitmap.createBitmap(3000, 1500, Bitmap.Config.ARGB_8888).apply { eraseColor(0xFF3366CC.toInt()) }
            .let { bmp -> file.outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) } }
        val host = AndroidNotificationsHost(app, mainExecutor = direct)

        show(host, "pic") {
            copy(attachments = listOf(
                NotificationAttachment(uri = "https://example.com/remote.png"),
                NotificationAttachment(uri = "file:///missing/nowhere.png"),
                NotificationAttachment(uri = "file://${file.absolutePath}", kind = NotificationAttachmentKind.Image),
            ))
        }
        val n = app.posted("pic")!!
        assertEquals(Notification.BigPictureStyle::class.java.name, n.extras.getString(Notification.EXTRA_TEMPLATE))
        @Suppress("DEPRECATION")
        val picture = n.extras.getParcelable<Bitmap>(Notification.EXTRA_PICTURE)!!
        // Decoding samples 3000x1500 by 4 (never allocating the full image); the framework may
        // shrink the posted picture further to its own big-picture limit.
        val decoded = NotificationPoster.decodeBounded(app, "file://${file.absolutePath}", NotificationPoster.MAX_PICTURE_PX)!!
        assertEquals(750, decoded.width)
        assertEquals(375, decoded.height)
        assertTrue(picture.width <= decoded.width)
        assertEquals(2.0f, picture.width / picture.height.toFloat(), 0.02f)
        val icon = NotificationPoster.decodeBounded(app, "file://${file.absolutePath}", NotificationPoster.MAX_LARGE_ICON_PX)!!
        assertEquals("3000 / 16: the largest power-of-two sample within the bound", 187, icon.width)
        assertNotNull(n.getLargeIcon())
        assertEquals("B pic", n.extras.getCharSequence(Notification.EXTRA_SUMMARY_TEXT).toString())

        show(host, "no-pic") { copy(attachments = listOf(NotificationAttachment(uri = "file:///missing.png"))) }
        assertEquals(Notification.BigTextStyle::class.java.name, app.posted("no-pic")!!.extras.getString(Notification.EXTRA_TEMPLATE))
        for (uri in listOf("data:image/png;base64,AAAA", "ftp://x/y.png", "javascript:alert(1)", "file://a\u0000b")) {
            assertDirectError(WireCodec.ModStatus.INVALID_ARG) {
                show(host, "bad-att") { copy(attachments = listOf(NotificationAttachment(uri = uri))) }
            }
        }
        host.dispose()
    }

    @Test
    fun badgeCountAndForegroundPresentationShapeThePost() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        host.setBadgeCount(0L, 5)
        show(host, "b1")
        assertEquals(5, app.posted("b1")!!.number)
        show(host, "b2") { copy(badge = 2) }
        assertEquals(2, app.posted("b2")!!.number)
        assertEquals("a request badge updates the tracked count", 2, host.nativeHost.badgeCount())
        host.setBadgeCount(0L, null)
        show(host, "b3")
        assertEquals(0, app.posted("b3")!!.number)
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) { host.setBadgeCount(0L, -1) }

        setForeground(true)
        host.setForegroundPresentation(0L, ForegroundPresentation(showBanner = false, playSound = true, updateBadge = true, addToList = true))
        show(host, "quiet") { copy(urgency = NotificationUrgency.Critical) }
        assertEquals(NotificationChannels.CHANNEL_SILENT, app.posted("quiet")!!.channelId)

        host.upsertChannel(0L, NotificationChannelSpec(id = "loud", name = "Loud", urgency = NotificationUrgency.Critical))
        show(host, "quiet-custom") { copy(channelId = "loud") }
        val quietCustom = app.posted("quiet-custom")!!
        assertEquals("loud", quietCustom.channelId)
        assertEquals(Notification.GROUP_ALERT_SUMMARY, quietCustom.groupAlertBehavior)
        assertEquals(NotificationPoster.QUIET_GROUP, quietCustom.group)

        host.setForegroundPresentation(0L, ForegroundPresentation(showBanner = true, playSound = true, updateBadge = false, addToList = true))
        host.setBadgeCount(0L, 9)
        show(host, "no-badge") { copy(urgency = NotificationUrgency.Critical) }
        val noBadge = app.posted("no-badge")!!
        assertEquals(0, noBadge.number)
        assertEquals(Notification.BADGE_ICON_NONE, noBadge.badgeIconType)
        assertEquals(NotificationChannels.CHANNEL_CRITICAL, noBadge.channelId)

        host.setForegroundPresentation(0L, ForegroundPresentation())
        show(host, "hidden")
        assertNull("no banner and no list entry: nothing shown in the foreground", app.posted("hidden"))

        setForeground(false)
        show(host, "background") { copy(urgency = NotificationUrgency.Critical) }
        assertEquals("policy only applies in the foreground", NotificationChannels.CHANNEL_CRITICAL, app.posted("background")!!.channelId)
        host.dispose()
    }

    @Test
    fun pushProviderRegistrationRotationUnregisterAndCancellation() {
        val provider = FakePushProvider(fcm)
        NativeNotificationsHost.setPushTokenProvider(provider)
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val tokens = ArrayList<Pair<Int, String?>>()
        host.setListener(object : NotificationEvents.Listener {
            override fun onNotificationEvent(record: NotificationEvents.Record) {}
            override fun onPushTokenChanged(transport: Int, token: String?) {
                tokens.add(transport to token)
            }
        })

        var status = 1
        var reg: PushRegistration? = null
        host.registerPush(0L, 1L, PushRegisterConfig()) { st, r -> status = st; reg = r }
        assertEquals(WireCodec.ModStatus.OK.code, status)
        assertEquals(PushRegistration(transport = PushTransportKind.Fcm, token = "token-1"), reg)
        assertEquals(reg, host.currentPushRegistration(0L))
        assertEquals("persisted across hosts", "token-1", NativeNotificationsHost(app).currentPushToken())

        // Rotation from the transport (e.g. FCM onNewToken); repeats and invalid tokens are ignored.
        assertTrue(NativeNotificationsHost.onPushTokenRefreshed(app, fcm, "token-2"))
        assertTrue(NativeNotificationsHost.onPushTokenRefreshed(app, fcm, "token-2"))
        for (bad in listOf("", " ", "tok\u0000en", "tok\nen", "t".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_PUSH_TOKEN_BYTES + 1))) {
            assertFalse(bad, NativeNotificationsHost.onPushTokenRefreshed(app, fcm, bad))
        }
        assertFalse(NativeNotificationsHost.onPushTokenRefreshed(app, 0, "token-3"))
        assertFalse(NativeNotificationsHost.onPushTokenRefreshed(app, 99, "token-3"))
        assertEquals("token-2", host.currentPushRegistration(0L)!!.token)
        assertEquals(listOf(fcm to "token-1", fcm to "token-2"), tokens)

        var unregStatus = 1
        host.unregisterPush(0L, 2L) { unregStatus = it }
        assertEquals(WireCodec.ModStatus.OK.code, unregStatus)
        assertNull(host.currentPushRegistration(0L))
        assertEquals(0 to null, tokens.last())

        // Failure statuses and a provider returning an invalid token surface as errors.
        provider.nextStatus = NativeNotificationsHost.STATUS_IO_ERROR
        host.registerPush(0L, 3L, PushRegisterConfig()) { st, r -> status = st; reg = r }
        assertEquals(WireCodec.ModStatus.IO_ERROR.code, status)
        assertNull(reg)
        provider.nextStatus = NativeNotificationsHost.STATUS_OK
        provider.nextToken = "bad\u0001token"
        host.registerPush(0L, 4L, PushRegisterConfig()) { st, _ -> status = st }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, status)

        // Cancelled before completion: the late provider callback is dropped.
        provider.deferred = true
        provider.nextToken = "token-late"
        var lateFired = false
        host.registerPush(0L, 5L, PushRegisterConfig()) { _, _ -> lateFired = true }
        host.cancel(0L, 5L)
        provider.pendingRegisters.single().onComplete(NativeNotificationsHost.STATUS_OK, "token-late")
        assertFalse(lateFired)
        // Cancel tombstone before arrival suppresses the request entirely.
        host.cancel(0L, 6L)
        host.registerPush(0L, 6L, PushRegisterConfig()) { _, _ -> lateFired = true }
        assertEquals(1, provider.pendingRegisters.size)
        assertFalse(lateFired)

        host.dispose()
        var disposedStatus = 0
        host.registerPush(0L, 7L, PushRegisterConfig()) { st, _ -> disposedStatus = st }
        assertEquals(WireCodec.ModStatus.CANCELLED.code, disposedStatus)
    }

    @Test
    fun remotePushSilentQueuesOnlyVisibleShowsNotificationWithRemoteTaps() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val received = ArrayList<String>()
        host.setListener(object : NotificationEvents.Listener {
            override fun onNotificationEvent(record: NotificationEvents.Record) {}
            override fun onPushReceived(message: NotificationEvents.PushMessage) {
                received.add(message.id)
            }
        })

        NativeNotificationsHost.onRemotePushReceived(app, "m1", null, null, null, true, mapOf("k" to "v", "bad key" to "x"), 123L)
        assertTrue("silent pushes never post", app.notificationManager().activeNotifications.isEmpty())

        NativeNotificationsHost.onRemotePushReceived(
            app,
            "m2",
            "Hello\u202E " + "x".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_TITLE_BYTES),
            "World",
            "myapp://inbox/2",
            false,
            mapOf("thread" to "7"),
            456L,
        )
        NativeNotificationsHost.onRemotePushReceived(app, "bad id", null, "body only", "javascript:x", false, null, 789L)

        val messages = host.pollPushMessages(0L)
        assertEquals(3, messages.size)
        assertEquals(listOf(NotificationDataEntry(key = "k", value = "v")), messages[0].data)
        assertTrue(messages[0].silent)
        assertEquals(123L, messages[0].receivedUnixMs)
        assertTrue(messages[1].title!!.startsWith("Hello x"))
        assertEquals(NvNotificationsPolicy.MAX_NOTIFICATION_TITLE_BYTES, messages[1].title!!.toByteArray().size)
        assertEquals("myapp://inbox/2", messages[1].url)
        assertTrue(messages[2].id.startsWith("push-789-"))
        assertNull(messages[2].url)
        assertEquals(messages.map { it.id }, received)
        assertTrue(host.pollPushMessages(0L).isEmpty())

        // Only the visible push with a title was shown; tapping it reports isRemote = true.
        assertEquals(listOf("m2"), host.listDelivered(0L))
        NotificationActionReceiver().onReceive(app, Shadows.shadowOf(app.posted("m2")!!.contentIntent).savedIntent)
        val click = host.pollEvents(0L).single()
        assertEquals(NotificationEventKind.Clicked, click.kind)
        assertTrue(click.isRemote)
        assertEquals("myapp://inbox/2", click.url)
        assertEquals(listOf(NotificationDataEntry(key = "thread", value = "7")), click.data)
        host.dispose()
    }
}
