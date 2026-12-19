package io.github.nativeview.modules.widgets;

import static org.junit.Assert.*;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.content.Context;
import android.os.Bundle;
import io.github.nativeview.host.WireCodec;
import io.github.nativeview.host.DirectException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicLong;
import java.util.concurrent.atomic.AtomicReference;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowNotificationManager;

@RunWith(RobolectricTestRunner.class)
public final class NvLiveUpdateManagerTest {

    @Test
    @Config(sdk = 34)
    public void api36LiveUpdateAppliesProgressStyleSegmentsShortCriticalTextAndPromotabilityRules() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingSink sink = new RecordingSink();
        final RecordingApi36Adapter api36 = new RecordingApi36Adapter();
        final NvLiveUpdateManager mgr = new NvLiveUpdateManager(ctx, sink, api36, () -> 1_700_000_000_000L, 36);

        final WidgetTypes.LiveActivitySummary startSummary = new WidgetTypes.LiveActivitySummary(
                "Daytime Progress",
                "Golden hour in 18 min",
                "18m",
                0.70f,
                0xF59E0BFF,
                Arrays.asList(
                        new WidgetTypes.LiveActivitySegment(70, 0xF59E0BFF),
                        new WidgetTypes.LiveActivitySegment(30, 0x1E293BFF)));

        final String activityId = mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                "daytime", "berlin", 1L, new byte[] {1, 2, 3}, 1_700_003_600L, 95.0, startSummary));

        assertEquals("daytime:berlin", activityId);
        assertTrue(mgr.isActive(activityId));
        assertEquals(1, mgr.activeCount());

        // Channel MUST be nv_live_updates with IMPORTANCE_DEFAULT (never IMPORTANCE_MIN).
        assertEquals(NvLiveUpdateManager.CHANNEL_ID, sink.channelId);
        assertEquals(NotificationManager.IMPORTANCE_DEFAULT, sink.channelImportance);
        assertNotEquals(NotificationManager.IMPORTANCE_MIN, sink.channelImportance);

        // Verify posted Notification strictly obeys Android 16 promotability rules.
        assertEquals(1, sink.posted.size());
        final PostedRecord first = sink.posted.get(0);
        assertEquals(NvLiveUpdateManager.notificationIdFor(activityId), first.id);
        assertTrue(first.id > 0);
        assertPromotableCharacteristics(first.notification, "Daytime Progress", "Golden hour in 18 min", false);
        assertTrue(first.notification.extras.getBoolean(NvLiveUpdateManager.EXTRA_REQUEST_PROMOTED_ONGOING, false));
        assertEquals(activityId, first.notification.extras.getString(NvLiveUpdateManager.EXTRA_ACTIVITY_ID));
        assertEquals("daytime", first.notification.extras.getString(NvLiveUpdateManager.EXTRA_ACTIVITY_KIND));
        assertEquals(1L, first.notification.extras.getLong(NvLiveUpdateManager.EXTRA_ACTIVITY_REV));

        // Verify API 36 ProgressStyle + Segment + setShortCriticalText calls.
        assertEquals(1, api36.progressCalls.size());
        final ProgressCall pCall = api36.progressCalls.get(0);
        assertEquals(2, pCall.segments.size());
        assertEquals(70, pCall.segments.get(0).length);
        assertEquals(Integer.valueOf(0xFFF59E0B), pCall.segments.get(0).argbColor);
        assertEquals(30, pCall.segments.get(1).length);
        assertEquals(Integer.valueOf(0xFF1E293B), pCall.segments.get(1).argbColor);
        assertTrue(pCall.hasProgress);
        assertFalse(pCall.indeterminate);
        assertEquals(70, pCall.progressValue);
        assertEquals(Collections.singletonList("18m"), api36.shortCriticalTexts);

        // Update sets onlyAlertOnce = true and reuses the exact same notification ID.
        final WidgetTypes.LiveActivitySummary updateSummary = new WidgetTypes.LiveActivitySummary(
                "Daytime Progress",
                "Sunset in 5 min",
                "5m",
                0.92f,
                0xF97316FF,
                Arrays.asList(
                        new WidgetTypes.LiveActivitySegment(90, 0xF97316FF),
                        new WidgetTypes.LiveActivitySegment(10, 0x0F172AFF)));
        mgr.updateLiveActivity(new WidgetTypes.LiveActivityUpdateRequest(
                activityId, 2L, new byte[] {4, 5}, null, 98.0, updateSummary));

        assertEquals(2, sink.posted.size());
        final PostedRecord second = sink.posted.get(1);
        assertEquals(first.id, second.id);
        assertPromotableCharacteristics(second.notification, "Daytime Progress", "Sunset in 5 min", true);
        assertTrue(second.notification.extras.getBoolean(NvLiveUpdateManager.EXTRA_REQUEST_PROMOTED_ONGOING, false));
        assertEquals(92, api36.progressCalls.get(1).progressValue);
        assertEquals(Arrays.asList("18m", "5m"), api36.shortCriticalTexts);

        // Stale out-of-order revision (rev 1 < lastRev 2) is silently ignored.
        mgr.updateLiveActivity(new WidgetTypes.LiveActivityUpdateRequest(
                activityId, 1L, new byte[] {9}, null, 10.0, startSummary));
        assertEquals(2, sink.posted.size());
    }

    @Test
    @Config(sdk = 34)
    public void api36NoSegmentsUsesSingleAccentSegmentAndNoProgressUsesIndeterminateAndFallbackTitle() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingSink sink = new RecordingSink();
        final RecordingApi36Adapter api36 = new RecordingApi36Adapter();
        final NvLiveUpdateManager mgr = new NvLiveUpdateManager(ctx, sink, api36, () -> 1_700_000_000_000L, 36);

        // 1. Progress without explicit segments creates one 1000-unit segment tinted with accentRgba.
        final String id1 = mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                "upload",
                "", // empty instanceId -> deterministic kind:<uuid>
                0L,
                new byte[0],
                null,
                50.0,
                new WidgetTypes.LiveActivitySummary("Uploading", null, null, 0.333f, 0x10B981FF, Collections.emptyList())));
        assertTrue(id1.startsWith("upload:"));
        assertTrue(id1.length() > "upload:".length());
        assertEquals(1, api36.progressCalls.get(0).segments.size());
        assertEquals(1000, api36.progressCalls.get(0).segments.get(0).length);
        assertEquals(Integer.valueOf(0xFF10B981), api36.progressCalls.get(0).segments.get(0).argbColor);
        assertEquals(333, api36.progressCalls.get(0).progressValue);
        assertFalse(api36.progressCalls.get(0).indeterminate);
        assertTrue(api36.shortCriticalTexts.isEmpty());

        // 2. Null summary still guarantees non-empty title (kind) and indeterminate ProgressStyle.
        final String id2 = mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                "timer", "t1", 1L, new byte[0], null, 50.0, null));
        assertEquals("timer", sink.posted.get(1).notification.extras.getString(Notification.EXTRA_TITLE));
        assertTrue(api36.progressCalls.get(1).indeterminate);
        assertNotEquals(NvLiveUpdateManager.notificationIdFor(id1), NvLiveUpdateManager.notificationIdFor(id2));

        // 3. Huge segment lengths (> 1_000_000) scale proportionally without int overflow; zero-length skipped.
        mgr.updateLiveActivity(new WidgetTypes.LiveActivityUpdateRequest(
                id2,
                2L,
                new byte[0],
                null,
                50.0,
                new WidgetTypes.LiveActivitySummary(
                        "   ", // blank title -> falls back to kind ("timer")
                        null,
                        "  ",
                        1.5f, // clamped to 1.0
                        null,
                        Arrays.asList(
                                new WidgetTypes.LiveActivitySegment(0, 0xFF0000FF),
                                new WidgetTypes.LiveActivitySegment(3_000_000, 0x00FF00FF),
                                new WidgetTypes.LiveActivitySegment(1_000_000, 0x0000FFFF)))));
        final ProgressCall scaled = api36.progressCalls.get(2);
        assertEquals("timer", sink.posted.get(2).notification.extras.getString(Notification.EXTRA_TITLE));
        assertEquals(2, scaled.segments.size());
        assertEquals(750_000, scaled.segments.get(0).length);
        assertEquals(250_000, scaled.segments.get(1).length);
        assertEquals(1_000_000, scaled.progressValue);

        // 4. All-zero segments with finite progress falls back to single 1000-unit segment.
        mgr.updateLiveActivity(new WidgetTypes.LiveActivityUpdateRequest(
                id2,
                3L,
                new byte[0],
                null,
                50.0,
                new WidgetTypes.LiveActivitySummary(
                        "Zero Segs",
                        null,
                        null,
                        0.5f,
                        0x3B82F6FF,
                        Collections.singletonList(new WidgetTypes.LiveActivitySegment(0, 0xFF0000FF)))));
        final ProgressCall zeroSegFallback = api36.progressCalls.get(3);
        assertEquals(1, zeroSegFallback.segments.size());
        assertEquals(1000, zeroSegFallback.segments.get(0).length);
        assertEquals(Integer.valueOf(0xFF3B82F6), zeroSegFallback.segments.get(0).argbColor);
        assertEquals(500, zeroSegFallback.progressValue);
    }

    @Test
    @Config(sdk = 34)
    public void preApi36FallbackPostsStandardOngoingProgressNotificationViaRealNotificationManager() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final NvLiveUpdateManager mgr = new NvLiveUpdateManager(ctx);
        final NotificationManager nm = (NotificationManager) ctx.getSystemService(Context.NOTIFICATION_SERVICE);
        final ShadowNotificationManager shadowNm = Shadows.shadowOf(nm);

        final WidgetTypes.LiveActivitySummary summary = new WidgetTypes.LiveActivitySummary(
                "Moon Phase", "Waxing Gibbous 78%", "78%", 0.78f, 0x6366F1FF,
                Collections.singletonList(new WidgetTypes.LiveActivitySegment(100, 0x6366F1FF)));

        final String id = mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                "moon", "live", 1L, new byte[] {7}, null, 60.0, summary));
        final int notifId = NvLiveUpdateManager.notificationIdFor(id);

        // Real NotificationChannel created on API 34 with IMPORTANCE_DEFAULT.
        final NotificationChannel channel = nm.getNotificationChannel(NvLiveUpdateManager.CHANNEL_ID);
        assertNotNull(channel);
        assertEquals(NotificationManager.IMPORTANCE_DEFAULT, channel.getImportance());

        // Real Notification posted under NOTIFICATION_TAG (never untagged) with ongoing progress bar.
        assertNull(shadowNm.getNotification(notifId));
        final Notification n = shadowNm.getNotification(NvLiveUpdateManager.NOTIFICATION_TAG, notifId);
        assertNotNull(n);
        assertPromotableCharacteristics(n, "Moon Phase", "Waxing Gibbous 78%", false);
        assertFalse(n.extras.getBoolean(NvLiveUpdateManager.EXTRA_REQUEST_PROMOTED_ONGOING, false));
        assertEquals(1000, n.extras.getInt(Notification.EXTRA_PROGRESS_MAX));
        assertEquals(780, n.extras.getInt(Notification.EXTRA_PROGRESS));
        assertFalse(n.extras.getBoolean(Notification.EXTRA_PROGRESS_INDETERMINATE));
        assertEquals(0xFF6366F1, n.color);

        // State-only update (summary == null) retains prior summary and sets FLAG_ONLY_ALERT_ONCE.
        mgr.updateLiveActivity(new WidgetTypes.LiveActivityUpdateRequest(id, 2L, new byte[] {8}, null, 65.0, null));
        final Notification updated = shadowNm.getNotification(NvLiveUpdateManager.NOTIFICATION_TAG, notifId);
        assertNotNull(updated);
        assertPromotableCharacteristics(updated, "Moon Phase", "Waxing Gibbous 78%", true);

        // Immediate dismissal cancels the tagged notification in NotificationManager.
        mgr.endLiveActivity(new WidgetTypes.LiveActivityEndRequest(
                id, 3L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE, null, null));
        assertNull(shadowNm.getNotification(NvLiveUpdateManager.NOTIFICATION_TAG, notifId));
        assertFalse(mgr.isActive(id));
    }

    @Test
    @Config(sdk = 34)
    public void dismissalPoliciesHonorImmediateDefaultAndAfterDate() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingSink sink = new RecordingSink();
        final RecordingApi36Adapter api36 = new RecordingApi36Adapter();
        final AtomicLong nowMs = new AtomicLong(1_700_000_000_000L);
        final NvLiveUpdateManager mgr = new NvLiveUpdateManager(ctx, sink, api36, nowMs::get, 36);

        final WidgetTypes.LiveActivitySummary startSum = new WidgetTypes.LiveActivitySummary(
                "Ride", "Driver en route", "4m", 0.4f, null, Collections.emptyList());

        // 1. IMMEDIATE cancels without posting a final notification.
        final String idImm = mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                "ride", "imm", 1L, new byte[0], null, 50.0, startSum));
        mgr.endLiveActivity(new WidgetTypes.LiveActivityEndRequest(
                idImm, 2L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE, null, null));
        assertEquals(1, sink.posted.size());
        assertEquals(Collections.singletonList(NvLiveUpdateManager.notificationIdFor(idImm)), sink.cancelled);

        // 2. DEFAULT posts a non-ongoing, auto-cancel, non-promoted completion notification.
        final String idDef = mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                "ride", "def", 1L, new byte[0], null, 50.0, startSum));
        mgr.endLiveActivity(new WidgetTypes.LiveActivityEndRequest(
                idDef, 2L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.DEFAULT, null,
                new WidgetTypes.LiveActivitySummary("Ride Complete", "Arrived", null, 1.0f, null, Collections.emptyList())));
        final PostedRecord defEnd = sink.posted.get(sink.posted.size() - 1);
        assertEquals(0, defEnd.notification.flags & Notification.FLAG_ONGOING_EVENT);
        assertNotEquals(0, defEnd.notification.flags & Notification.FLAG_AUTO_CANCEL);
        assertNotEquals(0, defEnd.notification.flags & Notification.FLAG_ONLY_ALERT_ONCE);
        assertFalse(defEnd.notification.extras.getBoolean(NvLiveUpdateManager.EXTRA_REQUEST_PROMOTED_ONGOING, false));
        assertEquals("Ride Complete", defEnd.notification.extras.getString(Notification.EXTRA_TITLE));
        assertEquals(0L, defEnd.built.timeoutAfterMs);

        // 3. AFTER_DATE (future) sets timeoutAfterMs on final completion notification.
        final String idFuture = mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                "ride", "fut", 1L, new byte[0], null, 50.0, startSum));
        mgr.endLiveActivity(new WidgetTypes.LiveActivityEndRequest(
                idFuture, 2L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.AFTER_DATE, 1_700_000_300L, null));
        final PostedRecord futEnd = sink.posted.get(sink.posted.size() - 1);
        assertEquals(0, futEnd.notification.flags & Notification.FLAG_ONGOING_EVENT);
        assertEquals(300_000L, futEnd.built.timeoutAfterMs);
        assertEquals(300_000L, futEnd.notification.getTimeoutAfter());
        assertEquals("Ride", futEnd.notification.extras.getString(Notification.EXTRA_TITLE));

        // 4. AFTER_DATE (past or now) cancels immediately.
        final String idPast = mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                "ride", "past", 1L, new byte[0], null, 50.0, startSum));
        final int postedBeforePastEnd = sink.posted.size();
        mgr.endLiveActivity(new WidgetTypes.LiveActivityEndRequest(
                idPast, 2L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.AFTER_DATE, 1_699_999_999L, null));
        assertEquals(postedBeforePastEnd, sink.posted.size());
        assertTrue(sink.cancelled.contains(NvLiveUpdateManager.notificationIdFor(idPast)));
    }

    @Test
    @Config(sdk = 34)
    public void validationRejectsOversizedStateMissingIdsAndUnknownActivities() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final RecordingSink sink = new RecordingSink();
        final RecordingApi36Adapter api36 = new RecordingApi36Adapter();
        final NvLiveUpdateManager mgr = new NvLiveUpdateManager(ctx, sink, api36, () -> 1_700_000_000_000L, 36);

        // Exact 2400-byte boundary succeeds.
        final String validId = mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                "sync", "exact", 1L, new byte[WidgetTypes.MAX_LIVE_ACTIVITY_STATE_BYTES], null, 50.0, null));
        assertEquals("sync:exact", validId);

        // 2401 bytes rejected with INVALID_ARG on start, update, and end.
        final byte[] oversized = new byte[WidgetTypes.MAX_LIVE_ACTIVITY_STATE_BYTES + 1];
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG, () -> mgr.startLiveActivity(
                new WidgetTypes.LiveActivityStartRequest("sync", "big", 1L, oversized, null, 50.0, null)));
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG, () -> mgr.updateLiveActivity(
                new WidgetTypes.LiveActivityUpdateRequest(validId, 2L, oversized, null, 50.0, null)));
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG, () -> mgr.endLiveActivity(
                new WidgetTypes.LiveActivityEndRequest(
                        validId, 3L, oversized, WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE, null, null)));

        // Empty kind / empty activity_id rejected with INVALID_ARG.
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG, () -> mgr.startLiveActivity(
                new WidgetTypes.LiveActivityStartRequest("  ", "x", 1L, new byte[0], null, 50.0, null)));
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG, () -> mgr.updateLiveActivity(
                new WidgetTypes.LiveActivityUpdateRequest("", 2L, new byte[0], null, 50.0, null)));
        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG, () -> mgr.endLiveActivity(
                new WidgetTypes.LiveActivityEndRequest(
                        "  ", 3L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE, null, null)));

        // Unknown activity_id rejected with NOT_FOUND.
        assertDirectStatus(WireCodec.ModStatus.NOT_FOUND, () -> mgr.updateLiveActivity(
                new WidgetTypes.LiveActivityUpdateRequest("sync:missing", 2L, new byte[0], null, 50.0, null)));
        assertDirectStatus(WireCodec.ModStatus.NOT_FOUND, () -> mgr.endLiveActivity(
                new WidgetTypes.LiveActivityEndRequest(
                        "sync:missing", 3L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE, null, null)));

        // Ending a second time returns NOT_FOUND.
        mgr.endLiveActivity(new WidgetTypes.LiveActivityEndRequest(
                validId, 3L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE, null, null));
        assertDirectStatus(WireCodec.ModStatus.NOT_FOUND, () -> mgr.endLiveActivity(
                new WidgetTypes.LiveActivityEndRequest(
                        validId, 4L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE, null, null)));
    }

    @Test
    @Config(sdk = 34)
    public void startRollbackOnSinkFailureAndStaleFinalRevRejectedWithoutRemovingRecord() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final AtomicBoolean failNextNotify = new AtomicBoolean(true);
        final RecordingSink sink = new RecordingSink() {
            @Override
            public void notify(int notificationId, Notification notification, NvLiveUpdateManager.BuiltLiveUpdate built) {
                if (failNextNotify.get()) {
                    throw new SecurityException("POST_NOTIFICATIONS denied");
                }
                super.notify(notificationId, notification, built);
            }
        };
        final NvLiveUpdateManager mgr = new NvLiveUpdateManager(
                ctx, sink, new RecordingApi36Adapter(), () -> 1_700_000_000_000L, 36);

        // 1. Failed start rolls back active map (no ghost record leaked).
        try {
            mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                    "delivery", "ghost", 1L, new byte[0], null, 50.0, null));
            fail("expected SecurityException");
        } catch (SecurityException expected) {
            assertEquals("POST_NOTIFICATIONS denied", expected.getMessage());
        }
        assertFalse(mgr.isActive("delivery:ghost"));
        assertEquals(0, mgr.activeCount());

        // 2. Subsequent start succeeds; advance to rev 5, then verify stale finalRev (< 5) is rejected.
        failNextNotify.set(false);
        final String id = mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                "delivery", "live", 1L, new byte[0], null, 50.0, null));
        mgr.updateLiveActivity(new WidgetTypes.LiveActivityUpdateRequest(id, 5L, new byte[0], null, 60.0, null));

        assertDirectStatus(WireCodec.ModStatus.INVALID_ARG, () -> mgr.endLiveActivity(
                new WidgetTypes.LiveActivityEndRequest(
                        id, 4L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE, null, null)));
        // Stale end MUST NOT remove the active activity or cancel its notification.
        assertTrue(mgr.isActive(id));
        assertTrue(sink.cancelled.isEmpty());

        // Equal or greater finalRev succeeds cleanly.
        mgr.endLiveActivity(new WidgetTypes.LiveActivityEndRequest(
                id, 5L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE, null, null));
        assertFalse(mgr.isActive(id));
        assertEquals(Collections.singletonList(NvLiveUpdateManager.notificationIdFor(id)), sink.cancelled);
    }

    @Test
    @Config(sdk = 34)
    public void concurrentUpdateAndEndAreSerializedByRecordLockAndNeverResurrectCancelledNotification()
            throws Exception {
        final Context ctx = RuntimeEnvironment.getApplication();
        final CountDownLatch endEnteredCancel = new CountDownLatch(1);
        final CountDownLatch releaseCancel = new CountDownLatch(1);
        final List<String> events = Collections.synchronizedList(new ArrayList<>());
        final NvLiveUpdateManager.NotificationSink sink = new NvLiveUpdateManager.NotificationSink() {
            @Override
            public void ensureChannel(String channelId, String name, String description, int importance) {}

            @Override
            public void notify(int notificationId, Notification notification, NvLiveUpdateManager.BuiltLiveUpdate built) {
                events.add("notify:" + notification.extras.getLong(NvLiveUpdateManager.EXTRA_ACTIVITY_REV));
            }

            @Override
            public void cancel(int notificationId) {
                endEnteredCancel.countDown();
                try {
                    assertTrue(releaseCancel.await(5, TimeUnit.SECONDS));
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                }
                events.add("cancel");
            }
        };

        final NvLiveUpdateManager mgr = new NvLiveUpdateManager(
                ctx, sink, new RecordingApi36Adapter(), () -> 1_700_000_000_000L, 36);
        final String id = mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                "ride", "race", 1L, new byte[0], null, 50.0, null));

        final AtomicReference<Throwable> endErr = new AtomicReference<>();
        final Thread endThread = new Thread(() -> {
            try {
                mgr.endLiveActivity(new WidgetTypes.LiveActivityEndRequest(
                        id, 3L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE, null, null));
            } catch (Throwable t) {
                endErr.set(t);
            }
        });
        endThread.start();
        assertTrue(endEnteredCancel.await(5, TimeUnit.SECONDS));

        // While endLiveActivity holds synchronized (record) inside sink.cancel, start a concurrent update.
        final AtomicReference<Throwable> updateErr = new AtomicReference<>();
        final Thread updateThread = new Thread(() -> {
            try {
                mgr.updateLiveActivity(new WidgetTypes.LiveActivityUpdateRequest(
                        id, 2L, new byte[0], null, 60.0, null));
            } catch (Throwable t) {
                updateErr.set(t);
            }
        });
        updateThread.start();
        // Give updateThread a moment to block on synchronized (record), then release cancel.
        Thread.sleep(30);
        releaseCancel.countDown();

        endThread.join(5000);
        updateThread.join(5000);
        assertNull(endErr.get());
        assertNotNull("update racing after end must fail with NOT_FOUND", updateErr.get());
        assertTrue(updateErr.get() instanceof DirectException);
        assertEquals(WireCodec.ModStatus.NOT_FOUND.code, ((DirectException) updateErr.get()).statusCode());
        // Final event MUST be "cancel" — update never resurrected a notification after cancel.
        assertEquals(Arrays.asList("notify:1", "cancel"), events);
    }

    @Test
    @Config(sdk = 24)
    public void api24UsesNoopApi36AdapterAndAvoidsApi26Calls() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final NvLiveUpdateManager mgr = new NvLiveUpdateManager(ctx);
        assertSame(NvLiveUpdateManager.NOOP_API36_ADAPTER, mgr.api36Adapter());

        final NotificationManager nm = (NotificationManager) ctx.getSystemService(Context.NOTIFICATION_SERVICE);
        final ShadowNotificationManager shadowNm = Shadows.shadowOf(nm);

        final WidgetTypes.LiveActivitySummary summary = new WidgetTypes.LiveActivitySummary(
                "API 24 Run", "Running", "2m", 0.5f, 0x2563EBFF, Collections.emptyList());
        final String id = mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                "run", "api24", 1L, new byte[0], null, 50.0, summary));
        final int notifId = NvLiveUpdateManager.notificationIdFor(id);
        assertNull(shadowNm.getNotification(notifId));
        assertNotNull(shadowNm.getNotification(NvLiveUpdateManager.NOTIFICATION_TAG, notifId));

        mgr.updateLiveActivity(new WidgetTypes.LiveActivityUpdateRequest(id, 2L, new byte[0], null, 60.0, summary));
        mgr.endLiveActivity(new WidgetTypes.LiveActivityEndRequest(
                id, 3L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.AFTER_DATE,
                (System.currentTimeMillis() / 1000L) + 120L, summary));
        assertNotNull(shadowNm.getNotification(NvLiveUpdateManager.NOTIFICATION_TAG, notifId));
        assertFalse(mgr.isActive(id));
    }

    @Test
    @Config(sdk = 34)
    public void smallIconPrecedencePrefersExplicitOverrideThenManifestMetaDataThenAppFallback() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final NvLiveUpdateManager defaultMgr = new NvLiveUpdateManager(ctx);
        assertSame(NvLiveUpdateManager.NOOP_API36_ADAPTER, defaultMgr.api36Adapter());

        final RecordingSink sink = new RecordingSink();
        final RecordingApi36Adapter api36 = new RecordingApi36Adapter();
        final int explicitIcon = android.R.drawable.ic_media_play;
        final int manifestIcon = android.R.drawable.ic_lock_idle_alarm;
        final Bundle prevMeta = ctx.getApplicationInfo().metaData;
        try {
            final Bundle meta = new Bundle();
            meta.putInt(NvLiveUpdateManager.META_DATA_SMALL_ICON, manifestIcon);
            ctx.getApplicationInfo().metaData = meta;

            // 1. Explicit constructor override beats manifest meta-data.
            final NvLiveUpdateManager mgr = new NvLiveUpdateManager(
                    ctx, sink, api36, () -> 1_700_000_000_000L, 36, explicitIcon);
            assertEquals(explicitIcon, mgr.getSmallIconResId());
            final String id = mgr.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                    "icon", "test", 1L, new byte[0], null, 50.0, null));
            assertEquals(explicitIcon, sink.posted.get(0).built.smallIconResId);
            assertEquals(explicitIcon, sink.posted.get(0).notification.getSmallIcon().getResId());

            // 2. Clearing override (0) falls back to manifest meta-data icon.
            mgr.setSmallIconResId(0);
            mgr.updateLiveActivity(new WidgetTypes.LiveActivityUpdateRequest(id, 2L, new byte[0], null, 60.0, null));
            assertEquals(manifestIcon, sink.posted.get(1).built.smallIconResId);
            assertEquals(manifestIcon, sink.posted.get(1).notification.getSmallIcon().getResId());

            // 3. Clearing manifest meta-data falls back to applicationInfo.icon or ic_dialog_info.
            ctx.getApplicationInfo().metaData = null;
            final int expectedFallback = ctx.getApplicationInfo().icon != 0
                    ? ctx.getApplicationInfo().icon
                    : android.R.drawable.ic_dialog_info;
            mgr.endLiveActivity(new WidgetTypes.LiveActivityEndRequest(
                    id, 3L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.DEFAULT, null, null));
            assertEquals(expectedFallback, sink.posted.get(2).built.smallIconResId);
        } finally {
            ctx.getApplicationInfo().metaData = prevMeta;
        }
    }

    @SuppressWarnings("deprecation")
    private static void assertPromotableCharacteristics(
            Notification n, String expectedTitle, String expectedSubtitle, boolean expectOnlyAlertOnce) {
        assertNotEquals("must be ongoing", 0, n.flags & Notification.FLAG_ONGOING_EVENT);
        assertEquals("must NOT be a group summary", 0, n.flags & Notification.FLAG_GROUP_SUMMARY);
        assertNull("must NOT use RemoteViews contentView", n.contentView);
        assertFalse("must NOT be colorized", n.extras.getBoolean(Notification.EXTRA_COLORIZED, false));
        assertEquals(expectedTitle, n.extras.getString(Notification.EXTRA_TITLE));
        if (expectedSubtitle != null) {
            assertEquals(expectedSubtitle, n.extras.getString(Notification.EXTRA_TEXT));
        }
        if (expectOnlyAlertOnce) {
            assertNotEquals("updates must set onlyAlertOnce", 0, n.flags & Notification.FLAG_ONLY_ALERT_ONCE);
        } else {
            assertEquals("initial start should not set onlyAlertOnce", 0, n.flags & Notification.FLAG_ONLY_ALERT_ONCE);
        }
    }

    private static void assertDirectStatus(WireCodec.ModStatus expected, Runnable fn) {
        try {
            fn.run();
            fail("expected DirectException(" + expected + ")");
        } catch (DirectException e) {
            assertEquals(expected.code, e.statusCode());
        }
    }

    private static final class PostedRecord {
        final int id;
        final Notification notification;
        final NvLiveUpdateManager.BuiltLiveUpdate built;

        PostedRecord(int id, Notification notification, NvLiveUpdateManager.BuiltLiveUpdate built) {
            this.id = id;
            this.notification = notification;
            this.built = built;
        }
    }

    private static class RecordingSink implements NvLiveUpdateManager.NotificationSink {
        String channelId;
        int channelImportance = -1;
        final List<PostedRecord> posted = new ArrayList<>();
        final List<Integer> cancelled = new ArrayList<>();

        @Override
        public void ensureChannel(String channelId, String name, String description, int importance) {
            this.channelId = channelId;
            this.channelImportance = importance;
        }

        @Override
        public void notify(int notificationId, Notification notification, NvLiveUpdateManager.BuiltLiveUpdate built) {
            posted.add(new PostedRecord(notificationId, notification, built));
        }

        @Override
        public void cancel(int notificationId) {
            cancelled.add(notificationId);
        }
    }

    private static final class ProgressCall {
        final List<NvLiveUpdateManager.ResolvedSegment> segments;
        final boolean hasProgress;
        final int progressValue;
        final boolean indeterminate;

        ProgressCall(
                List<NvLiveUpdateManager.ResolvedSegment> segments,
                boolean hasProgress,
                int progressValue,
                boolean indeterminate) {
            this.segments = segments;
            this.hasProgress = hasProgress;
            this.progressValue = progressValue;
            this.indeterminate = indeterminate;
        }
    }

    private static final class RecordingApi36Adapter implements NvLiveUpdateManager.Api36Adapter {
        final List<ProgressCall> progressCalls = new ArrayList<>();
        final List<String> shortCriticalTexts = new ArrayList<>();

        @Override
        public void applyProgressStyle(
                Notification.Builder builder,
                List<NvLiveUpdateManager.ResolvedSegment> segments,
                List<NvLiveUpdateManager.ResolvedPoint> points,
                boolean hasProgress,
                int progressValue,
                boolean indeterminate,
                Boolean styledByProgress,
                android.graphics.drawable.Icon trackerIcon,
                android.graphics.drawable.Icon startIcon,
                android.graphics.drawable.Icon endIcon) {
            progressCalls.add(new ProgressCall(segments, hasProgress, progressValue, indeterminate));
        }

        @Override
        public void applyShortCriticalText(Notification.Builder builder, String shortCriticalText) {
            shortCriticalTexts.add(shortCriticalText);
        }

        @Override
        public boolean canPostPromotedNotifications() {
            return true;
        }

        @Override
        public boolean hasPromotableCharacteristics(Notification notification) {
            return notification != null;
        }
    }
}
