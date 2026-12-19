package io.github.nativeview.notifications

import android.Manifest
import android.app.Activity
import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import org.junit.Assert.assertEquals
import org.robolectric.Shadows

/** Resets every piece of process-wide notifications state that outlives one Robolectric test. */
internal fun resetNotificationState(ctx: Context) {
    NativeNotificationsHost.clearPendingEvents()
    NativeNotificationsHost.setPushTokenProvider(null)
    NotificationPoster.setPresentation(NotificationPoster.PRESENT_ALL)
    for (name in listOf("nv_notifications_prefs", "nv_notifications_push", "nv_notifications_launch")) {
        ctx.getSharedPreferences(name, Context.MODE_PRIVATE).edit().clear().commit()
    }
    NotificationScheduleStore.save(ctx, emptyList())
    NotificationLiveStore.clear(ctx)
    NotificationLivePlatform.resetForTest()
}

internal fun Application.notificationManager(): NotificationManager =
    getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

internal fun Application.grantPostNotifications() {
    Shadows.shadowOf(this).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
    Shadows.shadowOf(notificationManager()).setNotificationsEnabled(true)
}

internal fun Application.posted(id: String): Notification? =
    Shadows.shadowOf(notificationManager()).getNotification(id, NativeNotificationsHost.stableNotificationId(id))

/** Registers a MAIN/LAUNCHER Activity so `getLaunchIntentForPackage` resolves like a real app. */
internal fun Application.registerLauncherActivity(): ComponentName {
    val component = ComponentName(packageName, Activity::class.java.name)
    val pm = Shadows.shadowOf(packageManager)
    pm.addActivityIfNotPresent(component)
    pm.addIntentFilterForActivity(
        component,
        IntentFilter(Intent.ACTION_MAIN).apply { addCategory(Intent.CATEGORY_LAUNCHER) },
    )
    return component
}

internal fun assertDirectError(expected: WireCodec.ModStatus, block: () -> Unit) {
    var got = 0
    try {
        block()
    } catch (e: DirectException) {
        got = e.statusCode()
    }
    assertEquals(expected.code, got)
}

/** Scriptable [PushTokenProvider]: completes synchronously or holds callbacks for later. */
internal class FakePushProvider(
    private val transport: Int,
    var nextToken: String? = "token-1",
    var nextStatus: Int = NativeNotificationsHost.STATUS_OK,
    var deferred: Boolean = false,
) : PushTokenProvider {
    val pendingRegisters = ArrayList<PushTokenProvider.Callback>()
    var registerCalls = 0
    var unregisterCalls = 0

    override fun getTransportKind(): Int = transport

    override fun registerToken(callback: PushTokenProvider.Callback) {
        registerCalls++
        if (deferred) pendingRegisters.add(callback) else callback.onComplete(nextStatus, nextToken)
    }

    override fun unregisterToken(callback: PushTokenProvider.Callback) {
        unregisterCalls++
        callback.onComplete(nextStatus, null)
    }
}
