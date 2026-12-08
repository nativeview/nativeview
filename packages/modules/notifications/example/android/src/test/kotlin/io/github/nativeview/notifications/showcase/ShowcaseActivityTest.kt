package io.github.nativeview.notifications.showcase

import android.Manifest
import android.app.Application
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.view.View
import android.widget.CheckBox
import android.widget.TextView
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NotificationEventKind
import io.github.nativeview.hybrid.NotificationPermission
import io.github.nativeview.hybrid.NotificationUrgency
import io.github.nativeview.notifications.NotificationActionReceiver
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ShowcaseActivityTest {

    private fun findByDesc(activity: ShowcaseActivity, desc: String): View {
        val matches = ArrayList<View>()
        activity.window.decorView.findViewsWithText(matches, desc, View.FIND_VIEWS_WITH_CONTENT_DESCRIPTION)
        assertTrue("Expected view with contentDescription='$desc'", matches.isNotEmpty())
        return matches[0]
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
        assertEquals(NotificationEventKind.Dismissed, drained[1].kind)
        assertEquals("nv-demo-1", drained[1].id)
        assertNull(drained[1].actionIndex)
        assertTrue(activity.controller.pushWakeCount >= 2)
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
    fun recreationPreservesSilentUrgencyAndClearLogResetsHistory() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        (findByDesc(activity, ShowcaseActivity.TAG_SILENT_CHECK) as CheckBox).isChecked = true
        findByDesc(activity, "btn:Urgency: Critical").performClick()

        val recreated = controller.recreate()
        assertTrue(recreated.get().controller.silent)
        assertEquals(NotificationUrgency.Critical, recreated.get().controller.urgency)

        findByDesc(recreated.get(), "btn:Clear Log").performClick()
        val logText = findByDesc(recreated.get(), ShowcaseActivity.TAG_LOG) as TextView
        assertEquals("(no events)", logText.text.toString())
        assertFalse(recreated.get().controller.events.any())
    }
}
