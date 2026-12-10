package io.github.nativeview.notifications.flutter

import android.app.Activity
import android.app.Application
import io.flutter.plugin.common.MethodCall
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.NotificationUrgency
import io.github.nativeview.hybrid.PushRegisterConfig
import io.github.nativeview.hybrid.PushRegistration
import io.github.nativeview.hybrid.PushTransportKind
import io.github.nativeview.notifications.AndroidNotificationsHost
import io.github.nativeview.notifications.NativeNotificationsHost
import io.github.nativeview.notifications.generated.NvNotificationsPolicy
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.util.concurrent.Executor
import java.util.concurrent.RejectedExecutionException

/** Regressions for the Slice 5b adversarial review (reply accounting, badge range, caps, replay). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class HardeningTest {
    private lateinit var app: Application
    private lateinit var messenger: RecordingMessenger
    private val binding by lazy { makeBinding(app, messenger) }

    private fun NotificationsFlutterPlugin.invoke(method: String, args: Any? = null) =
        RecordingResult().also { onMethodCall(MethodCall(method, args), it) }

    private fun idle() = shadowOf(android.os.Looper.getMainLooper()).idle()

    @Before
    fun setUp() {
        app = RuntimeEnvironment.getApplication()
        resetNotificationState(app)
        app.grantPostNotifications()
        messenger = RecordingMessenger()
    }

    @After
    fun tearDown() = resetNotificationState(app)

    @Test
    fun throwingHostStartRepliesOnceAndIsNotFailedAgainOnDetach() {
        // A host whose UI executor rejects work throws out of `requestPermission`.
        val rejecting = Executor { throw RejectedExecutionException("ui executor gone") }
        val plugin = NotificationsFlutterPlugin { ctx, _ -> AndroidNotificationsHost(ctx, mainExecutor = rejecting) }
        plugin.onAttachedToEngine(binding)
        val res = plugin.invoke("requestPermission")
        idle()
        assertNvError(WireCodec.ModStatus.INTERNAL_ERROR, res)
        plugin.onDetachedFromEngine(binding)
        idle()
        assertEquals("teardown must not reply a second time", 1, res.replyCount)
    }

    @Test
    fun engineDetachWithoutActivityDetachReleasesBindingListeners() {
        val plugin = NotificationsFlutterPlugin()
        plugin.onAttachedToEngine(binding)
        val actBinding = FakeActivityBinding(Robolectric.buildActivity(Activity::class.java).setup().get())
        plugin.onAttachedToActivity(actBinding)
        assertEquals(1, actBinding.permListeners.size)
        plugin.onDetachedFromEngine(binding)
        assertTrue(actBinding.permListeners.isEmpty() && actBinding.intentListeners.isEmpty())
    }

    @Test
    fun u32BadgeAboveIntMaxSaturatesInsteadOfFailing() {
        val plugin = NotificationsFlutterPlugin().also { it.onAttachedToEngine(binding) }
        val request = NotificationRequest(
            id = "b-1",
            title = "Badge",
            urgency = NotificationUrgency.Normal,
            badge = 0xFFFF_FFFF.toInt(),
        )
        val res = plugin.invoke("scheduleOrShow", encodeWire(request::encodeWire))
        assertTrue("u32::MAX badge must post, got ${res.errorCode}", res.successCalled)
        assertEquals(Int.MAX_VALUE, NativeNotificationsHost(app).badgeCount())
        assertEquals(Int.MAX_VALUE, app.posted("b-1")!!.number)
        plugin.onDetachedFromEngine(binding)
    }

    @Test
    fun listDeliveredIsCappedAtThePolicyLimit() {
        val plugin = NotificationsFlutterPlugin().also { it.onAttachedToEngine(binding) }
        val cap = NvNotificationsPolicy.MAX_NOTIFICATION_PENDING_LIST
        for (i in 0..cap) {
            val request = NotificationRequest(id = "n-$i", title = "N $i", urgency = NotificationUrgency.Low)
            assertTrue(plugin.invoke("scheduleOrShow", encodeWire(request::encodeWire)).successCalled)
        }
        assertEquals(cap, (plugin.invoke("listDelivered").successValue as List<*>).size)
        plugin.onDetachedFromEngine(binding)
    }

    @Test
    fun listenReplayIsNotRepeatedForTheSameRegistration() {
        val plugin = NotificationsFlutterPlugin().also { it.onAttachedToEngine(binding) }
        NativeNotificationsHost.setPushTokenProvider(FakePushProvider(PushTransportKind.Fcm.rawValue, nextToken = "tok-1"))
        assertTrue(plugin.invoke("registerPush", encodeWire(PushRegisterConfig()::encodeWire)).successCalled)
        messenger.streamRequest(EventStream.CHANNEL_NAME, "listen")
        // The same token reported again (e.g. FCM `onNewToken` racing the replay) is not re-emitted.
        NativeNotificationsHost.onPushTokenRefreshed(app, PushTransportKind.Fcm.rawValue, "tok-1")
        NativeNotificationsHost.onPushTokenRefreshed(app, PushTransportKind.Fcm.rawValue, "tok-2")
        val tokens = messenger.drainEvents(EventStream.CHANNEL_NAME)
            .filter { it[0] == EventStream.EVENT_PUSH_TOKEN_CHANGED }
            .map { decode(it[1], PushRegistration::decodeWire).token }
        assertEquals(listOf("tok-1", "tok-2"), tokens)
        plugin.onDetachedFromEngine(binding)
    }
}
