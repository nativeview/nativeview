package io.github.nativeview.notifications.flutter

import android.Manifest
import android.app.Activity
import android.app.Application
import android.app.RemoteInput
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.os.Looper
import io.flutter.plugin.common.MethodCall
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NotificationAction
import io.github.nativeview.hybrid.NotificationActionKind
import io.github.nativeview.hybrid.NotificationDataEntry
import io.github.nativeview.hybrid.NotificationEventKind
import io.github.nativeview.hybrid.NotificationEventRecord
import io.github.nativeview.hybrid.NotificationPermission
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.PushMessageRecord
import io.github.nativeview.hybrid.PushRegisterConfig
import io.github.nativeview.hybrid.PushRegistration
import io.github.nativeview.hybrid.PushTransportKind
import io.github.nativeview.notifications.NativeNotificationsHost
import io.github.nativeview.notifications.NotificationActionReceiver
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class EventsTest {
    private lateinit var app: Application
    private lateinit var messenger: RecordingMessenger
    private lateinit var plugin: NotificationsFlutterPlugin
    private val binding by lazy { makeBinding(app, messenger) }

    private fun invoke(method: String, args: Any? = null) =
        RecordingResult().also { plugin.onMethodCall(MethodCall(method, args), it) }

    private fun idle() = shadowOf(Looper.getMainLooper()).idle()

    private fun events() = messenger.drainEvents(EventStream.CHANNEL_NAME)

    private fun show(id: String) {
        val res = invoke(
            "scheduleOrShow",
            encodeWire(
                NotificationRequest(
                    id = id,
                    title = "Chat",
                    body = "Hi",
                    url = "myapp://chat/$id",
                    data = listOf(NotificationDataEntry("thread", "42")),
                    actions = listOf(
                        NotificationAction("like", "Like", NotificationActionKind.Button, foreground = false),
                        NotificationAction("reply", "Reply", NotificationActionKind.TextInput, inputPlaceholder = "Message"),
                    ),
                )::encodeWire,
            ),
        )
        assertTrue("show $id: ${res.errorCode}", res.successCalled)
    }

    private fun actionIntent(id: String, index: Int): Intent =
        Intent(shadowOf(app.posted(id)!!.actions[index].actionIntent).savedIntent)

    private fun replyIntent(id: String, text: String): Intent {
        val intent = actionIntent(id, 1)
        val inputs = app.posted(id)!!.actions[1].remoteInputs
        RemoteInput.addResultsToIntent(inputs, intent, Bundle().apply { putCharSequence(inputs[0].resultKey, text) })
        return intent
    }

    private fun clickedRecord(event: List<Any?>): NotificationEventRecord {
        assertEquals(EventStream.EVENT_CLICKED, event[0])
        return decode(event[1], NotificationEventRecord::decodeWire)
    }

    @Before
    fun setUp() {
        app = RuntimeEnvironment.getApplication()
        resetNotificationState(app)
        app.grantPostNotifications()
        messenger = RecordingMessenger()
        plugin = NotificationsFlutterPlugin()
        plugin.onAttachedToEngine(binding)
    }

    @After
    fun tearDown() {
        plugin.onDetachedFromEngine(binding)
        resetNotificationState(app)
    }

    @Test
    fun actionReplyAndDismissCarryUrlDataAndReplyTextThroughPollAndStream() {
        messenger.streamRequest(EventStream.CHANNEL_NAME, "listen")
        show("c-1")
        show("c-2")
        show("c-3")
        val receiver = NotificationActionReceiver()
        receiver.onReceive(app, actionIntent("c-1", 0))
        receiver.onReceive(app, replyIntent("c-2", "On my\u202E way"))
        receiver.onReceive(app, Intent(NotificationActionReceiver.ACTION_DISMISSED).putExtra(NotificationActionReceiver.EXTRA_ID, "c-3"))

        @Suppress("UNCHECKED_CAST")
        val polled = (invoke("pollEvents").successValue as List<Any?>).map { decode(it, NotificationEventRecord::decodeWire) }
        assertEquals(3, polled.size)
        val click = polled[0]
        assertEquals(NotificationEventKind.Clicked, click.kind)
        assertEquals("like", click.actionId)
        assertEquals(0, click.actionIndex)
        assertEquals("myapp://chat/c-1", click.url)
        assertEquals(listOf(NotificationDataEntry("thread", "42")), click.data)
        assertFalse(click.isRemote)
        assertFalse("background button stays background", click.foreground)
        val reply = polled[1]
        assertEquals(NotificationEventKind.Replied, reply.kind)
        assertEquals("reply", reply.actionId)
        assertEquals(1, reply.actionIndex)
        assertEquals("On my way", reply.replyText)
        assertFalse("inline reply stays background", reply.foreground)
        assertEquals(NotificationEventRecord(kind = NotificationEventKind.Dismissed, id = "c-3"), polled[2])
        assertEquals("drained exactly once", emptyList<Any?>(), invoke("pollEvents").successValue)

        val streamed = events()
        assertEquals(3, streamed.size)
        assertEquals(click, clickedRecord(streamed[0]))
        assertEquals(reply, clickedRecord(streamed[1]))
        assertEquals(listOf(EventStream.EVENT_DISMISSED, "c-3"), streamed[2])

        messenger.streamRequest(EventStream.CHANNEL_NAME, "cancel")
        receiver.onReceive(app, Intent(NotificationActionReceiver.ACTION_DISMISSED).putExtra(NotificationActionReceiver.EXTRA_ID, "c-1"))
        assertTrue("no stream delivery after cancel", events().isEmpty())
        assertEquals(1, (invoke("pollEvents").successValue as List<*>).size)
    }

    @Test
    fun pushMessagesTokenRotationAndRetainedRegistrationStream() {
        NativeNotificationsHost.setPushTokenProvider(FakePushProvider(PushTransportKind.Fcm.rawValue, nextToken = "tok-1"))
        assertTrue(invoke("registerPush", encodeWire(PushRegisterConfig()::encodeWire)).successCalled)

        messenger.streamRequest(EventStream.CHANNEL_NAME, "listen")
        val replay = events()
        assertEquals("listen replays the retained registration", 1, replay.size)
        assertEquals(EventStream.EVENT_PUSH_TOKEN_CHANGED, replay[0][0])
        assertEquals(PushRegistration(PushTransportKind.Fcm, "tok-1"), decode(replay[0][1], PushRegistration::decodeWire))

        assertTrue(NativeNotificationsHost.onPushTokenRefreshed(app, PushTransportKind.Fcm.rawValue, "tok-2"))
        NativeNotificationsHost.onRemotePushReceived(app, "m-1", null, null, "myapp://inbox", true, mapOf("k" to "v"), 1234L)
        val live = events()
        assertEquals(2, live.size)
        assertEquals(PushRegistration(PushTransportKind.Fcm, "tok-2"), decode(live[0][1], PushRegistration::decodeWire))
        assertEquals(EventStream.EVENT_PUSH_RECEIVED, live[1][0])
        val message = decode(live[1][1], PushMessageRecord::decodeWire)
        assertEquals(PushMessageRecord(id = "m-1", url = "myapp://inbox", silent = true, data = listOf(NotificationDataEntry("k", "v")), receivedUnixMs = 1234L), message)

        @Suppress("UNCHECKED_CAST")
        val polled = (invoke("pollPushMessages").successValue as List<Any?>).map { decode(it, PushMessageRecord::decodeWire) }
        assertEquals(listOf(message), polled)
        assertEquals(emptyList<Any?>(), invoke("pollPushMessages").successValue)
    }

    @Test
    fun launchAndNewIntentTapsDispatchClickedOnce() {
        app.registerLauncherActivity()
        show("tap-1")
        show("tap-2")
        val tap1 = Intent(shadowOf(app.posted("tap-1")!!.contentIntent).savedIntent)
        val tap2 = Intent(shadowOf(app.posted("tap-2")!!.contentIntent).savedIntent)
        val activity = Robolectric.buildActivity(Activity::class.java, tap1).setup().get()
        val actBinding = FakeActivityBinding(activity)
        plugin.onAttachedToActivity(actBinding)
        assertEquals(1, actBinding.intentListeners.size)
        assertTrue(plugin.onNewIntent(tap2))
        assertFalse("the same tap dispatches once", plugin.onNewIntent(Intent(tap2)))

        @Suppress("UNCHECKED_CAST")
        val polled = (invoke("pollEvents").successValue as List<Any?>).map { decode(it, NotificationEventRecord::decodeWire) }
        assertEquals(listOf("tap-1", "tap-2"), polled.map { it.id })
        assertTrue(polled.all { it.kind == NotificationEventKind.Clicked && it.actionId == null && it.url == "myapp://chat/${it.id}" })
        plugin.onDetachedFromActivity()
        assertTrue(actBinding.intentListeners.isEmpty() && actBinding.permListeners.isEmpty())
    }

    @Test
    fun transportDisplayedNotificationTapsReachTheStreamOnce() {
        messenger.streamRequest(EventStream.CHANNEL_NAME, "listen")
        NativeNotificationsHost.setPushTokenProvider(FakePushProvider(2))
        for (msg in listOf("m-1", "m-2")) {
            assertTrue(NativeNotificationsHost.onRemoteNotificationDelivered(app, msg, null, "myapp://push/$msg", mapOf("k" to "v")))
        }
        val cold = Intent(Intent.ACTION_MAIN).putExtra("msg", "m-1")
        val activity = Robolectric.buildActivity(Activity::class.java, cold).setup().get()
        plugin.onAttachedToActivity(FakeActivityBinding(activity))
        val warm = Intent(Intent.ACTION_MAIN).putExtra("msg", "m-2")
        assertTrue(plugin.onNewIntent(warm))
        assertFalse("the same tap dispatches once", plugin.onNewIntent(Intent(warm)))
        assertFalse("never delivered", plugin.onNewIntent(Intent(Intent.ACTION_MAIN).putExtra("msg", "m-3")))
        plugin.onReattachedToActivityForConfigChanges(FakeActivityBinding(activity))
        idle()

        val streamed = events().map(::clickedRecord)
        assertEquals(listOf("m-1", "m-2"), streamed.map { it.id })
        assertTrue(streamed.all { it.isRemote && it.foreground && it.actionIndex == null && it.url == "myapp://push/${it.id}" })
        assertTrue(streamed.all { it.data == listOf(NotificationDataEntry("k", "v")) })
        plugin.onDetachedFromActivity()
    }

    @Test
    fun permissionRequestFlowsAcrossActivityLifecycle() {
        shadowOf(app).denyPermissions(Manifest.permission.POST_NOTIFICATIONS)
        val noActivity = invoke("requestPermission")
        idle()
        assertNvError(WireCodec.ModStatus.UNSUPPORTED, noActivity)

        // Granted through the Activity prompt, completed from a background thread.
        val act1 = Robolectric.buildActivity(Activity::class.java).setup().get()
        plugin.onAttachedToActivity(FakeActivityBinding(act1))
        val granted = invoke("requestPermission")
        idle()
        assertEquals(0, granted.replyCount)
        val code1 = shadowOf(act1).lastRequestedPermission.requestCode
        app.grantPostNotifications()
        Thread {
            assertTrue(plugin.onRequestPermissionsResult(code1, arrayOf(Manifest.permission.POST_NOTIFICATIONS), intArrayOf(PackageManager.PERMISSION_GRANTED)))
        }.apply { start(); join() }
        idle()
        assertEquals(1, granted.replyCount)
        assertEquals(NotificationPermission.Granted.rawValue, granted.successValue)

        // Config change keeps the request; Activity detach cancels it and ignores the late result.
        shadowOf(app).denyPermissions(Manifest.permission.POST_NOTIFICATIONS)
        val rotated = invoke("requestPermission")
        idle()
        val code2 = shadowOf(act1).lastRequestedPermission.requestCode
        plugin.onDetachedFromActivityForConfigChanges()
        plugin.onReattachedToActivityForConfigChanges(FakeActivityBinding(act1))
        assertEquals(0, rotated.replyCount)
        plugin.onDetachedFromActivity()
        assertNvError(WireCodec.ModStatus.CANCELLED, rotated)
        assertFalse(plugin.onRequestPermissionsResult(code2, arrayOf(Manifest.permission.POST_NOTIFICATIONS), intArrayOf(PackageManager.PERMISSION_GRANTED)))
        idle()
        assertEquals(1, rotated.replyCount)

        // A throwing prompt replies once with INTERNAL_ERROR.
        val throwing = object : Activity() {
            override fun startActivityForResult(intent: Intent, requestCode: Int, options: Bundle?) {
                throw IllegalStateException("boom")
            }
        }
        plugin.onAttachedToActivity(FakeActivityBinding(throwing))
        val failed = invoke("requestPermission")
        idle()
        assertNvError(WireCodec.ModStatus.INTERNAL_ERROR, failed)
        plugin.onDetachedFromActivity()

        // Engine detach fails an in-flight request once with NULL_HANDLE.
        val act3 = Robolectric.buildActivity(Activity::class.java).setup().get()
        plugin.onAttachedToActivity(FakeActivityBinding(act3))
        val detached = invoke("requestPermission")
        idle()
        val code3 = shadowOf(act3).lastRequestedPermission.requestCode
        plugin.onDetachedFromEngine(binding)
        idle()
        assertNvError(WireCodec.ModStatus.NULL_HANDLE, detached)
        assertFalse(plugin.onRequestPermissionsResult(code3, arrayOf(Manifest.permission.POST_NOTIFICATIONS), intArrayOf(PackageManager.PERMISSION_GRANTED)))
        plugin.onAttachedToEngine(binding)
    }

    @Test
    fun manifestDeclaresPostNotificationsAndPrivateReceiver() {
        val info = app.packageManager.getPackageInfo(app.packageName, PackageManager.GET_PERMISSIONS or PackageManager.GET_RECEIVERS)
        assertTrue(info.requestedPermissions?.contains(Manifest.permission.POST_NOTIFICATIONS) == true)
        assertTrue(info.receivers?.any { it.name == NotificationActionReceiver::class.java.name && !it.exported } == true)
    }
}
