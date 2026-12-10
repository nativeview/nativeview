package io.github.nativeview.notifications.flutter

import android.Manifest
import android.app.Activity
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Looper
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.embedding.engine.plugins.activity.ActivityPluginBinding
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.plugin.common.PluginRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.notifications.NativeNotificationsHost
import io.github.nativeview.notifications.NotificationActionReceiver
import io.github.nativeview.notifications.generated.NvNotificationsPolicy
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.nio.ByteBuffer

private class NoopBinaryMessenger : BinaryMessenger {
    val registeredChannels = HashSet<String>()

    override fun send(channel: String, message: ByteBuffer?) {}

    override fun send(channel: String, message: ByteBuffer?, callback: BinaryMessenger.BinaryReply?) {
        callback?.reply(null)
    }

    override fun setMessageHandler(channel: String, handler: BinaryMessenger.BinaryMessageHandler?) {
        if (handler == null) registeredChannels.remove(channel) else registeredChannels.add(channel)
    }
}

private class RecordingResult : MethodChannel.Result {
    var successCalled = false
    var successValue: Any? = null
    var errorCode: String? = null
    var errorMessage: String? = null
    var notImplementedCalled = false
    var replyCount = 0

    override fun success(result: Any?) {
        replyCount++
        successCalled = true
        successValue = result
    }

    override fun error(errorCode: String, errorMessage: String?, errorDetails: Any?) {
        replyCount++
        this.errorCode = errorCode
        this.errorMessage = errorMessage
    }

    override fun notImplemented() {
        replyCount++
        notImplementedCalled = true
    }
}

private class FakeActivityBinding(private val act: Activity) : ActivityPluginBinding {
    val permListeners = ArrayList<PluginRegistry.RequestPermissionsResultListener>()

    override fun getActivity(): Activity = act
    override fun getLifecycle(): Any = Object()

    override fun addRequestPermissionsResultListener(
        listener: PluginRegistry.RequestPermissionsResultListener,
    ) {
        permListeners.add(listener)
    }

    override fun removeRequestPermissionsResultListener(
        listener: PluginRegistry.RequestPermissionsResultListener,
    ) {
        permListeners.remove(listener)
    }

    override fun addActivityResultListener(listener: PluginRegistry.ActivityResultListener) {}
    override fun removeActivityResultListener(listener: PluginRegistry.ActivityResultListener) {}
    override fun addOnNewIntentListener(listener: PluginRegistry.NewIntentListener) {}
    override fun removeOnNewIntentListener(listener: PluginRegistry.NewIntentListener) {}
    override fun addOnUserLeaveHintListener(listener: PluginRegistry.UserLeaveHintListener) {}
    override fun removeOnUserLeaveHintListener(listener: PluginRegistry.UserLeaveHintListener) {}
    override fun addOnWindowFocusChangedListener(listener: PluginRegistry.WindowFocusChangedListener) {}
    override fun removeOnWindowFocusChangedListener(listener: PluginRegistry.WindowFocusChangedListener) {}
    override fun addOnSaveStateListener(listener: ActivityPluginBinding.OnSaveInstanceStateListener) {}
    override fun removeOnSaveStateListener(listener: ActivityPluginBinding.OnSaveInstanceStateListener) {}
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NotificationsFlutterPluginTest {
    private lateinit var context: Context
    private lateinit var messenger: NoopBinaryMessenger
    private lateinit var binding: FlutterPlugin.FlutterPluginBinding
    private lateinit var plugin: NotificationsFlutterPlugin

    private fun makeBinding(ctx: Context, binMessenger: BinaryMessenger): FlutterPlugin.FlutterPluginBinding {
        val ctor = FlutterPlugin.FlutterPluginBinding::class.java.constructors.first { it.parameterCount == 7 }
        return ctor.newInstance(ctx, null, binMessenger, null, null, null, null) as FlutterPlugin.FlutterPluginBinding
    }

    private fun invoke(
        method: String,
        args: Map<String, Any?>? = null,
        target: NotificationsFlutterPlugin = plugin,
    ): RecordingResult {
        val res = RecordingResult()
        target.onMethodCall(MethodCall(method, args), res)
        return res
    }

    @Before
    fun setUp() {
        NativeNotificationsHost.clearPendingEvents()
        context = RuntimeEnvironment.getApplication()
        messenger = NoopBinaryMessenger()
        binding = makeBinding(context, messenger)
        plugin = NotificationsFlutterPlugin()
        plugin.onAttachedToEngine(binding)
    }

    @After
    fun tearDown() {
        plugin.onDetachedFromEngine(binding)
        NativeNotificationsHost.clearPendingEvents()
    }

    @Test
    fun channelRegistrationScheduleCancelAndPollEventsRoundtrip() {
        assertEquals("io.github.nativeview.notifications/host", NotificationsFlutterPlugin.CHANNEL_NAME)
        assertTrue(messenger.registeredChannels.contains(NotificationsFlutterPlugin.CHANNEL_NAME))

        // Grant POST_NOTIFICATIONS on API 34.
        shadowOf(RuntimeEnvironment.getApplication()).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        val checkRes = invoke("checkPermission")
        assertTrue(checkRes.successCalled)
        assertEquals(NativeNotificationsHost.PERM_GRANTED, checkRes.successValue)

        // Schedule with actions, subtitle, tag, urgency.
        val showRes = invoke(
            "scheduleOrShow",
            mapOf(
                "id" to "build-1",
                "title" to "Build Ready",
                "body" to "All green",
                "subtitle" to "CI",
                "tag" to "builds",
                "urgency" to NativeNotificationsHost.URGENCY_CRITICAL,
                "silent" to false,
                "actions" to listOf(
                    mapOf("id" to "open", "label" to "Open", "kind" to 0, "foreground" to true),
                    mapOf(
                        "id" to "reply",
                        "label" to "Reply",
                        "kind" to 1,
                        "destructive" to false,
                        "inputPlaceholder" to "Message",
                        "submitLabel" to "Send",
                    ),
                ),
            ),
        )
        assertTrue(showRes.successCalled)
        val nm = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        val shadowNm = shadowOf(nm)
        assertEquals(1, shadowNm.allNotifications.size)
        val postedActions = shadowNm.allNotifications.first().actions
        assertEquals(2, postedActions.size)
        assertEquals("Reply", postedActions[1].title.toString())
        assertEquals(
            "reply",
            shadowOf(postedActions[1].actionIntent).savedIntent
                .getStringExtra(NotificationActionReceiver.EXTRA_ACTION_ID),
        )

        // Replace same id keeps single active notification.
        assertTrue(
            invoke(
                "scheduleOrShow",
                mapOf(
                    "id" to "build-1",
                    "title" to "Build Updated",
                    "body" to "v2",
                    "urgency" to NativeNotificationsHost.URGENCY_LOW,
                    "silent" to true,
                    "actions" to emptyList<Map<String, Any?>>(),
                ),
            ).successCalled,
        )
        assertEquals(1, shadowNm.allNotifications.size)

        // Add second notification, cancel first, then cancelAll.
        assertTrue(
            invoke(
                "scheduleOrShow",
                mapOf("id" to "build-2", "title" to "Second", "body" to "Body 2"),
            ).successCalled,
        )
        assertEquals(2, shadowNm.allNotifications.size)

        assertTrue(invoke("cancelNotification", mapOf("id" to "build-1")).successCalled)
        assertEquals(1, shadowNm.allNotifications.size)

        assertTrue(invoke("cancelAll").successCalled)
        assertEquals(0, shadowNm.allNotifications.size)

        // Dispatch real NotificationActionReceiver click + dismiss broadcasts and poll atomically.
        val receiver = NotificationActionReceiver()
        receiver.onReceive(
            context,
            Intent(NotificationActionReceiver.ACTION_CLICKED).apply {
                putExtra(NotificationActionReceiver.EXTRA_ID, "build-1")
                putExtra(NotificationActionReceiver.EXTRA_ACTION_ID, "reply")
                putExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, 1)
            },
        )
        receiver.onReceive(
            context,
            Intent(NotificationActionReceiver.ACTION_DISMISSED).apply {
                putExtra(NotificationActionReceiver.EXTRA_ID, "build-2")
            },
        )

        val pollRes = invoke("pollEvents")
        assertTrue(pollRes.successCalled)
        @Suppress("UNCHECKED_CAST")
        val events = pollRes.successValue as List<Map<String, Any?>>
        assertEquals(2, events.size)
        assertEquals(NativeNotificationsHost.EVENT_CLICKED, events[0]["kind"])
        assertEquals("build-1", events[0]["id"])
        assertEquals(1, events[0]["actionIndex"])
        assertEquals("reply", events[0]["actionId"])
        assertEquals(NativeNotificationsHost.EVENT_DISMISSED, events[1]["kind"])
        assertEquals("build-2", events[1]["id"])
        assertNull(events[1]["actionIndex"])
        assertFalse(events[1].containsKey("actionId"))

        @Suppress("UNCHECKED_CAST")
        val secondPoll = invoke("pollEvents").successValue as List<Map<String, Any?>>
        assertTrue(secondPoll.isEmpty())
    }

    @Test
    fun api34PermissionDeniedAndActivityRequestPermissionFlow() {
        // Without POST_NOTIFICATIONS granted on API 34: checkPermission is NOT_DETERMINED,
        // scheduleOrShow returns NV_-3, requestPermission without Activity returns NV_-2 (single reply).
        assertEquals(NativeNotificationsHost.PERM_NOT_DETERMINED, invoke("checkPermission").successValue)
        assertEquals(
            "NV_${WireCodec.ModStatus.PERMISSION_DENIED.code}",
            invoke("scheduleOrShow", mapOf("id" to "blocked", "title" to "Blocked", "body" to "No perm")).errorCode,
        )
        val noActRes = invoke("requestPermission")
        assertEquals(1, noActRes.replyCount)
        assertEquals("NV_${WireCodec.ModStatus.UNSUPPORTED.code}", noActRes.errorCode)

        // Attach an Activity and complete the runtime POST_NOTIFICATIONS request via callback.
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val actBinding = FakeActivityBinding(activity)
        plugin.onAttachedToActivity(actBinding)
        assertEquals(1, actBinding.permListeners.size)

        val reqRes = invoke("requestPermission")
        assertEquals(0, reqRes.replyCount) // awaiting user response

        val reqInfo = shadowOf(activity).lastRequestedPermission
        shadowOf(RuntimeEnvironment.getApplication()).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        assertTrue(
            plugin.onRequestPermissionsResult(
                reqInfo.requestCode,
                arrayOf(Manifest.permission.POST_NOTIFICATIONS),
                intArrayOf(PackageManager.PERMISSION_GRANTED),
            ),
        )
        assertEquals(1, reqRes.replyCount)
        assertTrue(reqRes.successCalled)
        assertEquals(NativeNotificationsHost.PERM_GRANTED, reqRes.successValue)

        plugin.onDetachedFromActivity()
        assertTrue(actBinding.permListeners.isEmpty())
    }

    @Test
    @Config(sdk = [Build.VERSION_CODES.S_V2])
    fun preApi33RequestPermissionCompletesSynchronouslyWithoutActivity() {
        val reqRes = invoke("requestPermission")
        assertEquals(1, reqRes.replyCount)
        assertTrue(reqRes.successCalled)
        assertEquals(NativeNotificationsHost.PERM_GRANTED, reqRes.successValue)
    }

    @Test
    fun policyValidationMalformedArgsDetachedAndUnknownMethodErrors() {
        shadowOf(RuntimeEnvironment.getApplication()).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)

        // Policy bounds from NvNotificationsPolicy.
        val oversizedId = "a".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_ID_BYTES + 1)
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("scheduleOrShow", mapOf("id" to oversizedId, "title" to "Hi")).errorCode,
        )
        val tooManyActions = (0..NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS).map {
            mapOf("id" to "act-$it", "label" to "Act$it")
        }
        val invalidActionArgs: List<Any?> = listOf(
            tooManyActions,
            "not-a-list",
            listOf("Open"),
            listOf(mapOf("label" to "Missing id")),
            listOf(mapOf("id" to "missing-label")),
            listOf(mapOf("id" to "has space", "label" to "Open")),
            listOf(mapOf("id" to "", "label" to "Open")),
            listOf(mapOf("id" to "x".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_ACTION_ID_BYTES + 1), "label" to "Open")),
            listOf(mapOf("id" to "dup", "label" to "One"), mapOf("id" to "dup", "label" to "Two")),
            listOf(mapOf("id" to "blank", "label" to "  \u200B ")),
            listOf(mapOf("id" to "k", "label" to "Open", "kind" to 7)),
            listOf(mapOf("id" to "k", "label" to "Open", "kind" to "button")),
            listOf(mapOf("id" to "k", "label" to "Open", "destructive" to "yes")),
            listOf(mapOf("id" to "k", "label" to "Open", "inputPlaceholder" to "Type")),
            listOf(mapOf("id" to "k", "label" to "Open", "kind" to 1, "submitLabel" to 5)),
        )
        for (actions in invalidActionArgs) {
            assertEquals(
                "invalid actions $actions must be rejected",
                "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
                invoke(
                    "scheduleOrShow",
                    mapOf("id" to "ok", "title" to "Hi", "actions" to actions),
                ).errorCode,
            )
        }
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("scheduleOrShow", mapOf("id" to "has space", "title" to "Hi")).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("scheduleOrShow", mapOf("id" to "ok", "title" to "  \u200B  ")).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("scheduleOrShow", mapOf("id" to "ok", "title" to "Hi", "body" to "bad\u0000body")).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("scheduleOrShow", mapOf("id" to "ok", "title" to "Hi", "urgency" to 99)).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("scheduleOrShow", mapOf("id" to "ok", "title" to "Hi", "silent" to "yes")).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("cancelNotification", mapOf("id" to "")).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("cancelNotification", mapOf("id" to 123)).errorCode,
        )

        // Unknown method -> notImplemented.
        assertTrue(invoke("nonExistentMethod").notImplementedCalled)

        // Unattached plugin -> NV_-10.
        val unattached = NotificationsFlutterPlugin()
        assertEquals(
            "NV_${WireCodec.ModStatus.NULL_HANDLE.code}",
            invoke("checkPermission", target = unattached).errorCode,
        )

        // Detached plugin -> unregisters channel & returns NV_-10.
        plugin.onDetachedFromEngine(binding)
        assertFalse(messenger.registeredChannels.contains(NotificationsFlutterPlugin.CHANNEL_NAME))
        assertEquals(
            "NV_${WireCodec.ModStatus.NULL_HANDLE.code}",
            invoke("checkPermission").errorCode,
        )
    }

    @Test
    fun inFlightRequestPermissionHandlesActivityDetachConfigChangesEngineDetachAndThrowsWithoutDoubleReply() {
        // 1. onDetachedFromActivity() fails in-flight requestPermission with NV_-6 and suppresses late result.
        val act1 = Robolectric.buildActivity(Activity::class.java).setup().get()
        val bind1 = FakeActivityBinding(act1)
        plugin.onAttachedToActivity(bind1)

        val detachActRes = invoke("requestPermission")
        assertEquals(0, detachActRes.replyCount)
        val req1 = shadowOf(act1).lastRequestedPermission
        plugin.onDetachedFromActivity()
        assertEquals(1, detachActRes.replyCount)
        assertEquals("NV_${WireCodec.ModStatus.CANCELLED.code}", detachActRes.errorCode)

        // Late OS result must be ignored (no double reply).
        assertFalse(
            plugin.onRequestPermissionsResult(
                req1.requestCode,
                arrayOf(Manifest.permission.POST_NOTIFICATIONS),
                intArrayOf(PackageManager.PERMISSION_GRANTED),
            ),
        )
        assertEquals(1, detachActRes.replyCount)

        // 2. onDetachedFromActivityForConfigChanges() preserves in-flight request across rotation.
        val act2 = Robolectric.buildActivity(Activity::class.java).setup().get()
        val bind2 = FakeActivityBinding(act2)
        plugin.onAttachedToActivity(bind2)

        val configRes = invoke("requestPermission")
        assertEquals(0, configRes.replyCount)
        val req2 = shadowOf(act2).lastRequestedPermission
        plugin.onDetachedFromActivityForConfigChanges()
        assertEquals(0, configRes.replyCount)

        val act2New = Robolectric.buildActivity(Activity::class.java).setup().get()
        val bind2New = FakeActivityBinding(act2New)
        plugin.onReattachedToActivityForConfigChanges(bind2New)

        shadowOf(RuntimeEnvironment.getApplication()).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        // Dispatch callback from a background thread to verify main-looper marshalling.
        val bg = Thread {
            plugin.onRequestPermissionsResult(
                req2.requestCode,
                arrayOf(Manifest.permission.POST_NOTIFICATIONS),
                intArrayOf(PackageManager.PERMISSION_GRANTED),
            )
        }
        bg.start()
        bg.join()
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(1, configRes.replyCount)
        assertTrue(configRes.successCalled)
        assertEquals(NativeNotificationsHost.PERM_GRANTED, configRes.successValue)
        plugin.onDetachedFromActivity()

        // 3. Throwing Activity.requestPermissions replies exactly ONCE with NV_-8 (no double reply).
        shadowOf(RuntimeEnvironment.getApplication()).denyPermissions(Manifest.permission.POST_NOTIFICATIONS)
        val throwingActivity = object : Activity() {
            override fun startActivityForResult(intent: Intent, requestCode: Int) {
                throw IllegalStateException("boom")
            }
            override fun startActivityForResult(
                intent: Intent,
                requestCode: Int,
                options: android.os.Bundle?,
            ) {
                throw IllegalStateException("boom")
            }
        }
        plugin.onAttachedToActivity(FakeActivityBinding(throwingActivity))
        val errRes = invoke("requestPermission")
        assertEquals(1, errRes.replyCount)
        assertEquals("NV_${WireCodec.ModStatus.INTERNAL_ERROR.code}", errRes.errorCode)
        plugin.onDetachedFromActivity()

        // 4. onDetachedFromEngine() fails in-flight requestPermission once with NV_-10.
        val act3 = Robolectric.buildActivity(Activity::class.java).setup().get()
        plugin.onAttachedToActivity(FakeActivityBinding(act3))
        val engineDetachRes = invoke("requestPermission")
        assertEquals(0, engineDetachRes.replyCount)
        val req3 = shadowOf(act3).lastRequestedPermission
        plugin.onDetachedFromEngine(binding)
        assertEquals(1, engineDetachRes.replyCount)
        assertEquals("NV_${WireCodec.ModStatus.NULL_HANDLE.code}", engineDetachRes.errorCode)
        assertFalse(
            plugin.onRequestPermissionsResult(
                req3.requestCode,
                arrayOf(Manifest.permission.POST_NOTIFICATIONS),
                intArrayOf(PackageManager.PERMISSION_GRANTED),
            ),
        )
        assertEquals(1, engineDetachRes.replyCount)
    }

    @Test
    fun manifestDeclaresPostNotificationsPermissionAndActionReceiver() {
        val pm = context.packageManager
        val pkgInfo = pm.getPackageInfo(
            context.packageName,
            PackageManager.GET_PERMISSIONS or PackageManager.GET_RECEIVERS,
        )
        assertTrue(
            "POST_NOTIFICATIONS must be declared in Flutter Android manifest",
            pkgInfo.requestedPermissions?.contains(Manifest.permission.POST_NOTIFICATIONS) == true,
        )
        assertTrue(
            "NotificationActionReceiver must be declared in Flutter Android manifest",
            pkgInfo.receivers?.any {
                it.name == NotificationActionReceiver::class.java.name && !it.exported
            } == true,
        )
    }
}
