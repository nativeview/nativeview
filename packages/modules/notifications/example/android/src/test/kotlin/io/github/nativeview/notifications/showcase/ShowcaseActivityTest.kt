package io.github.nativeview.notifications.showcase

import android.Manifest
import android.app.Application
import android.app.Notification
import android.app.RemoteInput
import android.app.NotificationManager
import android.app.AlarmManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.os.Looper
import android.view.View
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.TextView
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NotificationEventKind
import io.github.nativeview.hybrid.NotificationPermission
import io.github.nativeview.hybrid.NotificationUrgency
import io.github.nativeview.notifications.NativeNotificationsHost
import io.github.nativeview.notifications.NotificationActionReceiver
import io.github.nativeview.notifications.PushTokenProvider
import io.github.nativeview.notifications.generated.NvNotificationsPolicy
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.util.concurrent.atomic.AtomicReference
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ShowcaseActivityTest {

    @Before
    fun clearPending() {
        NativeNotificationsHost.clearPendingEvents()
        val app = ApplicationProvider.getApplicationContext<Application>()
        app.getSharedPreferences("nv_notifications_launch", Context.MODE_PRIVATE).edit().clear().commit()
    }

    @After
    fun uninstallPushProvider() = NativeNotificationsHost.setPushTokenProvider(null)

    /** Push transport whose taps carry the message id in `msg` (like a background FCM tap). */
    private class TapReportingProvider : PushTokenProvider {
        override fun getTransportKind(): Int = 2
        override fun registerToken(callback: PushTokenProvider.Callback) = callback.onComplete(0, "token")
        override fun unregisterToken(callback: PushTokenProvider.Callback) = callback.onComplete(0, null)
        override fun handleLaunchIntent(context: Context, intent: Intent): Boolean =
            NativeNotificationsHost.onRemoteNotificationOpened(
                context,
                intent.getStringExtra("msg"),
                "order-7",
                "nvshowcase://orders/7",
                mapOf("order" to "7"),
            )
    }

    private fun grantPost(): Application = ApplicationProvider.getApplicationContext<Application>().also {
        shadowOf(it).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
    }

    private fun postedChat(activity: ShowcaseActivity): Notification {
        val nm = activity.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        return shadowOf(nm).getNotification("nv-chat-1", "nv-chat-1".hashCode() and 0x7FFFFFFF)
    }

    private fun findByDesc(activity: ShowcaseActivity, desc: String): View {
        val matches = ArrayList<View>()
        activity.window.decorView.findViewsWithText(matches, desc, View.FIND_VIEWS_WITH_CONTENT_DESCRIPTION)
        assertTrue("Expected view with contentDescription='$desc'", matches.isNotEmpty())
        return matches[0]
    }

    private fun relativeLuminance(color: Int): Double {
        fun channel(c: Int): Double {
            val s = c / 255.0
            return if (s <= 0.03928) s / 12.92 else ((s + 0.055) / 1.055).pow(2.4)
        }
        return 0.2126 * channel(Color.red(color)) +
            0.7152 * channel(Color.green(color)) +
            0.0722 * channel(Color.blue(color))
    }

    private fun contrastRatio(fg: Int, bg: Int): Double {
        val l1 = relativeLuminance(fg)
        val l2 = relativeLuminance(bg)
        return (max(l1, l2) + 0.05) / (min(l1, l2) + 0.05)
    }

    private fun assertReadablePalette(activity: ShowcaseActivity, expectDark: Boolean) {
        assertEquals(expectDark, activity.palette.isDark)

        val root = findByDesc(activity, ShowcaseActivity.TAG_ROOT)
        val rootBg = (root.background as ColorDrawable).color
        assertEquals(activity.palette.rootBg, rootBg)

        val heading = findByDesc(activity, ShowcaseActivity.TAG_HEADING) as TextView
        assertTrue(
            "Heading contrast on root must be >= 4.5",
            contrastRatio(heading.currentTextColor, rootBg) >= 4.5,
        )

        val status = findByDesc(activity, ShowcaseActivity.TAG_STATUS) as TextView
        val cardView = status.parent as View
        val cardBg = (cardView.background as GradientDrawable).color!!.defaultColor
        assertEquals(activity.palette.cardBg, cardBg)
        assertTrue(
            "Status text contrast on card must be >= 4.5",
            contrastRatio(status.currentTextColor, cardBg) >= 4.5,
        )

        val logText = findByDesc(activity, ShowcaseActivity.TAG_LOG) as TextView
        assertTrue(
            "Log text contrast on card must be >= 4.5",
            contrastRatio(logText.currentTextColor, cardBg) >= 4.5,
        )

        val idInput = findByDesc(activity, ShowcaseActivity.TAG_ID_INPUT) as EditText
        val inputBg = (idInput.background as GradientDrawable).color!!.defaultColor
        assertTrue(
            "Input text contrast on input background must be >= 4.5",
            contrastRatio(idInput.currentTextColor, inputBg) >= 4.5,
        )

        val silentCheck = findByDesc(activity, ShowcaseActivity.TAG_SILENT_CHECK) as CheckBox
        assertTrue(
            "CheckBox text contrast on card must be >= 4.5",
            contrastRatio(silentCheck.currentTextColor, cardBg) >= 4.5,
        )

        val postButton = findByDesc(activity, "btn:Post") as Button
        val buttonBg = (postButton.background as GradientDrawable).color!!.defaultColor
        assertTrue(
            "Button text contrast on button background must be >= 4.5",
            contrastRatio(postButton.currentTextColor, buttonBg) >= 4.5,
        )
    }

    @Test
    fun postCancelAndCancelAllOperateThroughNotificationManager() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()
        val nm = shadowOf(activity.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager)

        // API 34 without POST_NOTIFICATIONS granted rejects posting with PERMISSION_DENIED.
        findByDesc(activity, "btn:Post").performClick()
        assertEquals(0, activity.controller.postedCount)
        assertEquals(WireCodec.ModStatus.PERMISSION_DENIED.code, activity.controller.lastErrorStatus)
        assertEquals(0, nm.size())

        // Grant POST_NOTIFICATIONS and verify live post / cancelById / cancelAll.
        shadowOf(app).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        assertEquals(NotificationPermission.Granted, activity.controller.refreshPermission())

        findByDesc(activity, "btn:Post").performClick()
        assertEquals(1, activity.controller.postedCount)
        assertEquals(1, nm.size())

        findByDesc(activity, "btn:Cancel ID").performClick()
        assertEquals(0, nm.size())

        assertTrue(activity.controller.postNotification("demo-a", "A", "Body A"))
        assertTrue(activity.controller.postNotification("demo-b", "B", "Body B"))
        assertEquals(2, nm.size())

        findByDesc(activity, "btn:Cancel All").performClick()
        assertEquals(0, nm.size())
    }

    @Test
    fun actionReceiverBroadcastDeliversClickAndDismissIntoPollEvents() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()
        val receiver = NotificationActionReceiver()

        receiver.onReceive(
            activity,
            Intent(NotificationActionReceiver.ACTION_CLICKED).apply {
                putExtra(NotificationActionReceiver.EXTRA_ID, "nv-demo-1")
                putExtra(NotificationActionReceiver.EXTRA_ACTION_ID, "snooze")
                putExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, 1)
            },
        )
        receiver.onReceive(
            activity,
            Intent(NotificationActionReceiver.ACTION_DISMISSED).apply {
                putExtra(NotificationActionReceiver.EXTRA_ID, "nv-demo-1")
            },
        )

        val drained = activity.controller.pollEvents()
        assertEquals(2, drained.size)
        assertEquals(NotificationEventKind.Clicked, drained[0].kind)
        assertEquals("nv-demo-1", drained[0].id)
        assertEquals(1, drained[0].actionIndex)
        assertEquals("snooze", drained[0].actionId)
        assertEquals(NotificationEventKind.Dismissed, drained[1].kind)
        assertEquals("nv-demo-1", drained[1].id)
        assertNull(drained[1].actionIndex)
        assertNull(drained[1].actionId)
        assertTrue(activity.controller.pushWakeCount >= 2)
    }

    @Test
    fun workerThreadPushEventMarshalsOntoMainThreadWithoutError() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()
        val receiver = NotificationActionReceiver()
        val workerFailure = AtomicReference<Throwable?>(null)

        val worker = Thread {
            try {
                receiver.onReceive(
                    activity,
                    Intent(NotificationActionReceiver.ACTION_CLICKED).apply {
                        putExtra(NotificationActionReceiver.EXTRA_ID, "bg-push-1")
                        putExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, 0)
                    },
                )
            } catch (t: Throwable) {
                workerFailure.set(t)
            }
        }
        worker.start()
        worker.join(5_000)

        assertNull("Worker-thread push delivery must not throw", workerFailure.get())
        shadowOf(Looper.getMainLooper()).idle()

        assertEquals(1, activity.controller.pushWakeCount)
        val statusText = findByDesc(activity, ShowcaseActivity.TAG_STATUS) as TextView
        assertTrue(statusText.text.toString().contains("pushWakes=1"))
        val logText = findByDesc(activity, ShowcaseActivity.TAG_LOG) as TextView
        assertTrue(logText.text.toString().contains("id=bg-push-1"))
    }

    @Test
    fun requestPermissionButtonForwardsOnRequestPermissionsResult() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        findByDesc(activity, "btn:Request Perm").performClick()
        shadowOf(Looper.getMainLooper()).idle()

        val lastReq = shadowOf(activity).lastRequestedPermission
        assertNotNull("Clicking Request Perm must invoke Activity.requestPermissions", lastReq)
        assertEquals(Manifest.permission.POST_NOTIFICATIONS, lastReq.requestedPermissions[0])

        shadowOf(app).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        activity.onRequestPermissionsResult(
            lastReq.requestCode,
            arrayOf(Manifest.permission.POST_NOTIFICATIONS),
            intArrayOf(PackageManager.PERMISSION_GRANTED),
        )
        shadowOf(Looper.getMainLooper()).idle()

        assertEquals(NotificationPermission.Granted, activity.controller.permission)
        val statusText = findByDesc(activity, ShowcaseActivity.TAG_STATUS) as TextView
        assertTrue(statusText.text.toString().contains("permission=Granted"))
    }

    @Test
    fun lightModePaletteMaintainsReadableContrast() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        assertReadablePalette(controller.get(), expectDark = false)
    }

    @Test
    @Config(sdk = [34], qualifiers = "+night")
    fun darkModePaletteMaintainsReadableContrast() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        assertReadablePalette(controller.get(), expectDark = true)
    }

    @Test
    fun allValidationProbesRejectWithExactInvalidArg() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()
        val nm = shadowOf(activity.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager)

        for (probe in ValidationProbe.entries) {
            val status = activity.controller.runValidationProbe(probe)
            assertEquals(
                "Probe ${probe.label} must reject with INVALID_ARG",
                WireCodec.ModStatus.INVALID_ARG.code,
                status,
            )
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, activity.controller.lastErrorStatus)
            assertNull(activity.controller.lastError)
        }
        assertEquals(0, nm.size())
        assertEquals(0, activity.controller.postedCount)
    }

    @Test
    fun recreationPreservesDraftInputsSilentUrgencyAndClearLogResetsHistory() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        (findByDesc(activity, ShowcaseActivity.TAG_ID_INPUT) as EditText).setText("draft-id-42")
        (findByDesc(activity, ShowcaseActivity.TAG_TITLE_INPUT) as EditText).setText("Draft Title")
        (findByDesc(activity, ShowcaseActivity.TAG_BODY_INPUT) as EditText).setText("Draft Body Content")
        (findByDesc(activity, ShowcaseActivity.TAG_SILENT_CHECK) as CheckBox).isChecked = true
        findByDesc(activity, "btn:Urgency: Critical").performClick()

        val recreated = controller.recreate()
        val recreatedActivity = recreated.get()
        assertTrue(recreatedActivity.controller.silent)
        assertEquals(NotificationUrgency.Critical, recreatedActivity.controller.urgency)
        assertEquals("draft-id-42", (findByDesc(recreatedActivity, ShowcaseActivity.TAG_ID_INPUT) as EditText).text.toString())
        assertEquals("Draft Title", (findByDesc(recreatedActivity, ShowcaseActivity.TAG_TITLE_INPUT) as EditText).text.toString())
        assertEquals("Draft Body Content", (findByDesc(recreatedActivity, ShowcaseActivity.TAG_BODY_INPUT) as EditText).text.toString())

        findByDesc(recreatedActivity, "btn:Clear Log").performClick()
        val logText = findByDesc(recreatedActivity, ShowcaseActivity.TAG_LOG) as TextView
        assertEquals("(no events)", logText.text.toString())
        assertFalse(recreatedActivity.controller.events.any())
    }

    @Test
    fun onResumeRefreshesPermissionWithoutStartupDoubleLog() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        val startupChecks = activity.controller.events.count { it.action == "checkPermission" }
        assertEquals("Startup should record checkPermission exactly once", 1, startupChecks)
        assertEquals(NotificationPermission.NotDetermined, activity.controller.permission)

        controller.pause()
        shadowOf(app).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        controller.resume()

        assertEquals(NotificationPermission.Granted, activity.controller.permission)
        assertEquals(2, activity.controller.events.count { it.action == "checkPermission" })
        val statusText = findByDesc(activity, ShowcaseActivity.TAG_STATUS) as TextView
        assertTrue(statusText.text.toString().contains("permission=Granted"))
    }

    @Test
    fun onDestroyDetachesListenerAndIgnoresSubsequentPushEvents() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()
        val initialWakes = activity.controller.pushWakeCount

        controller.pause().stop().destroy()

        NotificationActionReceiver().onReceive(
            activity,
            Intent(NotificationActionReceiver.ACTION_DISMISSED).apply {
                putExtra(NotificationActionReceiver.EXTRA_ID, "after-destroy-1")
            },
        )
        shadowOf(Looper.getMainLooper()).idle()

        assertEquals(initialWakes, activity.controller.pushWakeCount)
    }

    @Test
    fun notificationTapLaunchesActivityAndDispatchesOnceAcrossNewIntentAndRecreation() {
        grantPost()
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()
        assertTrue(activity.controller.postReplyDemo())
        val tap = shadowOf(postedChat(activity).contentIntent)
        assertTrue("body tap opens the launch Activity directly", tap.isActivity)
        assertEquals(ShowcaseActivity::class.java.name, tap.savedIntent.component!!.className)

        val wakes = activity.controller.pushWakeCount
        controller.newIntent(Intent(tap.savedIntent))
        controller.newIntent(Intent(tap.savedIntent))
        assertEquals(wakes + 1, activity.controller.pushWakeCount)
        val clicked = activity.controller.pollEvents().single()
        assertEquals(NotificationEventKind.Clicked, clicked.kind)
        assertEquals("nvshowcase://chat/ada", clicked.url)
        assertEquals("ada", clicked.data.single().value)

        // Cold start from the tap: dispatched by onCreate, and not again after recreation.
        assertTrue(activity.controller.postReplyDemo())
        val coldTap = shadowOf(postedChat(activity).actions[1].actionIntent).savedIntent
        val cold = Robolectric.buildActivity(ShowcaseActivity::class.java, Intent(coldTap)).setup()
        val coldEvent = cold.get().controller.pollEvents().single()
        assertEquals("open", coldEvent.actionId)
        assertTrue("foreground action opens the app", coldEvent.foreground)
        val recreated = cold.recreate()
        assertTrue(recreated.get().controller.pollEvents().isEmpty())
    }

    @Test
    fun inlineReplyArrivesAsRepliedEventWithText() {
        grantPost()
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()
        findByDesc(activity, "btn:Reply Demo").performClick()
        val action = postedChat(activity).actions[0]
        assertEquals(1, action.remoteInputs.size)
        val intent = Intent(shadowOf(action.actionIntent).savedIntent)
        RemoteInput.addResultsToIntent(
            action.remoteInputs,
            intent,
            Bundle().apply { putCharSequence(action.remoteInputs[0].resultKey, "See you at noon") },
        )
        NotificationActionReceiver().onReceive(activity, intent)
        val replied = activity.controller.pollEvents().single()
        assertEquals(NotificationEventKind.Replied, replied.kind)
        assertEquals("See you at noon", replied.replyText)
        assertEquals("reply", replied.actionId)
        assertFalse("inline reply is handled in the background", replied.foreground)
        val polled = findByDesc(activity, ShowcaseActivity.TAG_POLLED) as TextView
        assertTrue(polled.text.toString().contains("reply=\"See you at noon\""))
        assertTrue(polled.text.toString().contains("foreground=false"))
        assertTrue(polled.text.toString().contains("remote=false"))
        assertTrue(polled.text.toString().contains("url=nvshowcase://chat/ada data.thread=ada"))
    }

    @Test
    fun capsButtonShowsTheLiveCapabilitiesReadout() {
        val activity = Robolectric.buildActivity(ShowcaseActivity::class.java).setup().get()
        val caps = findByDesc(activity, ShowcaseActivity.TAG_CAPS) as TextView
        assertEquals("(tap Caps to read capabilities)", caps.text.toString())

        findByDesc(activity, "btn:Caps").performClick()
        assertEquals(
            "supported: scheduling repeating actions inlineReply channels attachments badge foregroundPolicy\n" +
                "unsupported: remotePush silentPush\n" +
                "maxActions=${NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS} maxAttachments=1 push=None",
            caps.text.toString(),
        )

        NativeNotificationsHost.setPushTokenProvider(TapReportingProvider())
        findByDesc(activity, "btn:Caps").performClick()
        assertTrue(caps.text.toString(), caps.text.toString().endsWith("push=Fcm"))
        assertTrue(caps.text.toString().contains("unsupported: -"))
        assertTrue(activity.controller.events.first().detail.contains("push=Fcm"))
    }

    @Test
    fun backgroundPushTapShowsRemoteForegroundEventWithData() {
        NativeNotificationsHost.setPushTokenProvider(TapReportingProvider())
        NativeNotificationsHost.onRemoteNotificationDelivered(
            ApplicationProvider.getApplicationContext(),
            "0:1%abc",
            "order-7",
            "nvshowcase://orders/7",
            mapOf("order" to "7"),
        )
        val launch = Intent(Intent.ACTION_MAIN).putExtra("msg", "0:1%abc")
        val activity = Robolectric.buildActivity(ShowcaseActivity::class.java, launch).setup().get()
        val event = activity.controller.pollEvents().single()
        assertEquals("order-7", event.id)
        assertTrue(event.isRemote && event.foreground)
        val polled = (findByDesc(activity, ShowcaseActivity.TAG_POLLED) as TextView).text.toString()
        assertEquals(
            "Clicked id=order-7 actionId=null actionIndex=null foreground=true remote=true " +
                "url=nvshowcase://orders/7 data.order=7",
            polled,
        )
    }

    @Test
    fun scheduleButtonsArmAlarmsAndListPending() {
        grantPost()
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()
        findByDesc(activity, "btn:In 10 s").performClick()
        findByDesc(activity, "btn:Daily 09:00").performClick()
        val pending = activity.controller.listPending()
        assertEquals(setOf("nv-scheduled-10", "nv-daily"), pending.map { it.id }.toSet())
        assertTrue(pending.single { it.id == "nv-daily" }.repeats)
        val am = activity.getSystemService(Context.ALARM_SERVICE) as AlarmManager
        assertEquals(2, shadowOf(am).scheduledAlarms.size)
        findByDesc(activity, "btn:Cancel All").performClick()
        assertTrue(activity.controller.listPending().isEmpty())
        assertTrue(shadowOf(am).scheduledAlarms.isEmpty())
    }
}
