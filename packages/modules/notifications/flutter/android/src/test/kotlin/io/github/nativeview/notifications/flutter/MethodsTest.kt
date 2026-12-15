package io.github.nativeview.notifications.flutter

import android.app.Application
import android.app.NotificationManager
import android.os.Build
import io.flutter.plugin.common.MethodCall
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ForegroundPresentation
import io.github.nativeview.hybrid.NotificationAction
import io.github.nativeview.hybrid.NotificationActionKind
import io.github.nativeview.hybrid.NotificationChannelSpec
import io.github.nativeview.hybrid.NotificationDataEntry
import io.github.nativeview.hybrid.NotificationPermission
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.NotificationTrigger
import io.github.nativeview.hybrid.NotificationTriggerKind
import io.github.nativeview.hybrid.NotificationUrgency
import io.github.nativeview.hybrid.NotificationsCapabilities
import io.github.nativeview.hybrid.PendingNotificationInfo
import io.github.nativeview.hybrid.PushRegisterConfig
import io.github.nativeview.hybrid.PushRegistration
import io.github.nativeview.hybrid.PushTransportKind
import io.github.nativeview.notifications.NativeNotificationsHost
import io.github.nativeview.notifications.NotificationActionReceiver
import io.github.nativeview.notifications.generated.NvNotificationsPolicy
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class MethodsTest {
    private lateinit var app: Application
    private lateinit var messenger: RecordingMessenger
    private lateinit var plugin: NotificationsFlutterPlugin
    private val binding by lazy { makeBinding(app, messenger) }

    private fun invoke(method: String, args: Any? = null, target: NotificationsFlutterPlugin = plugin) =
        RecordingResult().also { target.onMethodCall(MethodCall(method, args), it) }

    private fun ok(method: String, args: Any? = null): Any? {
        val res = invoke(method, args)
        assertTrue("$method failed with ${res.errorCode}", res.successCalled)
        assertEquals(1, res.replyCount)
        return res.successValue
    }

    private fun request(
        id: String,
        title: String = "Title",
        channelId: String? = null,
        trigger: NotificationTrigger? = null,
        actions: List<NotificationAction> = emptyList(),
    ) = encodeWire(
        NotificationRequest(
            id = id,
            title = title,
            body = "Body",
            urgency = NotificationUrgency.Normal,
            channelId = channelId,
            trigger = trigger,
            actions = actions,
            url = "myapp://orders/$id",
            data = listOf(NotificationDataEntry("order", id)),
        )::encodeWire,
    )

    @Before
    fun setUp() {
        app = RuntimeEnvironment.getApplication()
        resetNotificationState(app)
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
    fun registersMethodAndEventChannels() {
        assertEquals("io.github.nativeview.notifications/host", NotificationsFlutterPlugin.CHANNEL_NAME)
        assertEquals("io.github.nativeview.notifications/events", EventStream.CHANNEL_NAME)
        assertTrue(messenger.handlers.containsKey(NotificationsFlutterPlugin.CHANNEL_NAME))
        assertTrue(messenger.handlers.containsKey(EventStream.CHANNEL_NAME))
        plugin.onDetachedFromEngine(binding)
        assertTrue(messenger.handlers.isEmpty())
        assertNvError(WireCodec.ModStatus.NULL_HANDLE, invoke("checkPermission"))
        plugin.onAttachedToEngine(binding)
    }

    @Test
    fun capabilitiesReportAndroidFeatureSetAsWire() {
        val caps = decode(ok("capabilities"), NotificationsCapabilities::decodeWire)
        assertTrue(caps.supportsScheduling && caps.supportsRepeatingSchedule)
        assertTrue(caps.supportsActionButtons && caps.supportsInlineReply)
        assertTrue(caps.supportsChannels && caps.supportsAppBadge && caps.supportsForegroundPolicy)
        assertFalse("no push transport installed", caps.supportsRemotePush)
        assertEquals(PushTransportKind.None, caps.pushTransport)
        assertEquals(NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS, caps.maxActions)

        NativeNotificationsHost.setPushTokenProvider(FakePushProvider(PushTransportKind.Fcm.rawValue))
        val withPush = decode(ok("capabilities"), NotificationsCapabilities::decodeWire)
        assertTrue(withPush.supportsRemotePush && withPush.supportsSilentPush)
        assertEquals(PushTransportKind.Fcm, withPush.pushTransport)
    }

    @Test
    fun scheduleShowListAndCancelRoundTrip() {
        app.grantPostNotifications()
        assertEquals(NotificationPermission.Granted.rawValue, ok("checkPermission"))
        val nm = app.notificationManager()

        ok(
            "scheduleOrShow",
            request(
                "chat-1",
                actions = listOf(
                    NotificationAction("open", "Open", NotificationActionKind.Button, foreground = true),
                    NotificationAction("reply", "Reply", NotificationActionKind.TextInput, inputPlaceholder = "Message", submitLabel = "Send"),
                ),
            ),
        )
        val posted = app.posted("chat-1")!!
        assertEquals(2, posted.actions.size)
        assertEquals("Reply", posted.actions[1].title.toString())
        assertNotNull("text input action carries a RemoteInput", posted.actions[1].remoteInputs)
        assertEquals(
            "reply",
            shadowOf(posted.actions[1].actionIntent).savedIntent.getStringExtra(NotificationActionReceiver.EXTRA_ACTION_ID),
        )

        // Delayed and weekly-repeating schedules are pending, not posted.
        ok("scheduleOrShow", request("later", trigger = NotificationTrigger(NotificationTriggerKind.DelaySeconds, valueI64 = 3600)))
        ok(
            "scheduleOrShow",
            request("weekly", trigger = NotificationTrigger(NotificationTriggerKind.CalendarWeekly, hour = 9, minute = 30, weekday = 1, repeats = true)),
        )
        @Suppress("UNCHECKED_CAST")
        val pending = (ok("listPending") as List<Any?>).map { decode(it, PendingNotificationInfo::decodeWire) }
        assertEquals(listOf("later", "weekly"), pending.map { it.id })
        assertTrue(pending.single { it.id == "weekly" }.repeats)
        assertTrue(pending.all { (it.nextFireUnixMs ?: 0L) > System.currentTimeMillis() })
        assertEquals(listOf("chat-1"), ok("listDelivered"))

        ok("cancelNotification", "later")
        @Suppress("UNCHECKED_CAST")
        assertEquals(1, (ok("listPending") as List<Any?>).size)
        ok("cancelAll")
        assertEquals(0, shadowOf(nm).allNotifications.size)
        assertEquals(emptyList<Any?>(), ok("listPending"))
        assertEquals(emptyList<String>(), ok("listDelivered"))

        ok("scheduleOrShow", encodeWire(NotificationRequest(id = "pkg-1", title = "Pkg", body = "Body")::encodeWire))
        assertEquals(listOf("pkg-1"), ok("listDelivered"))
        ok("cancelAllPackage")
        assertEquals(0, shadowOf(nm).allNotifications.size)
        assertEquals(emptyList<String>(), ok("listDelivered"))
    }

    @Test
    fun channelsUpsertSanitizeDeleteAndGateRequests() {
        app.grantPostNotifications()
        val nm = app.notificationManager()
        ok(
            "upsertChannel",
            encodeWire(
                NotificationChannelSpec(
                    id = "orders",
                    name = "Orders\u202E\n",
                    description = "Order\tupdates\u0007",
                    urgency = NotificationUrgency.Critical,
                    vibration = true,
                    showBadge = true,
                )::encodeWire,
            ),
        )
        val channel = nm.getNotificationChannel("orders")!!
        assertEquals("Orders", channel.name.toString())
        assertEquals("Orderupdates", channel.description)
        assertEquals(NotificationManager.IMPORTANCE_HIGH, channel.importance)

        ok("scheduleOrShow", request("o-1", channelId = "orders"))
        assertEquals("orders", app.posted("o-1")!!.channelId)
        assertNvError(WireCodec.ModStatus.NOT_FOUND, invoke("scheduleOrShow", request("o-2", channelId = "missing")))

        ok("deleteChannel", "orders")
        assertNull(nm.getNotificationChannel("orders"))
        assertNvError(WireCodec.ModStatus.INVALID_ARG, invoke("deleteChannel", "has space"))
        assertNvError(WireCodec.ModStatus.INVALID_ARG, invoke("upsertChannel", encodeWire(NotificationChannelSpec(id = "x", name = " \u200B ")::encodeWire)))
    }

    @Test
    fun badgeCountParsesExactIntegersOnly() {
        app.grantPostNotifications()
        val host = NativeNotificationsHost(app)
        ok("setBadgeCount", 7)
        assertEquals(7, host.badgeCount())
        ok("setBadgeCount", null)
        assertEquals(0, host.badgeCount())
        ok("setBadgeCount", 0xFFFF_FFFFL)
        assertEquals("u32 max saturates to the largest Android badge", Int.MAX_VALUE, host.badgeCount())
        for (bad in listOf<Any>(-1, 0x1_0000_0000L, 2.5, 3.0, true, "3", Long.MIN_VALUE)) {
            assertNvError(WireCodec.ModStatus.INVALID_ARG, invoke("setBadgeCount", bad))
        }
        assertEquals(Int.MAX_VALUE, host.badgeCount())
    }

    @Test
    fun foregroundPresentationDecodesWire() {
        ok("setForegroundPresentation", encodeWire(ForegroundPresentation(showBanner = false, playSound = false, updateBadge = true, addToList = true)::encodeWire))
        ok("setForegroundPresentation", encodeWire(ForegroundPresentation(true, true, true, true)::encodeWire))
        assertNvError(WireCodec.ModStatus.CODEC, invoke("setForegroundPresentation", byteArrayOf(1, 2, 3)))
        assertNvError(WireCodec.ModStatus.CODEC, invoke("setForegroundPresentation", byteArrayOf(1, 1, 1, 1, 0)))
        assertNvError(WireCodec.ModStatus.CODEC, invoke("setForegroundPresentation", byteArrayOf(2, 0, 0, 0)))
    }

    @Test
    fun malformedPayloadsAndPolicyViolationsAreRejected() {
        app.grantPostNotifications()
        val valid = request("ok")
        assertNvError(WireCodec.ModStatus.CODEC, invoke("scheduleOrShow", mapOf("id" to "ok", "title" to "Hi")))
        assertNvError(WireCodec.ModStatus.CODEC, invoke("scheduleOrShow", null))
        assertNvError(WireCodec.ModStatus.CODEC, invoke("scheduleOrShow", valid.copyOf(valid.size - 1)))
        assertNvError(WireCodec.ModStatus.CODEC, invoke("scheduleOrShow", valid + 0))
        assertNvError(WireCodec.ModStatus.INVALID_ARG, invoke("scheduleOrShow", request("has space")))
        assertNvError(WireCodec.ModStatus.INVALID_ARG, invoke("scheduleOrShow", request("ok", title = "  \u200B ")))
        assertNvError(
            WireCodec.ModStatus.INVALID_ARG,
            invoke("scheduleOrShow", request("ok", actions = (0..NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS).map { NotificationAction("a$it", "A$it") })),
        )
        assertNvError(
            WireCodec.ModStatus.INVALID_ARG,
            invoke("scheduleOrShow", request("ok", actions = listOf(NotificationAction("dup", "One"), NotificationAction("dup", "Two")))),
        )
        assertNvError(
            WireCodec.ModStatus.INVALID_ARG,
            invoke("scheduleOrShow", request("ok", trigger = NotificationTrigger(NotificationTriggerKind.CalendarDaily, hour = 24))),
        )
        assertNvError(WireCodec.ModStatus.INVALID_ARG, invoke("cancelNotification", ""))
        assertNvError(WireCodec.ModStatus.INVALID_ARG, invoke("cancelNotification", 123))
        assertNvError(WireCodec.ModStatus.CODEC, invoke("registerPush", "config"))
        assertTrue(invoke("nonExistentMethod").notImplementedCalled)
        assertTrue("valid payload still accepted", invoke("scheduleOrShow", valid).successCalled)
    }

    @Test
    fun scheduleWithoutPermissionIsDenied() {
        assertEquals(NotificationPermission.NotDetermined.rawValue, ok("checkPermission"))
        assertNvError(WireCodec.ModStatus.PERMISSION_DENIED, invoke("scheduleOrShow", request("blocked")))
    }

    @Test
    fun pushRegistrationRoundTripsThroughProvider() {
        assertNvError(WireCodec.ModStatus.UNSUPPORTED, invoke("registerPush", encodeWire(PushRegisterConfig()::encodeWire)))
        assertNull(ok("currentPushRegistration"))

        val provider = FakePushProvider(PushTransportKind.Fcm.rawValue, nextToken = "fcm-token-1")
        NativeNotificationsHost.setPushTokenProvider(provider)
        val reg = decode(ok("registerPush", encodeWire(PushRegisterConfig()::encodeWire)), PushRegistration::decodeWire)
        assertEquals(PushRegistration(transport = PushTransportKind.Fcm, token = "fcm-token-1"), reg)
        assertArrayEquals(encodeWire(reg::encodeWire), ok("currentPushRegistration") as ByteArray)

        ok("unregisterPush")
        assertNull(ok("currentPushRegistration"))

        provider.nextStatus = NativeNotificationsHost.STATUS_IO_ERROR
        assertNvError(WireCodec.ModStatus.IO_ERROR, invoke("registerPush", encodeWire(PushRegisterConfig()::encodeWire)))
        assertNvError(WireCodec.ModStatus.IO_ERROR, invoke("unregisterPush"))
        provider.nextStatus = NativeNotificationsHost.STATUS_OK
        provider.nextToken = "bad token\u0000"
        assertNvError(WireCodec.ModStatus.INVALID_ARG, invoke("registerPush", encodeWire(PushRegisterConfig()::encodeWire)))
        assertNvError(
            WireCodec.ModStatus.INVALID_ARG,
            invoke("registerPush", encodeWire(PushRegisterConfig(serviceWorkerPath = "javascript:alert(1)")::encodeWire)),
        )
    }

    @Test
    @Config(sdk = [Build.VERSION_CODES.S_V2])
    fun preApi33PermissionRequestCompletesWithoutActivity() {
        val res = invoke("requestPermission")
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(1, res.replyCount)
        assertEquals(NotificationPermission.Granted.rawValue, res.successValue)
    }
}
