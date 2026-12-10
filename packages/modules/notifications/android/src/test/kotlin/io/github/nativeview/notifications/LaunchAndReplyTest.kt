package io.github.nativeview.notifications

import android.app.Application
import android.app.Notification
import android.app.PendingIntent
import android.app.RemoteInput
import android.content.Intent
import android.os.Build
import android.os.Bundle
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.hybrid.NotificationAction
import io.github.nativeview.hybrid.NotificationActionKind
import io.github.nativeview.hybrid.NotificationDataEntry
import io.github.nativeview.hybrid.NotificationEventKind
import io.github.nativeview.hybrid.NotificationEventRecord
import io.github.nativeview.hybrid.NotificationRequest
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
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class LaunchAndReplyTest {
    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val direct = Executor { it.run() }

    @Before
    fun setUp() {
        resetNotificationState(app)
        app.grantPostNotifications()
    }

    @After
    fun tearDown() = resetNotificationState(app)

    private fun chatRequest(id: String = "chat-1") = NotificationRequest(
        id = id,
        title = "Ada",
        body = "Lunch?",
        url = "myapp://chat/ada",
        data = listOf(NotificationDataEntry(key = "thread", value = "ada")),
        actions = listOf(
            NotificationAction(id = "open", label = "Open", foreground = true),
            NotificationAction(id = "mute", label = "Mute"),
            NotificationAction(
                id = "reply",
                label = "Reply",
                kind = NotificationActionKind.TextInput,
                inputPlaceholder = "Message",
                submitLabel = "Send",
            ),
        ),
    )

    private fun saved(pi: PendingIntent): Intent = Shadows.shadowOf(pi).savedIntent

    @Test
    fun bodyTapAndForegroundActionOpenLaunchActivityWhileBackgroundActionsStayBroadcasts() {
        val launcher = app.registerLauncherActivity()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        host.scheduleOrShow(0L, chatRequest())
        val n = app.posted("chat-1")!!

        val body = Shadows.shadowOf(n.contentIntent)
        assertTrue("body tap must open the Activity directly (no trampoline)", body.isActivity)
        assertTrue(body.isImmutable)
        val bodyIntent = body.savedIntent
        assertEquals(launcher, bodyIntent.component)
        val flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_NEW_TASK
        assertEquals(flags, bodyIntent.flags and flags)
        assertEquals("chat-1", bodyIntent.getStringExtra(NotificationActionReceiver.EXTRA_ID))
        assertEquals("myapp://chat/ada", bodyIntent.getStringExtra(NotificationActionReceiver.EXTRA_URL))
        assertEquals(-1, bodyIntent.getIntExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, 99))
        assertTrue(bodyIntent.getBooleanExtra(NotificationActionReceiver.EXTRA_LAUNCH, false))
        assertNotNull(bodyIntent.identifier)

        val open = Shadows.shadowOf(n.actions[0].actionIntent)
        assertTrue(open.isActivity)
        assertEquals("open", open.savedIntent.getStringExtra(NotificationActionReceiver.EXTRA_ACTION_ID))
        assertEquals(0, open.savedIntent.getIntExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, -1))

        val mute = Shadows.shadowOf(n.actions[1].actionIntent)
        assertTrue("foreground=false stays silent in the background", mute.isBroadcast)
        assertEquals(NotificationActionReceiver.ACTION_CLICKED, mute.savedIntent.action)

        val reply = Shadows.shadowOf(n.actions[2].actionIntent)
        assertTrue(reply.isBroadcast)
        assertFalse("RemoteInput needs a mutable PendingIntent", reply.isImmutable)
        assertEquals(NotificationActionReceiver.ACTION_REPLY, reply.savedIntent.action)
        val remoteInputs = n.actions[2].remoteInputs
        assertEquals(1, remoteInputs.size)
        assertEquals(NotificationIntents.REPLY_KEY, remoteInputs[0].resultKey)
        assertEquals("Message", remoteInputs[0].label)
        assertEquals(Notification.Action.SEMANTIC_ACTION_REPLY, n.actions[2].semanticAction)

        val dismiss = Shadows.shadowOf(n.deleteIntent)
        assertTrue(dismiss.isBroadcast)
        assertEquals(NotificationActionReceiver.ACTION_DISMISSED, dismiss.savedIntent.action)

        // Only Activity launches open the app.
        val fg = { i: Intent -> i.getBooleanExtra(NotificationActionReceiver.EXTRA_FOREGROUND, true) }
        assertTrue(fg(bodyIntent) && fg(open.savedIntent))
        assertFalse(fg(mute.savedIntent) || fg(reply.savedIntent) || fg(dismiss.savedIntent))
        host.dispose()
    }

    @Test
    fun handleLaunchIntentDispatchesOnceAcrossRereadsRecreationAndRecents() {
        app.registerLauncherActivity()
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val pushed = ArrayList<NotificationEvents.Record>()
        host.setListener(NotificationEvents.Listener { pushed.add(it) })
        host.scheduleOrShow(0L, chatRequest())
        val n = app.posted("chat-1")!!
        val bodyIntent = saved(n.contentIntent)
        // The system hands the Activity a copy; a recreated Activity re-reads its original intent.
        val recreated = Intent(bodyIntent)
        val fromRecents = Intent(bodyIntent).addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)

        assertTrue(host.handleLaunchIntent(Intent(bodyIntent)))
        // `bodyIntent` still carries the launch marker, but its tap was already handled.
        assertFalse("onCreate + onNewIntent reading the same tap", host.handleLaunchIntent(bodyIntent))
        assertFalse("Activity recreation re-delivers the original intent", host.handleLaunchIntent(recreated))
        assertFalse(host.handleLaunchIntent(fromRecents))
        assertFalse("ordinary launcher intents are ignored", host.handleLaunchIntent(Intent(Intent.ACTION_MAIN)))
        assertFalse(host.handleLaunchIntent(null))

        // A brand new host (process restart) still refuses the already-handled tap.
        val restarted = NativeNotificationsHost(app)
        assertFalse(restarted.handleLaunchIntent(Intent(bodyIntent)))

        // The foreground action launch is a different key: dispatches once and dismisses the notification.
        val openIntent = saved(n.actions[0].actionIntent)
        assertTrue(host.handleLaunchIntent(Intent(openIntent)))
        assertFalse(host.handleLaunchIntent(Intent(openIntent)))
        assertNull(app.posted("chat-1"))

        val data = listOf(NotificationDataEntry(key = "thread", value = "ada"))
        val expected = listOf(
            NotificationEventRecord(
                NotificationEventKind.Clicked, "chat-1", url = "myapp://chat/ada", data = data, foreground = true,
            ),
            NotificationEventRecord(
                NotificationEventKind.Clicked,
                "chat-1",
                actionId = "open",
                actionIndex = 0,
                url = "myapp://chat/ada",
                data = data,
                foreground = true,
            ),
        )
        assertEquals(expected, host.pollEvents(0L))
        assertEquals(2, pushed.size)

        // Re-posting the same id issues a fresh nonce, so its tap dispatches again.
        host.scheduleOrShow(0L, chatRequest())
        assertTrue(host.handleLaunchIntent(Intent(saved(app.posted("chat-1")!!.contentIntent))))
        host.dispose()
    }

    @Test
    fun withoutLauncherActivityBodyTapFallsBackToReceiverBroadcast() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        host.scheduleOrShow(0L, chatRequest())
        val n = app.posted("chat-1")!!
        assertTrue(Shadows.shadowOf(n.contentIntent).isBroadcast)
        assertTrue(Shadows.shadowOf(n.actions[0].actionIntent).isBroadcast)
        NotificationActionReceiver().onReceive(app, saved(n.contentIntent))
        assertEquals("chat-1", host.pollEvents(0L).single().id)
        host.dispose()
    }

    @Test
    fun onlyActivityLaunchesAndBodyTapsReportForeground() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val receiver = NotificationActionReceiver()
        val withComposer = chatRequest("chat-fg").copy(
            actions = chatRequest().actions + NotificationAction(
                id = "compose",
                label = "Compose",
                kind = NotificationActionKind.TextInput,
                foreground = true,
            ),
        )
        val post = { req: NotificationRequest -> host.scheduleOrShow(0L, req); app.posted(req.id)!! }

        // No launcher Activity: body taps and foreground buttons fall back to receiver broadcasts.
        // A body tap is still a body click (foreground); every other broadcast leaves the app in
        // the background, including the foreground button and the foreground text-input reply.
        receiver.onReceive(app, saved(post(chatRequest()).contentIntent))
        receiver.onReceive(app, saved(post(chatRequest()).actions[0].actionIntent))
        receiver.onReceive(app, saved(post(chatRequest()).actions[1].actionIntent))
        receiver.onReceive(app, replyIntent(post(chatRequest()), "later"))
        val composer = post(withComposer)
        receiver.onReceive(
            app,
            Intent(saved(composer.actions[3].actionIntent)).also {
                RemoteInput.addResultsToIntent(
                    composer.actions[3].remoteInputs,
                    it,
                    Bundle().apply { putCharSequence(NotificationIntents.REPLY_KEY, "now") },
                )
            },
        )
        receiver.onReceive(app, saved(post(chatRequest()).deleteIntent))
        // A forged dismissal claiming foreground is normalized.
        receiver.onReceive(
            app,
            Intent(NotificationActionReceiver.ACTION_DISMISSED)
                .putExtra(NotificationActionReceiver.EXTRA_ID, "forged")
                .putExtra(NotificationActionReceiver.EXTRA_FOREGROUND, true),
        )

        val polled = host.pollEvents(0L).map { Triple(it.kind, it.actionId, it.foreground) }
        assertEquals(
            listOf(
                Triple(NotificationEventKind.Clicked, null, true),
                Triple(NotificationEventKind.Clicked, "open", false),
                Triple(NotificationEventKind.Clicked, "mute", false),
                Triple(NotificationEventKind.Replied, "reply", false),
                Triple(NotificationEventKind.Replied, "compose", false),
                Triple(NotificationEventKind.Dismissed, null, false),
                Triple(NotificationEventKind.Dismissed, null, false),
            ),
            polled,
        )
        host.dispose()
    }

    private fun replyIntent(n: Notification, text: CharSequence?): Intent {
        val intent = Intent(saved(n.actions[2].actionIntent))
        if (text != null) {
            RemoteInput.addResultsToIntent(
                n.actions[2].remoteInputs,
                intent,
                Bundle().apply { putCharSequence(NotificationIntents.REPLY_KEY, text) },
            )
        }
        return intent
    }

    @Test
    fun remoteInputReplyDispatchesSanitizedReplyAndDismissesNotification() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val receiver = NotificationActionReceiver()

        host.scheduleOrShow(0L, chatRequest())
        receiver.onReceive(app, replyIntent(app.posted("chat-1")!!, "On my\u202E way\u0000\n:)"))
        assertNull("reply dismisses the notification (stops the reply spinner)", app.posted("chat-1"))

        val tooLong = "é".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_REPLY_BYTES)
        host.scheduleOrShow(0L, chatRequest("chat-2"))
        receiver.onReceive(app, replyIntent(app.posted("chat-2")!!, tooLong))

        host.scheduleOrShow(0L, chatRequest("chat-3"))
        receiver.onReceive(app, replyIntent(app.posted("chat-3")!!, null))

        val events = host.pollEvents(0L)
        assertEquals(3, events.size)
        val first = events[0]
        assertEquals(NotificationEventKind.Replied, first.kind)
        assertEquals("reply", first.actionId)
        assertEquals(2, first.actionIndex)
        assertEquals("On my way\n:)", first.replyText)
        assertEquals("myapp://chat/ada", first.url)
        assertEquals(listOf(NotificationDataEntry(key = "thread", value = "ada")), first.data)
        assertFalse(first.isRemote)
        assertFalse("inline replies are handled in the background", first.foreground)

        val truncated = events[1].replyText!!
        assertEquals(NvNotificationsPolicy.MAX_NOTIFICATION_REPLY_BYTES / 2, truncated.length)
        assertTrue(truncated.toByteArray(Charsets.UTF_8).size <= NvNotificationsPolicy.MAX_NOTIFICATION_REPLY_BYTES)
        assertEquals("", events[2].replyText)
        host.dispose()
    }

    @Test
    fun receiverIngressDropsInvalidIdsAndClampsForgedFields() {
        val receiver = NotificationActionReceiver()
        receiver.onReceive(app, Intent(NotificationActionReceiver.ACTION_CLICKED))
        receiver.onReceive(app, Intent("unknown").putExtra(NotificationActionReceiver.EXTRA_ID, "x"))
        receiver.onReceive(
            app,
            Intent(NotificationActionReceiver.ACTION_CLICKED)
                .putExtra(NotificationActionReceiver.EXTRA_ID, "forged")
                .putExtra(NotificationActionReceiver.EXTRA_URL, "javascript:alert(1)")
                .putExtra(NotificationActionReceiver.EXTRA_DATA_KEYS, arrayOf("ok", "bad key"))
                .putExtra(NotificationActionReceiver.EXTRA_DATA_VALUES, arrayOf("1", "2")),
        )
        receiver.onReceive(
            app,
            Intent(NotificationActionReceiver.ACTION_DISMISSED)
                .putExtra(NotificationActionReceiver.EXTRA_ID, "gone")
                .putExtra(NotificationActionReceiver.EXTRA_URL, "myapp://x"),
        )
        val events = NativeNotificationsHost(app).pollEvents()
        assertEquals(2, events.size)
        assertNull(events[0].url)
        assertEquals(listOf(NotificationContent.DataEntry("ok", "1")), events[0].data)
        assertEquals(NativeNotificationsHost.EVENT_DISMISSED, events[1].kind)
        assertNull("url/data travel with clicks and replies only", events[1].url)
    }
}
