package io.github.nativeview.modules.widgets;

import static org.junit.Assert.*;

import android.app.Notification;
import android.app.NotificationManager;
import android.content.Context;
import java.util.Collections;
import java.util.Set;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowNotificationManager;

@RunWith(RobolectricTestRunner.class)
public final class LiveUpdateOwnershipTest {

    @Test
    @Config(sdk = 34)
    public void liveUpdateSinkTagsAndScopingIsolateFromSiblingNotifications() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final NotificationManager nm = (NotificationManager) ctx.getSystemService(Context.NOTIFICATION_SERVICE);
        final ShadowNotificationManager shadowNm = Shadows.shadowOf(nm);
        final LiveUpdatePlatform.AndroidNotificationSink sink = new LiveUpdatePlatform.AndroidNotificationSink(ctx);
        final NvLiveUpdateManager mgr = new NvLiveUpdateManager(ctx);

        final WidgetTypes.LiveActivitySummary summary = new WidgetTypes.LiveActivitySummary(
                "Delivery", "5 min away", "5m", 0.6f, 0x2563EBFF, Collections.emptyList());
        final String activityId = mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                "delivery", "order-7", 1L, new byte[] {1, 2}, null, 90.0, summary));
        final int widgetNotifId = NvLiveUpdateManager.notificationIdFor(activityId);

        // Post a sibling notification using another tag and even reusing the same numeric ID, plus
        // an untagged notification.
        final Notification siblingTagged = new Notification.Builder(ctx, NvLiveUpdateManager.CHANNEL_ID)
                .setSmallIcon(android.R.drawable.ic_dialog_info)
                .setContentTitle("Sibling Notification")
                .build();
        final Notification siblingUntagged = new Notification.Builder(ctx, NvLiveUpdateManager.CHANNEL_ID)
                .setSmallIcon(android.R.drawable.ic_dialog_info)
                .setContentTitle("Untagged Notification")
                .build();
        nm.notify("notif-1", widgetNotifId, siblingTagged);
        nm.notify(777, siblingUntagged);

        // activeNotificationIds only reports widget-tagged Live Updates.
        final Set<Integer> activeIds = sink.activeNotificationIds();
        assertNotNull(activeIds);
        assertEquals(Collections.singleton(widgetNotifId), activeIds);

        // Ending the widget Live Update removes only its own tagged notification.
        mgr.endLiveActivity(new WidgetTypes.LiveActivityEndRequest(
                activityId, 2L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE, null, null));
        assertNull(shadowNm.getNotification(NvLiveUpdateManager.NOTIFICATION_TAG, widgetNotifId));
        assertNotNull(shadowNm.getNotification("notif-1", widgetNotifId));
        assertNotNull(shadowNm.getNotification(777));

        // After ending, activeNotificationIds is empty even though sibling notifications remain.
        final Set<Integer> afterEnd = sink.activeNotificationIds();
        assertNotNull(afterEnd);
        assertTrue(afterEnd.isEmpty());
    }
}
