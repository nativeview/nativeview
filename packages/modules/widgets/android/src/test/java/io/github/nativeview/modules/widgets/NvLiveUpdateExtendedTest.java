package io.github.nativeview.modules.widgets;

import io.github.nativeview.notifications.live.LiveUpdates;
import static org.junit.Assert.*;

import android.app.Notification;
import android.content.Context;
import android.content.Intent;
import android.graphics.drawable.Icon;
import java.io.File;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.atomic.AtomicReference;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

@RunWith(RobolectricTestRunner.class)
public final class NvLiveUpdateExtendedTest {

    @Test
    @Config(sdk = 34)
    public void api36AppliesPointsStyledByProgressIconsTimerContentIntentAndActions() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final TestSink sink = new TestSink();
        final TestApi36 api36 = new TestApi36(true, true);
        final NvLiveUpdateManager mgr = new NvLiveUpdateManager(ctx, sink, api36, () -> 1_700_000_000_000L, 36);

        final List<LiveUpdateTypes.LiveActivityPoint> points = Arrays.asList(
                new LiveUpdateTypes.LiveActivityPoint(0.25f, 0x10B981FF),
                new LiveUpdateTypes.LiveActivityPoint(0.75f, null),
                new LiveUpdateTypes.LiveActivityPoint(Float.NaN, 0xFF0000FF));
        final List<LiveUpdateTypes.LiveActivityAction> actions = Arrays.asList(
                new LiveUpdateTypes.LiveActivityAction("pause", "Pause", null, false),
                new LiveUpdateTypes.LiveActivityAction("open", "Track", "myapp://order/42", true),
                new LiveUpdateTypes.LiveActivityAction("cancel", "Cancel", null, false),
                new LiveUpdateTypes.LiveActivityAction("overflow", "Ignored4th", null, false));
        final WidgetTypes.LiveActivitySummary summary = new WidgetTypes.LiveActivitySummary(
                "Order #42",
                "Driver 5 min away",
                "5m",
                0.60f,
                0x2563EBFF,
                Arrays.asList(
                        new WidgetTypes.LiveActivitySegment(60, 0x2563EBFF),
                        new WidgetTypes.LiveActivitySegment(40, 0xCBD5E1FF)),
                points,
                Boolean.FALSE,
                "android.resource://" + ctx.getPackageName() + "/drawable/ic_tracker",
                "android.resource://" + ctx.getPackageName() + "/drawable/ic_start",
                "android.resource://" + ctx.getPackageName() + "/drawable/ic_end",
                new LiveUpdateTypes.LiveActivityTimer(1_700_000_300_000L, true),
                "myapp://order/42",
                actions);

        final String id = mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                "delivery", "42", 1L, new byte[] {1, 2}, null, 95.0, summary));

        assertEquals("delivery:42", id);
        assertEquals(1, sink.posted.size());
        final Notification notif = sink.posted.get(0);
        final NvLiveUpdateManager.BuiltLiveUpdate built = sink.built.get(0);

        // ProgressStyle points (NaN filtered, normalized scaled to segment total 100)
        assertEquals(2, api36.lastPoints.size());
        assertEquals(25, api36.lastPoints.get(0).position);
        assertEquals(Integer.valueOf(0xFF10B981), api36.lastPoints.get(0).argbColor);
        assertEquals(75, api36.lastPoints.get(1).position);
        assertNull(api36.lastPoints.get(1).argbColor);
        assertEquals(Boolean.FALSE, api36.lastStyledByProgress);
        assertNotNull(api36.lastTrackerIcon);
        assertNotNull(api36.lastStartIcon);
        assertNotNull(api36.lastEndIcon);
        assertTrue(built.hasTrackerIcon);
        assertTrue(built.hasStartIcon);
        assertTrue(built.hasEndIcon);
        assertTrue(built.isPromoted);

        // Chronometer / countdown
        assertEquals(1_700_000_300_000L, notif.when);
        assertTrue(notif.extras.getBoolean(Notification.EXTRA_SHOW_CHRONOMETER, false));
        assertTrue(notif.extras.getBoolean(Notification.EXTRA_CHRONOMETER_COUNT_DOWN, false));

        // Body tap PendingIntent + capped 3 actions
        assertNotNull(notif.contentIntent);
        assertNotNull(notif.actions);
        assertEquals(3, notif.actions.length);
        assertEquals("Pause", notif.actions[0].title.toString());
        assertEquals("Track", notif.actions[1].title.toString());
        assertEquals("Cancel", notif.actions[2].title.toString());
        assertEquals(3, built.actions.size());
    }

    @Test
    @Config(sdk = 34)
    public void capabilitiesAndActiveLiveActivitiesReflectSdkAndPermissionState() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final TestSink sink36 = new TestSink();
        sink36.notificationsEnabled = true;
        final TestApi36 api36 = new TestApi36(true, true);
        final NvLiveUpdateManager mgr36 = new NvLiveUpdateManager(ctx, sink36, api36, () -> 1_700_000_000_000L, 36);

        final LiveUpdateTypes.LiveActivityCapabilities caps36 = mgr36.capabilities();
        assertTrue(caps36.supported);
        assertTrue(caps36.enabled);
        assertTrue(caps36.promotedEnabled);
        assertTrue(caps36.supportsProgressStyle);
        assertTrue(caps36.supportsRemotePush);

        final String id = mgr36.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                "ride", "r1", 7L, new byte[0], null, 80.0,
                new WidgetTypes.LiveActivitySummary("Ride", null, null, 0.5f, null, null)));
        final List<LiveUpdateTypes.ActiveLiveActivityInfo> active = mgr36.activeLiveActivities();
        assertEquals(1, active.size());
        assertEquals(new LiveUpdateTypes.ActiveLiveActivityInfo(id, "ride", 7L, true), active.get(0));

        // API 35 reports supported=true, promotedEnabled=false, supportsProgressStyle=false
        final TestSink sink35 = new TestSink();
        sink35.notificationsEnabled = true;
        final NvLiveUpdateManager mgr35 = new NvLiveUpdateManager(
                ctx, sink35, NvLiveUpdateManager.NOOP_API36_ADAPTER, () -> 1_700_000_000_000L, 35);
        final LiveUpdateTypes.LiveActivityCapabilities caps35 = mgr35.capabilities();
        assertTrue(caps35.supported);
        assertTrue(caps35.enabled);
        assertFalse(caps35.promotedEnabled);
        assertFalse(caps35.supportsProgressStyle);
        assertTrue(caps35.supportsRemotePush);
    }

    @Test
    @Config(sdk = 34)
    public void persistenceSurvivesManagerRestartAndReconcilesDismissedNotifications() throws Exception {
        final Context ctx = RuntimeEnvironment.getApplication();
        final File tempDir = Files.createTempDirectory("nv-live-store-test").toFile();
        try {
            final TestSink sink1 = new TestSink();
            final TestApi36 api36 = new TestApi36(true, true);
            final NvLiveUpdateManager mgr1 = new NvLiveUpdateManager(
                    ctx, sink1, api36, () -> 1_700_000_000_000L, 36, 0, tempDir);

            final String idKeep = mgr1.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                    "delivery", "keep", 1L, new byte[0], null, 90.0,
                    new WidgetTypes.LiveActivitySummary("Keep", "Step 1", "5m", 0.3f, null, null)));
            final String idGone = mgr1.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                    "delivery", "gone", 1L, new byte[0], null, 90.0,
                    new WidgetTypes.LiveActivitySummary("Gone", null, null, 0.1f, null, null)));

            // Simulate process restart where OS still shows idKeep, but user dismissed idGone.
            final TestSink sink2 = new TestSink();
            sink2.activeIds = new HashSet<>(Collections.singletonList(NvLiveUpdateManager.notificationIdFor(idKeep)));
            final NvLiveUpdateManager mgr2 = new NvLiveUpdateManager(
                    ctx, sink2, api36, () -> 1_700_000_000_000L, 36, 0, tempDir);

            assertTrue(mgr2.isActive(idKeep));
            assertFalse(mgr2.isActive(idGone));
            assertEquals(1, mgr2.activeCount());

            // Updating the restored activity works seamlessly without NOT_FOUND!
            mgr2.updateLiveActivity(new WidgetTypes.LiveActivityUpdateRequest(
                    idKeep, 2L, new byte[0], null, 95.0,
                    new WidgetTypes.LiveActivitySummary("Keep", "Step 2", "2m", 0.8f, null, null)));
            assertEquals(1, sink2.posted.size());
            assertEquals("Step 2", sink2.built.get(0).subtitle);
        } finally {
            new File(tempDir, LiveUpdateStore.FILENAME).delete();
            tempDir.delete();
        }
    }

    @Test
    @Config(sdk = 34)
    public void actionReceiverDispatchesActionEvents() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final AtomicReference<String> got = new AtomicReference<>();
        NvLiveUpdateActionReceiver.setActionListener((actId, actionId, url) ->
                got.set(actId + "|" + actionId + "|" + (url != null ? url : "")));
        try {
            final Intent intent = new Intent(NvLiveUpdateActionReceiver.ACTION_LIVE_UPDATE_ACTION);
            intent.putExtra(NvLiveUpdateManager.EXTRA_ACTIVITY_ID, "delivery:42");
            intent.putExtra(NvLiveUpdateManager.EXTRA_ACTIVITY_KIND, "delivery");
            intent.putExtra(LiveUpdateIntents.EXTRA_LIVE_ACTION_ID, "pause");
            intent.putExtra(LiveUpdateIntents.EXTRA_LIVE_UPDATE_URL, "myapp://pause");

            new NvLiveUpdateActionReceiver().onReceive(ctx, intent);
            assertEquals("delivery:42|pause|myapp://pause", got.get());

            // Foreground launch intent dispatches once via NvWidgetsHost.handleLaunchIntent.
            got.set(null);
            final Intent launch = LiveUpdateIntents.buildActivityIntent(
                    ctx, "delivery:42", "delivery", "open", "myapp://order/42");
            assertNotNull(launch);
            assertTrue(NvWidgetsHost.handleLaunchIntent(launch));
            assertEquals("delivery:42|open|myapp://order/42", got.get());
            got.set(null);
            assertFalse(NvWidgetsHost.handleLaunchIntent(launch));
            assertNull(got.get());
        } finally {
            NvLiveUpdateActionReceiver.setActionListener(null);
        }
    }

    @Test
    @Config(sdk = 34)
    public void pushHandlerRejectsNegativeRevAndUnconfinedIcons() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final TestSink sink = new TestSink();
        final TestApi36 api36 = new TestApi36(true, true);
        final NvLiveUpdateManager mgr = new NvLiveUpdateManager(ctx, sink, api36, () -> 1_700_000_000_000L, 36);

        // Negative rev must be rejected so it cannot set lastRev = u64::MAX and brick the activity.
        final Map<String, String> badRev = new HashMap<>();
        badRev.put(LiveUpdatePushHandler.KEY_OP, "start");
        badRev.put(LiveUpdatePushHandler.KEY_KIND, "delivery");
        badRev.put(LiveUpdatePushHandler.KEY_INSTANCE_ID, "x1");
        badRev.put(LiveUpdatePushHandler.KEY_REV, "-1");
        badRev.put(LiveUpdatePushHandler.KEY_TITLE, "Bad");
        assertTrue(LiveUpdatePushHandler.handlePushData(mgr, badRev));
        assertFalse(mgr.isActive("delivery:x1"));

        // Remote push file:// and foreign android.resource:// icons are stripped.
        assertNull(LiveUpdatePushHandler.sanitizePushIconUri("file:///etc/passwd"));
        assertNull(LiveUpdatePushHandler.sanitizePushIconUri("android.resource://evil.app/drawable/ic"));
        assertEquals("res://drawable/ic_car", LiveUpdatePushHandler.sanitizePushIconUri("res://drawable/ic_car"));
        assertNull(LiveUpdates.resolveIcon(ctx, "android.resource://evil.app/drawable/ic"));
    }

    @Test
    @Config(sdk = 34)
    public void pushHandlerProcessesStartUpdateEndAndIgnoresUnrelatedPayloads() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final TestSink sink = new TestSink();
        final TestApi36 api36 = new TestApi36(true, true);
        final NvLiveUpdateManager mgr = new NvLiveUpdateManager(ctx, sink, api36, () -> 1_700_000_000_000L, 36);

        // Unrelated FCM payload returns false.
        assertFalse(LiveUpdatePushHandler.handlePushData(mgr, Collections.singletonMap("foo", "bar")));

        // Start via FCM push data.
        final Map<String, String> start = new HashMap<>();
        start.put(LiveUpdatePushHandler.KEY_OP, "start");
        start.put(LiveUpdatePushHandler.KEY_KIND, "flight");
        start.put(LiveUpdatePushHandler.KEY_INSTANCE_ID, "LH401");
        start.put(LiveUpdatePushHandler.KEY_REV, "1");
        start.put(LiveUpdatePushHandler.KEY_TITLE, "Flight LH401");
        start.put(LiveUpdatePushHandler.KEY_SUBTITLE, "Boarding Gate B12");
        start.put(LiveUpdatePushHandler.KEY_SHORT_TEXT, "B12");
        start.put(LiveUpdatePushHandler.KEY_PROGRESS, "0.4");
        start.put(LiveUpdatePushHandler.KEY_SEGMENTS, "40:#2563EBFF,60:#CBD5E1FF");
        start.put(LiveUpdatePushHandler.KEY_POINTS, "0.5:#10B981FF");
        assertTrue(LiveUpdatePushHandler.handlePushData(mgr, start));
        assertTrue(mgr.isActive("flight:LH401"));
        assertEquals(1, sink.built.get(0).points.size());

        // Update via FCM push data.
        final Map<String, String> update = new HashMap<>();
        update.put(LiveUpdatePushHandler.KEY_OP, "update");
        update.put(LiveUpdatePushHandler.KEY_ACTIVITY_ID, "flight:LH401");
        update.put(LiveUpdatePushHandler.KEY_REV, "2");
        update.put(LiveUpdatePushHandler.KEY_TITLE, "Flight LH401");
        update.put(LiveUpdatePushHandler.KEY_SUBTITLE, "In flight");
        update.put(LiveUpdatePushHandler.KEY_PROGRESS, "0.75");
        assertTrue(LiveUpdatePushHandler.handlePushData(mgr, update));
        assertEquals(2, sink.posted.size());
        assertEquals("In flight", sink.built.get(1).subtitle);

        // End via FCM push data.
        final Map<String, String> end = new HashMap<>();
        end.put(LiveUpdatePushHandler.KEY_OP, "end");
        end.put(LiveUpdatePushHandler.KEY_ACTIVITY_ID, "flight:LH401");
        end.put(LiveUpdatePushHandler.KEY_REV, "3");
        end.put(LiveUpdatePushHandler.KEY_DISMISSAL, "immediate");
        assertTrue(LiveUpdatePushHandler.handlePushData(mgr, end));
        assertFalse(mgr.isActive("flight:LH401"));
        assertEquals(1, sink.cancelled.size());
    }

    private static final class TestSink implements NvLiveUpdateManager.NotificationSink {
        boolean notificationsEnabled = true;
        Set<Integer> activeIds = null;
        final List<Notification> posted = new ArrayList<>();
        final List<NvLiveUpdateManager.BuiltLiveUpdate> built = new ArrayList<>();
        final List<Integer> cancelled = new ArrayList<>();

        @Override
        public void ensureChannel(String channelId, String name, String description, int importance) {}

        @Override
        public void notify(int notificationId, Notification notification, NvLiveUpdateManager.BuiltLiveUpdate b) {
            posted.add(notification);
            built.add(b);
        }

        @Override
        public void cancel(int notificationId) {
            cancelled.add(notificationId);
        }

        @Override
        public boolean areNotificationsEnabled() {
            return notificationsEnabled;
        }

        @Override
        public Set<Integer> activeNotificationIds() {
            return activeIds;
        }
    }

    private static final class TestApi36 implements NvLiveUpdateManager.Api36Adapter {
        private final boolean canPromote;
        private final boolean promotable;
        List<NvLiveUpdateManager.ResolvedPoint> lastPoints = Collections.emptyList();
        Boolean lastStyledByProgress;
        Icon lastTrackerIcon;
        Icon lastStartIcon;
        Icon lastEndIcon;

        TestApi36(boolean canPromote, boolean promotable) {
            this.canPromote = canPromote;
            this.promotable = promotable;
        }

        @Override
        public void applyProgressStyle(
                Notification.Builder builder,
                List<NvLiveUpdateManager.ResolvedSegment> segments,
                List<NvLiveUpdateManager.ResolvedPoint> points,
                boolean hasProgress,
                int progressValue,
                boolean indeterminate,
                Boolean styledByProgress,
                Icon trackerIcon,
                Icon startIcon,
                Icon endIcon) {
            this.lastPoints = points;
            this.lastStyledByProgress = styledByProgress;
            this.lastTrackerIcon = trackerIcon;
            this.lastStartIcon = startIcon;
            this.lastEndIcon = endIcon;
        }

        @Override
        public void applyShortCriticalText(Notification.Builder builder, String shortCriticalText) {}

        @Override
        public boolean canPostPromotedNotifications() {
            return canPromote;
        }

        @Override
        public boolean hasPromotableCharacteristics(Notification notification) {
            return promotable;
        }
    }
}
