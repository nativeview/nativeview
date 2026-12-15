package io.github.nativeview.notifications

import android.Manifest
import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.os.Build
import android.os.Bundle
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.LiveNotification
import io.github.nativeview.hybrid.LivePhase
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.NotificationTrigger
import io.github.nativeview.hybrid.NotificationTriggerKind
import io.github.nativeview.hybrid.NotificationsHostRegistration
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
import java.io.File
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class CancellationScopeTest {
    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val direct = Executor { it.run() }

    private companion object {
        const val WIDGET_TAG = "nv.widgets.live_update"
        const val WIDGET_EXTRA_ACTIVITY_ID = "io.github.nativeview.widgets.EXTRA_ACTIVITY_ID"
    }

    @Before
    fun setUp() {
        resetNotificationState(app)
        Shadows.shadowOf(app).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
    }

    @After
    fun tearDown() {
        resetNotificationState(app)
    }

    private fun postWidgetLiveUpdate(nm: NotificationManager, notifId: Int, activityId: String) {
        val extras = Bundle().apply {
            putString(WIDGET_EXTRA_ACTIVITY_ID, activityId)
        }
        val n = Notification.Builder(app, "nv_live_updates")
            .setSmallIcon(android.R.drawable.ic_dialog_info)
            .setContentTitle("Widget Live Update")
            .setOngoing(true)
            .addExtras(extras)
            .build()
        nm.notify(WIDGET_TAG, notifId, n)
    }

    private fun postUnrelatedPackageNotification(nm: NotificationManager, notifId: Int) {
        val n = Notification.Builder(app, "nv_default")
            .setSmallIcon(android.R.drawable.ic_dialog_info)
            .setContentTitle("Foreground Service")
            .setOngoing(true)
            .build()
        nm.notify(notifId, n)
    }

    @Test
    fun ownerScopedCancelAllPreservesWidgetLiveUpdatesAndUnrelatedNotifications() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val nm = app.notificationManager()
        val shadowNm = Shadows.shadowOf(nm)

        // Post a regular notification, a live notification, and a pending schedule.
        host.scheduleOrShow(
            0L,
            NotificationRequest(id = "notif-regular", title = "Alert", body = "Regular"),
        )
        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "notif-live",
                title = "Delivery",
                body = "ETA 4m",
                live = LiveNotification(phase = LivePhase.Active, rev = 1L),
            ),
        )
        host.scheduleOrShow(
            0L,
            NotificationRequest(
                id = "notif-scheduled",
                title = "Reminder",
                body = "Later",
                trigger = NotificationTrigger(
                    kind = NotificationTriggerKind.DelaySeconds,
                    valueI64 = 300L,
                ),
            ),
        )

        // Post a widget Live Update (distinct tag + EXTRA_ACTIVITY_ID), a worst-case colliding-id
        // widget Live Update, and an unrelated untagged foreground-service notification.
        val widgetNotifId = 0x4E56_0042
        val collidingWidgetNotifId = NativeNotificationsHost.stableNotificationId(WIDGET_TAG)
        val unrelatedNotifId = 9001
        postWidgetLiveUpdate(nm, widgetNotifId, "delivery:order-42")
        postWidgetLiveUpdate(nm, collidingWidgetNotifId, "delivery:order-collide")
        postUnrelatedPackageNotification(nm, unrelatedNotifId)

        // listDelivered returns ONLY nativeview-notifications' own notifications.
        assertEquals(
            setOf("notif-regular", "notif-live"),
            host.listDelivered(0L).toSet(),
        )
        assertEquals(listOf("notif-scheduled"), host.listPending(0L).map { it.id })

        // Owner-scoped cancelAll removes notifications' regular, live, and pending entries
        // while leaving widget Live Updates and unrelated package notifications intact.
        host.cancelAll(0L)

        assertTrue(host.listDelivered(0L).isEmpty())
        assertTrue(host.listPending(0L).isEmpty())
        assertNull(app.posted("notif-regular"))
        assertNull(app.posted("notif-live"))
        assertFalse(File(app.filesDir, NotificationLiveStore.FILE_NAME).exists())

        assertNotNull(
            "widget Live Update must survive owner-scoped notifications cancelAll",
            shadowNm.getNotification(WIDGET_TAG, widgetNotifId),
        )
        assertNotNull(
            "colliding-id widget Live Update must survive owner-scoped notifications cancelAll",
            shadowNm.getNotification(WIDGET_TAG, collidingWidgetNotifId),
        )
        assertNotNull(
            "unrelated package notification must survive owner-scoped notifications cancelAll",
            shadowNm.getNotification(unrelatedNotifId),
        )

        host.dispose()
    }

    @Test
    fun widgetLiveUpdateCancelLeavesNotificationsIntactAndCancelAllPackageClearsBoth() {
        val host = AndroidNotificationsHost(app, mainExecutor = direct)
        val reg = NotificationsHostRegistration(host)
        val nm = app.notificationManager()
        val shadowNm = Shadows.shadowOf(nm)

        host.scheduleOrShow(
            0L,
            NotificationRequest(id = "notif-keep", title = "Keep", body = "Notification"),
        )
        val widgetNotifId1 = 0x4E56_0101
        val widgetNotifId2 = 0x4E56_0102
        val unrelatedNotifId = 9002
        postWidgetLiveUpdate(nm, widgetNotifId1, "ride:1")
        postWidgetLiveUpdate(nm, widgetNotifId2, "ride:2")
        postUnrelatedPackageNotification(nm, unrelatedNotifId)

        // Cancelling a widget Live Update by its own tag leaves notifications intact.
        nm.cancel(WIDGET_TAG, widgetNotifId1)
        assertNull(shadowNm.getNotification(WIDGET_TAG, widgetNotifId1))
        assertNotNull(app.posted("notif-keep"))
        assertEquals(listOf("notif-keep"), host.listDelivered(0L))

        // Explicit package-wide cancelAllPackage clears both notifications and widget Live Updates.
        val wireReader = WireCodec.Reader(reg._nvDispatchCancelAllPackage(0L))
        assertEquals(WireCodec.ModStatus.OK.code, wireReader.readI32())
        wireReader.requireEnd()

        assertTrue(host.listDelivered(0L).isEmpty())
        assertNull(app.posted("notif-keep"))
        assertNull(shadowNm.getNotification(WIDGET_TAG, widgetNotifId2))
        assertNull(shadowNm.getNotification(unrelatedNotifId))
        assertEquals(0, nm.activeNotifications.size)

        host.dispose()
    }
}
