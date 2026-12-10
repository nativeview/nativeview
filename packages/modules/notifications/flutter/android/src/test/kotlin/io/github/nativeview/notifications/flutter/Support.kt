package io.github.nativeview.notifications.flutter

import android.Manifest
import android.app.Activity
import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Looper
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.embedding.engine.plugins.activity.ActivityPluginBinding
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.plugin.common.PluginRegistry
import io.flutter.plugin.common.StandardMethodCodec
import io.github.nativeview.host.WireCodec
import io.github.nativeview.notifications.NativeNotificationsHost
import io.github.nativeview.notifications.PushTokenProvider
import org.junit.Assert.assertEquals
import org.robolectric.Shadows.shadowOf
import java.nio.ByteBuffer

internal fun ByteBuffer.readable(): ByteBuffer = duplicate().also { if (it.position() != 0) it.flip() }

/** Records channel handlers and every message the plugin sends (EventChannel events). */
internal class RecordingMessenger : BinaryMessenger {
    val handlers = HashMap<String, BinaryMessenger.BinaryMessageHandler>()
    val sent = ArrayList<Pair<String, ByteBuffer>>()

    override fun send(channel: String, message: ByteBuffer?) {
        if (message != null) sent.add(channel to message.readable())
    }

    override fun send(channel: String, message: ByteBuffer?, callback: BinaryMessenger.BinaryReply?) {
        send(channel, message)
        callback?.reply(null)
    }

    override fun setMessageHandler(channel: String, handler: BinaryMessenger.BinaryMessageHandler?) {
        if (handler == null) handlers.remove(channel) else handlers[channel] = handler
    }

    /** Sends an EventChannel `listen` / `cancel` request like the Dart side does. */
    fun streamRequest(channel: String, method: String) {
        val handler = handlers.getValue(channel)
        handler.onMessage(StandardMethodCodec.INSTANCE.encodeMethodCall(MethodCall(method, null)).readable()) {}
    }

    /** Decoded success envelopes sent on [channel] (each `[name, payload]`), drained in order. */
    fun drainEvents(channel: String): List<List<Any?>> {
        shadowOf(Looper.getMainLooper()).idle()
        val out = sent.filter { it.first == channel }.map {
            @Suppress("UNCHECKED_CAST")
            StandardMethodCodec.INSTANCE.decodeEnvelope(it.second) as List<Any?>
        }
        sent.removeAll { it.first == channel }
        return out
    }
}

internal class RecordingResult : MethodChannel.Result {
    var successValue: Any? = null
    var successCalled = false
    var errorCode: String? = null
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
    }

    override fun notImplemented() {
        replyCount++
        notImplementedCalled = true
    }
}

internal class FakeActivityBinding(private val act: Activity) : ActivityPluginBinding {
    val permListeners = ArrayList<PluginRegistry.RequestPermissionsResultListener>()
    val intentListeners = ArrayList<PluginRegistry.NewIntentListener>()

    override fun getActivity(): Activity = act
    override fun getLifecycle(): Any = Object()
    override fun addRequestPermissionsResultListener(listener: PluginRegistry.RequestPermissionsResultListener) {
        permListeners.add(listener)
    }
    override fun removeRequestPermissionsResultListener(listener: PluginRegistry.RequestPermissionsResultListener) {
        permListeners.remove(listener)
    }
    override fun addOnNewIntentListener(listener: PluginRegistry.NewIntentListener) {
        intentListeners.add(listener)
    }
    override fun removeOnNewIntentListener(listener: PluginRegistry.NewIntentListener) {
        intentListeners.remove(listener)
    }
    override fun addActivityResultListener(listener: PluginRegistry.ActivityResultListener) {}
    override fun removeActivityResultListener(listener: PluginRegistry.ActivityResultListener) {}
    override fun addOnUserLeaveHintListener(listener: PluginRegistry.UserLeaveHintListener) {}
    override fun removeOnUserLeaveHintListener(listener: PluginRegistry.UserLeaveHintListener) {}
    override fun addOnWindowFocusChangedListener(listener: PluginRegistry.WindowFocusChangedListener) {}
    override fun removeOnWindowFocusChangedListener(listener: PluginRegistry.WindowFocusChangedListener) {}
    override fun addOnSaveStateListener(listener: ActivityPluginBinding.OnSaveInstanceStateListener) {}
    override fun removeOnSaveStateListener(listener: ActivityPluginBinding.OnSaveInstanceStateListener) {}
}

/** Scriptable push transport completing synchronously; taps carrying `msg` open that message. */
internal class FakePushProvider(
    private val transport: Int,
    var nextToken: String? = "token-1",
    var nextStatus: Int = NativeNotificationsHost.STATUS_OK,
) : PushTokenProvider {
    override fun getTransportKind(): Int = transport
    override fun registerToken(callback: PushTokenProvider.Callback) = callback.onComplete(nextStatus, nextToken)
    override fun unregisterToken(callback: PushTokenProvider.Callback) = callback.onComplete(nextStatus, null)
    override fun handleLaunchIntent(context: Context, intent: Intent): Boolean {
        val msg = intent.getStringExtra("msg") ?: return false
        return NativeNotificationsHost.onRemoteNotificationOpened(context, msg, null, "myapp://push/$msg", mapOf("k" to "v"))
    }
}

internal fun makeBinding(ctx: Context, messenger: BinaryMessenger): FlutterPlugin.FlutterPluginBinding {
    val ctor = FlutterPlugin.FlutterPluginBinding::class.java.constructors.first { it.parameterCount == 7 }
    return ctor.newInstance(ctx, null, messenger, null, null, null, null) as FlutterPlugin.FlutterPluginBinding
}

/** Resets process-wide notification state that outlives one Robolectric test. */
internal fun resetNotificationState(ctx: Context) {
    NativeNotificationsHost.clearPendingEvents()
    NativeNotificationsHost.setPushTokenProvider(null)
    for (name in listOf("nv_notifications_prefs", "nv_notifications_push", "nv_notifications_launch")) {
        ctx.getSharedPreferences(name, Context.MODE_PRIVATE).edit().clear().commit()
    }
}

internal fun Application.notificationManager(): NotificationManager =
    getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

internal fun Application.grantPostNotifications() {
    shadowOf(this).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
    shadowOf(notificationManager()).setNotificationsEnabled(true)
}

internal fun Application.posted(id: String): Notification? =
    shadowOf(notificationManager()).getNotification(id, id.hashCode() and 0x7FFFFFFF)

/** Registers a MAIN/LAUNCHER Activity so notification taps open it like a real app. */
internal fun Application.registerLauncherActivity() {
    val component = ComponentName(packageName, Activity::class.java.name)
    val pm = shadowOf(packageManager)
    pm.addActivityIfNotPresent(component)
    pm.addIntentFilterForActivity(component, IntentFilter(Intent.ACTION_MAIN).apply { addCategory(Intent.CATEGORY_LAUNCHER) })
}

internal fun nvCode(status: WireCodec.ModStatus) = "NV_${status.code}"

internal fun assertNvError(status: WireCodec.ModStatus, result: RecordingResult) {
    assertEquals(1, result.replyCount)
    assertEquals(nvCode(status), result.errorCode)
}

internal inline fun <T> decode(raw: Any?, decode: (WireCodec.Reader) -> T): T {
    val reader = WireCodec.Reader(raw as ByteArray)
    return decode(reader).also { reader.requireEnd() }
}
