package io.github.nativeview.notifications.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ForegroundPresentation
import io.github.nativeview.hybrid.NotificationChannelSpec
import io.github.nativeview.hybrid.NotificationEventRecord
import io.github.nativeview.hybrid.NotificationPermission
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.NotificationsCapabilities
import io.github.nativeview.hybrid.NotificationsClient
import io.github.nativeview.hybrid.NotificationsDirectConstants
import io.github.nativeview.hybrid.NotificationsProvider
import io.github.nativeview.hybrid.PendingNotificationInfo
import io.github.nativeview.hybrid.PushMessageRecord
import io.github.nativeview.hybrid.PushRegisterConfig
import io.github.nativeview.hybrid.PushRegistration
import kotlinx.coroutines.runBlocking

private class DemoNotificationsProvider : NotificationsProvider {
    private val delivered = mutableListOf<String>()
    override fun capabilities(surfaceToken: Long): NotificationsCapabilities = NotificationsCapabilities()
    override fun checkPermission(surfaceToken: Long): NotificationPermission = NotificationPermission.Granted
    override fun requestPermission(surfaceToken: Long, requestId: Long, onDone: (Int, NotificationPermission?) -> Unit) {
        onDone(WireCodec.ModStatus.OK.code, NotificationPermission.Granted)
    }
    override fun scheduleOrShow(surfaceToken: Long, request: NotificationRequest) {
        delivered.add(request.id)
    }
    override fun cancelNotification(surfaceToken: Long, id: String) { delivered.remove(id) }
    override fun cancelAll(surfaceToken: Long) { delivered.clear() }
    override fun cancelAllPackage(surfaceToken: Long) { delivered.clear() }
    override fun listPending(surfaceToken: Long): List<PendingNotificationInfo> = emptyList()
    override fun listDelivered(surfaceToken: Long): List<String> = delivered.toList()
    override fun upsertChannel(surfaceToken: Long, channel: NotificationChannelSpec) {}
    override fun deleteChannel(surfaceToken: Long, channelId: String) {}
    override fun setBadgeCount(surfaceToken: Long, count: Int?) {}
    override fun setForegroundPresentation(surfaceToken: Long, policy: ForegroundPresentation) {}
    override fun registerPush(surfaceToken: Long, requestId: Long, config: PushRegisterConfig, onDone: (Int, PushRegistration?) -> Unit) {
        onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
    }
    override fun unregisterPush(surfaceToken: Long, requestId: Long, onDone: (Int) -> Unit) {
        onDone(WireCodec.ModStatus.OK.code)
    }
    override fun currentPushRegistration(surfaceToken: Long): PushRegistration? = null
    override fun pollEvents(surfaceToken: Long): List<NotificationEventRecord> = emptyList()
    override fun pollPushMessages(surfaceToken: Long): List<PushMessageRecord> = emptyList()
}

fun main() = runBlocking {
    NvServiceRegistry.registerProvider(NotificationsDirectConstants.SERVICE_ID, DemoNotificationsProvider())
    try {
        // #region quickstart
        val notifications = NotificationsClient()
        val permission = notifications.requestPermission()
        if (permission == NotificationPermission.Granted) {
            notifications.scheduleOrShow(
                NotificationRequest(
                    id = "sync-done",
                    title = "Sync complete",
                    body = "All files are up to date.",
                ),
            )
        }
        val delivered = notifications.listDelivered()
        // #endregion quickstart

        check(delivered == listOf("sync-done"))
        println("Kotlin NotificationsClient example passed: ${delivered.joinToString()}")
    } finally {
        NvServiceRegistry.clear()
    }
}
