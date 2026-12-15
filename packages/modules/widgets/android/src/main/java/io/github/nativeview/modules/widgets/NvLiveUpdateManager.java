package io.github.nativeview.modules.widgets;

import android.app.Notification;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.graphics.drawable.Icon;
import android.os.Build;
import android.os.Bundle;
import io.github.nativeview.host.WireCodec;
import io.github.nativeview.host.Xxh64;
import java.io.File;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Objects;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Android 16+ Live Updates manager ({@code Notification.ProgressStyle} + promoted ongoing
 * notifications) with graceful API 24–35 ongoing progress notification fallback, atomic
 * persistence across process death, tap/action {@link PendingIntent} routing, chronometer timers,
 * and promotion capability inspection.
 */
public final class NvLiveUpdateManager {
    public static final String CHANNEL_ID = "nv_live_updates";
    public static final String CHANNEL_NAME = "Live Updates";
    public static final String CHANNEL_DESCRIPTION = "Live progress and ongoing activity updates";

    /**
     * Distinct {@link NotificationManager} tag used for all widget-owned Live Updates so they are
     * isolated from {@code nativeview-notifications} and unrelated package notifications.
     */
    public static final String NOTIFICATION_TAG = "nv.widgets.live_update";

    /** Platform extras key ({@code Notification.EXTRA_REQUEST_PROMOTED_ONGOING} from API 36 / Android 16). */
    public static final String EXTRA_REQUEST_PROMOTED_ONGOING = "android.requestPromotedOngoing";
    public static final String EXTRA_ACTIVITY_ID = "io.github.nativeview.widgets.EXTRA_ACTIVITY_ID";
    public static final String EXTRA_ACTIVITY_KIND = "io.github.nativeview.widgets.EXTRA_ACTIVITY_KIND";
    public static final String EXTRA_ACTIVITY_REV = "io.github.nativeview.widgets.EXTRA_ACTIVITY_REV";

    /** Optional manifest {@code <meta-data>} key specifying a monochrome small-icon drawable resource. */
    public static final String META_DATA_SMALL_ICON = "io.github.nativeview.widgets.LIVE_UPDATE_SMALL_ICON";

    public static final int API_LEVEL_ANDROID_16 = 36;
    public static final int PROGRESS_MAX_DEFAULT = 1_000;
    private static final long NOTIFICATION_ID_HASH_SEED = 0x4E56_4C49_5645_5550L;

    /** No-op adapter used on API 24–35 so ART never loads or verifies API 36 {@code ProgressStyle} classes. */
    static final Api36Adapter NOOP_API36_ADAPTER = new Api36Adapter() {
        @Override
        public void applyProgressStyle(
                Notification.Builder builder, List<ResolvedSegment> segments, List<ResolvedPoint> points,
                boolean hasProgress, int progressValue, boolean indeterminate, Boolean styledByProgress,
                Icon trackerIcon, Icon startIcon, Icon endIcon) {}

        @Override
        public void applyShortCriticalText(Notification.Builder builder, String shortCriticalText) {}

        @Override
        public boolean canPostPromotedNotifications() {
            return false;
        }

        @Override
        public boolean hasPromotableCharacteristics(Notification notification) {
            return false;
        }
    };

    /** Resolved progress segment ready for Android 16 {@link Notification.ProgressStyle.Segment}. */
    public static final class ResolvedSegment {
        public final int length;
        public final Integer argbColor;

        public ResolvedSegment(int length, Integer argbColor) {
            this.length = length;
            this.argbColor = argbColor;
        }
    }

    /** Resolved milestone point ready for Android 16 {@link Notification.ProgressStyle.Point}. */
    public static final class ResolvedPoint {
        public final int position;
        public final Integer argbColor;

        public ResolvedPoint(int position, Integer argbColor) {
            this.position = position;
            this.argbColor = argbColor;
        }
    }

    /** Immutable snapshot of the notification parameters built for an active or ended Live Activity. */
    public static final class BuiltLiveUpdate {
        public final String activityId, channelId, title, subtitle, shortCriticalText, url;
        public final int notificationId, smallIconResId, progressValue, progressMax;
        public final boolean ongoing, onlyAlertOnce, requestPromotedOngoing, usesProgressStyle;
        public final boolean hasProgress, progressIndeterminate, hasTrackerIcon, hasStartIcon, hasEndIcon, isPromoted;
        public final Boolean styledByProgress;
        public final LiveUpdateTypes.LiveActivityTimer timer;
        public final List<ResolvedSegment> segments;
        public final List<ResolvedPoint> points;
        public final List<LiveUpdateTypes.LiveActivityAction> actions;
        public final long timeoutAfterMs;

        BuiltLiveUpdate(
                String activityId, int notificationId, String channelId, int smallIconResId,
                String title, String subtitle, String shortCriticalText, boolean ongoing,
                boolean onlyAlertOnce, boolean requestPromotedOngoing, boolean usesProgressStyle,
                boolean hasProgress, int progressValue, int progressMax, boolean progressIndeterminate,
                List<ResolvedSegment> segments, List<ResolvedPoint> points, Boolean styledByProgress,
                boolean hasTrackerIcon, boolean hasStartIcon, boolean hasEndIcon,
                LiveUpdateTypes.LiveActivityTimer timer, String url,
                List<LiveUpdateTypes.LiveActivityAction> actions, boolean isPromoted, long timeoutAfterMs) {
            this.activityId = activityId; this.notificationId = notificationId;
            this.channelId = channelId; this.smallIconResId = smallIconResId;
            this.title = title; this.subtitle = subtitle; this.shortCriticalText = shortCriticalText;
            this.ongoing = ongoing; this.onlyAlertOnce = onlyAlertOnce;
            this.requestPromotedOngoing = requestPromotedOngoing; this.usesProgressStyle = usesProgressStyle;
            this.hasProgress = hasProgress; this.progressValue = progressValue;
            this.progressMax = progressMax; this.progressIndeterminate = progressIndeterminate;
            this.segments = Collections.unmodifiableList(new ArrayList<>(segments));
            this.points = Collections.unmodifiableList(new ArrayList<>(points));
            this.styledByProgress = styledByProgress;
            this.hasTrackerIcon = hasTrackerIcon; this.hasStartIcon = hasStartIcon; this.hasEndIcon = hasEndIcon;
            this.timer = timer; this.url = url;
            this.actions = Collections.unmodifiableList(new ArrayList<>(actions));
            this.isPromoted = isPromoted; this.timeoutAfterMs = timeoutAfterMs;
        }
    }

    /** Injectable notification dispatch seam so JVM tests verify full behavior without a real OS service. */
    public interface NotificationSink {
        void ensureChannel(String channelId, String name, String description, int importance);
        void notify(int notificationId, Notification notification, BuiltLiveUpdate built);
        void cancel(int notificationId);

        default boolean areNotificationsEnabled() {
            return true;
        }

        default Set<Integer> activeNotificationIds() {
            return null;
        }
    }

    /** Injectable API 36 style & promotion hook compiled against {@code compileSdk = 36}. */
    public interface Api36Adapter {
        void applyProgressStyle(
                Notification.Builder builder, List<ResolvedSegment> segments, List<ResolvedPoint> points,
                boolean hasProgress, int progressValue, boolean indeterminate, Boolean styledByProgress,
                Icon trackerIcon, Icon startIcon, Icon endIcon);
        void applyShortCriticalText(Notification.Builder builder, String shortCriticalText);
        boolean canPostPromotedNotifications();
        boolean hasPromotableCharacteristics(Notification notification);
    }

    /** Clock seam for deterministic {@code AfterDate} dismissal tests. */
    @FunctionalInterface
    public interface Clock {
        long currentTimeMillis();
    }

    private static final class ActiveRecord {
        final String activityId;
        final int notificationId;
        final String kind;
        long lastRev;
        WidgetTypes.LiveActivitySummary lastSummary;
        boolean isPromoted;
        boolean ended;

        ActiveRecord(String activityId, int notificationId, String kind, long lastRev,
                WidgetTypes.LiveActivitySummary lastSummary, boolean isPromoted) {
            this.activityId = activityId;
            this.notificationId = notificationId;
            this.kind = kind;
            this.lastRev = lastRev;
            this.lastSummary = lastSummary;
            this.isPromoted = isPromoted;
        }
    }

    private final Context appContext;
    private final NotificationSink sink;
    private final Api36Adapter api36Adapter;
    private final Clock clock;
    private final int sdkInt;
    private final LiveUpdateStore store;
    private final Object persistLock = new Object();
    private volatile int smallIconResIdOverride;
    private final ConcurrentHashMap<String, ActiveRecord> active = new ConcurrentHashMap<>();

    public NvLiveUpdateManager(Context context) {
        this(context, 0);
    }

    public NvLiveUpdateManager(Context context, int smallIconResId) {
        this(
                context,
                new LiveUpdatePlatform.AndroidNotificationSink(context),
                Build.VERSION.SDK_INT >= API_LEVEL_ANDROID_16
                        ? new LiveUpdatePlatform.PlatformApi36Adapter(context)
                        : NOOP_API36_ADAPTER,
                System::currentTimeMillis,
                Build.VERSION.SDK_INT,
                smallIconResId,
                resolveStoreDir(context));
    }

    public NvLiveUpdateManager(
            Context context, NotificationSink sink, Api36Adapter api36Adapter, Clock clock, int sdkInt) {
        this(context, sink, api36Adapter, clock, sdkInt, 0, null);
    }

    public NvLiveUpdateManager(
            Context context, NotificationSink sink, Api36Adapter api36Adapter, Clock clock, int sdkInt,
            int smallIconResId) {
        this(context, sink, api36Adapter, clock, sdkInt, smallIconResId, null);
    }

    public NvLiveUpdateManager(
            Context context, NotificationSink sink, Api36Adapter api36Adapter, Clock clock, int sdkInt,
            int smallIconResId, File persistenceDir) {
        Objects.requireNonNull(context, "context");
        final Context app = context.getApplicationContext();
        this.appContext = app != null ? app : context;
        this.sink = Objects.requireNonNull(sink, "sink");
        this.api36Adapter = Objects.requireNonNull(api36Adapter, "api36Adapter");
        this.clock = Objects.requireNonNull(clock, "clock");
        this.sdkInt = sdkInt;
        this.smallIconResIdOverride = smallIconResId;
        this.store = new LiveUpdateStore(persistenceDir);
        restorePersistedRecords();
    }

    private static File resolveStoreDir(Context context) {
        try {
            return new File(NvWidgetsHost.resolveSharedContainerDir(context));
        } catch (RuntimeException ignored) {
            return null;
        }
    }

    private void restorePersistedRecords() {
        final List<LiveUpdateStore.PersistedRecord> restored = store.load(sink.activeNotificationIds());
        for (LiveUpdateStore.PersistedRecord rec : restored) {
            active.put(rec.activityId, new ActiveRecord(
                    rec.activityId, rec.notificationId, rec.kind, rec.lastRev, rec.lastSummary, rec.isPromoted));
        }
    }

    private void persistActiveSnapshot() {
        synchronized (persistLock) {
            final List<LiveUpdateStore.PersistedRecord> snapshot = new ArrayList<>(active.size());
            for (ActiveRecord rec : active.values()) {
                synchronized (rec) {
                    if (!rec.ended) {
                        snapshot.add(new LiveUpdateStore.PersistedRecord(
                                rec.activityId, rec.notificationId, rec.kind, rec.lastRev, rec.lastSummary, rec.isPromoted));
                    }
                }
            }
            store.save(snapshot);
        }
    }

    public void setSmallIconResId(int smallIconResId) { this.smallIconResIdOverride = smallIconResId; }
    public int getSmallIconResId() { return smallIconResIdOverride; }
    Api36Adapter api36Adapter() { return api36Adapter; }
    public boolean isActive(String activityId) { return activityId != null && active.containsKey(activityId); }
    public int activeCount() { return active.size(); }

    /** Computes a deterministic, positive non-zero notification ID from {@code activityId} using XXH64. */
    public static int notificationIdFor(String activityId) {
        Objects.requireNonNull(activityId, "activityId");
        final byte[] utf8 = WireCodec.utf8BytesStrict(activityId);
        final long h = Xxh64.hash(utf8, 0, utf8.length, NOTIFICATION_ID_HASH_SEED);
        final int folded = (int) (h ^ (h >>> 32)) & 0x7FFF_FFFF;
        return folded == 0 ? 1 : folded;
    }

    /** Queries current OS support, notification permission, and API 36+ promotion status. */
    public LiveUpdateTypes.LiveActivityCapabilities capabilities() {
        final boolean enabled = sink.areNotificationsEnabled();
        final boolean isApi36Plus = sdkInt >= API_LEVEL_ANDROID_16;
        final boolean promoted = isApi36Plus && enabled && api36Adapter.canPostPromotedNotifications();
        return new LiveUpdateTypes.LiveActivityCapabilities(
                /* supported= */ true,
                enabled,
                promoted,
                /* supportsProgressStyle= */ isApi36Plus,
                /* supportsRemotePush= */ true);
    }

    /** Returns currently active Live Activities tracked by this manager. */
    public List<LiveUpdateTypes.ActiveLiveActivityInfo> activeLiveActivities() {
        final List<LiveUpdateTypes.ActiveLiveActivityInfo> out = new ArrayList<>(active.size());
        for (ActiveRecord rec : active.values()) {
            synchronized (rec) {
                if (!rec.ended) {
                    out.add(new LiveUpdateTypes.ActiveLiveActivityInfo(
                            rec.activityId, rec.kind, rec.lastRev, rec.isPromoted));
                }
            }
        }
        return out;
    }

    /** Starts a Live Activity and posts an ongoing (API 36+ promoted) notification. */
    public String startLiveActivity(WidgetTypes.LiveActivityStartRequest req) {
        Objects.requireNonNull(req, "req");
        if (req.kind.trim().isEmpty()) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code, "live activity kind must be non-empty");
        }
        LiveUpdateSupport.validateStateBytes(req.stateBytes(), "state_bytes");

        final String activityId = req.instanceId.trim().isEmpty()
                ? req.kind + ":" + UUID.randomUUID().toString()
                : req.kind + ":" + req.instanceId;
        final int notificationId = notificationIdFor(activityId);
        final ActiveRecord prev = active.remove(activityId);
        if (prev != null) {
            synchronized (prev) {
                prev.ended = true;
            }
        }
        final ActiveRecord record = new ActiveRecord(activityId, notificationId, req.kind, req.rev, req.summary, false);
        synchronized (record) {
            active.put(activityId, record);
            try {
                ensureChannel();
                record.isPromoted = postActiveNotification(record, req.rev, req.summary, false);
            } catch (RuntimeException | Error e) {
                record.ended = true;
                active.remove(activityId, record);
                throw e;
            }
        }
        persistActiveSnapshot();
        return activityId;
    }

    /** Updates an existing active Live Activity in place with {@code setOnlyAlertOnce(true)}. */
    public void updateLiveActivity(WidgetTypes.LiveActivityUpdateRequest req) {
        Objects.requireNonNull(req, "req");
        if (req.activityId.trim().isEmpty()) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code, "live activity activity_id must be non-empty");
        }
        LiveUpdateSupport.validateStateBytes(req.stateBytes(), "state_bytes");

        final ActiveRecord record = active.get(req.activityId);
        if (record == null) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.NOT_FOUND.code, "unknown live activity: " + req.activityId);
        }

        synchronized (record) {
            if (record.ended) {
                throw new WireCodec.DirectException(
                        WireCodec.ModStatus.NOT_FOUND.code, "live activity already ended: " + req.activityId);
            }
            if (Long.compareUnsigned(req.rev, record.lastRev) < 0) {
                return;
            }
            final WidgetTypes.LiveActivitySummary effectiveSummary =
                    req.summary != null ? req.summary : record.lastSummary;
            ensureChannel();
            record.isPromoted = postActiveNotification(record, req.rev, effectiveSummary, true);
            record.lastRev = req.rev;
            record.lastSummary = effectiveSummary;
        }
        persistActiveSnapshot();
    }

    /** Ends an active Live Activity honoring {@link WidgetTypes.LiveActivityDismissalPolicy}. */
    public void endLiveActivity(WidgetTypes.LiveActivityEndRequest req) {
        Objects.requireNonNull(req, "req");
        if (req.activityId.trim().isEmpty()) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code, "live activity activity_id must be non-empty");
        }
        LiveUpdateSupport.validateStateBytes(req.finalStateBytes(), "final_state_bytes");

        final ActiveRecord record = active.get(req.activityId);
        if (record == null) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.NOT_FOUND.code, "unknown live activity: " + req.activityId);
        }

        synchronized (record) {
            if (record.ended) {
                throw new WireCodec.DirectException(
                        WireCodec.ModStatus.NOT_FOUND.code, "live activity already ended: " + req.activityId);
            }
            if (Long.compareUnsigned(req.finalRev, record.lastRev) < 0) {
                throw new WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code,
                        "stale final_rev " + Long.toUnsignedString(req.finalRev)
                                + " < last_rev " + Long.toUnsignedString(record.lastRev));
            }

            if (req.dismissalPolicy == WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE) {
                sink.cancel(record.notificationId);
            } else {
                long timeoutAfterMs = 0L;
                if (req.dismissalPolicy == WidgetTypes.LiveActivityDismissalPolicy.AFTER_DATE
                        && req.dismissAfterEpochS != null) {
                    final long delayMs =
                            LiveUpdateSupport.saturatingDelayMs(req.dismissAfterEpochS, clock.currentTimeMillis());
                    if (delayMs <= 0L) {
                        sink.cancel(record.notificationId);
                    } else {
                        timeoutAfterMs = delayMs;
                        final WidgetTypes.LiveActivitySummary effectiveSummary =
                                req.summary != null ? req.summary : record.lastSummary;
                        ensureChannel();
                        postFinalNotification(record, req.finalRev, effectiveSummary, timeoutAfterMs);
                    }
                } else {
                    final WidgetTypes.LiveActivitySummary effectiveSummary =
                            req.summary != null ? req.summary : record.lastSummary;
                    ensureChannel();
                    postFinalNotification(record, req.finalRev, effectiveSummary, timeoutAfterMs);
                }
            }
            record.lastRev = req.finalRev;
            record.ended = true;
            active.remove(req.activityId, record);
        }
        persistActiveSnapshot();
    }

    private boolean canUseApi26Platform() {
        return sdkInt >= Build.VERSION_CODES.O && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O;
    }

    private void ensureChannel() {
        if (sdkInt >= Build.VERSION_CODES.O) {
            sink.ensureChannel(CHANNEL_ID, CHANNEL_NAME, CHANNEL_DESCRIPTION, NotificationManager.IMPORTANCE_DEFAULT);
        }
    }

    private boolean postActiveNotification(
            ActiveRecord record, long rev, WidgetTypes.LiveActivitySummary summary, boolean isUpdate) {
        final String title = LiveUpdateSupport.resolveTitle(summary, record.kind);
        final String subtitle = LiveUpdateSupport.resolveOptionalText(summary != null ? summary.subtitle : null);
        final String shortCritical =
                LiveUpdateSupport.resolveOptionalText(summary != null ? summary.shortCriticalText : null);
        final boolean hasProgress = summary != null && summary.progress != null && Float.isFinite(summary.progress);
        final float clampedProgress = hasProgress ? LiveUpdateSupport.clamp01(summary.progress) : 0f;
        final boolean isAndroid16Plus = sdkInt >= API_LEVEL_ANDROID_16;
        final int smallIconResId = LiveUpdateSupport.resolveSmallIcon(
                appContext, smallIconResIdOverride, META_DATA_SMALL_ICON);
        final String url = LiveUpdateSupport.resolveOptionalText(summary != null ? summary.url : null);
        final LiveUpdateTypes.LiveActivityTimer timer = summary != null ? summary.timer : null;
        final List<LiveUpdateTypes.LiveActivityAction> actions = LiveUpdateSupport.resolveActions(summary);

        final Notification.Builder builder = createBuilder();
        builder.setSmallIcon(smallIconResId)
                .setContentTitle(title)
                .setOngoing(true)
                .setOnlyAlertOnce(isUpdate)
                .setGroupSummary(false);
        if (canUseApi26Platform()) {
            LiveUpdatePlatform.Api26Impl.setColorized(builder, false);
        }
        if (subtitle != null) {
            builder.setContentText(subtitle);
        }
        if (summary != null && summary.accentRgba != null) {
            builder.setColor(WidgetTypes.packedRgbaToArgb(summary.accentRgba));
        }
        applyTimer(builder, timer);
        applyContentAndActions(builder, record.activityId, record.kind, url, actions);

        final Bundle extras = new Bundle();
        extras.putString(EXTRA_ACTIVITY_ID, record.activityId);
        extras.putString(EXTRA_ACTIVITY_KIND, record.kind);
        extras.putLong(EXTRA_ACTIVITY_REV, rev);
        if (isAndroid16Plus) {
            extras.putBoolean(EXTRA_REQUEST_PROMOTED_ONGOING, true);
        }
        builder.addExtras(extras);

        final List<ResolvedSegment> resolvedSegments;
        final List<ResolvedPoint> resolvedPoints;
        final int progressValue;
        final int progressMax;
        final boolean indeterminate;
        final Boolean styledByProgress = summary != null ? summary.styledByProgress : null;
        Icon trackerIcon = null;
        Icon startIcon = null;
        Icon endIcon = null;

        if (isAndroid16Plus) {
            resolvedSegments = LiveUpdateSupport.resolveSegmentsForProgressStyle(summary);
            if (!resolvedSegments.isEmpty()) {
                int total = 0;
                for (ResolvedSegment seg : resolvedSegments) total += seg.length;
                progressMax = total;
            } else {
                progressMax = hasProgress ? PROGRESS_MAX_DEFAULT : 100;
            }
            resolvedPoints = LiveUpdateSupport.resolvePointsForProgressStyle(summary, progressMax);
            if (hasProgress) {
                progressValue = Math.round(clampedProgress * progressMax);
                indeterminate = false;
            } else {
                progressValue = 0;
                indeterminate = true;
            }
            if (summary != null) {
                trackerIcon = LiveUpdateIntents.resolveIcon(appContext, summary.trackerIconUri);
                startIcon = LiveUpdateIntents.resolveIcon(appContext, summary.startIconUri);
                endIcon = LiveUpdateIntents.resolveIcon(appContext, summary.endIconUri);
            }
            api36Adapter.applyProgressStyle(
                    builder, resolvedSegments, resolvedPoints, hasProgress, progressValue, indeterminate,
                    styledByProgress, trackerIcon, startIcon, endIcon);
            if (shortCritical != null) {
                api36Adapter.applyShortCriticalText(builder, shortCritical);
            }
        } else {
            resolvedSegments = Collections.emptyList();
            resolvedPoints = Collections.emptyList();
            progressMax = PROGRESS_MAX_DEFAULT;
            progressValue = hasProgress ? Math.round(clampedProgress * PROGRESS_MAX_DEFAULT) : 0;
            indeterminate = false;
            if (hasProgress) {
                builder.setProgress(PROGRESS_MAX_DEFAULT, progressValue, false);
            }
        }

        final Notification notification = builder.build();
        final boolean isPromoted = isAndroid16Plus && api36Adapter.hasPromotableCharacteristics(notification);
        final BuiltLiveUpdate built = new BuiltLiveUpdate(
                record.activityId, record.notificationId, CHANNEL_ID, smallIconResId,
                title, subtitle, shortCritical, true, isUpdate, isAndroid16Plus, isAndroid16Plus,
                hasProgress, progressValue, progressMax, indeterminate,
                resolvedSegments, resolvedPoints, styledByProgress,
                trackerIcon != null, startIcon != null, endIcon != null,
                timer, url, actions, isPromoted, 0L);
        sink.notify(record.notificationId, notification, built);
        return isPromoted;
    }

    private void postFinalNotification(
            ActiveRecord record, long finalRev, WidgetTypes.LiveActivitySummary summary, long timeoutAfterMs) {
        final String title = LiveUpdateSupport.resolveTitle(summary, record.kind);
        final String subtitle = LiveUpdateSupport.resolveOptionalText(summary != null ? summary.subtitle : null);
        final boolean hasProgress = summary != null && summary.progress != null && Float.isFinite(summary.progress);
        final float clampedProgress = hasProgress ? LiveUpdateSupport.clamp01(summary.progress) : 0f;
        final int progressValue = hasProgress ? Math.round(clampedProgress * PROGRESS_MAX_DEFAULT) : 0;
        final int smallIconResId = LiveUpdateSupport.resolveSmallIcon(
                appContext, smallIconResIdOverride, META_DATA_SMALL_ICON);
        final String url = LiveUpdateSupport.resolveOptionalText(summary != null ? summary.url : null);

        final Notification.Builder builder = createBuilder();
        builder.setSmallIcon(smallIconResId)
                .setContentTitle(title)
                .setOngoing(false)
                .setAutoCancel(true)
                .setOnlyAlertOnce(true)
                .setGroupSummary(false);
        if (canUseApi26Platform()) {
            LiveUpdatePlatform.Api26Impl.setColorized(builder, false);
        }
        if (subtitle != null) {
            builder.setContentText(subtitle);
        }
        if (summary != null && summary.accentRgba != null) {
            builder.setColor(WidgetTypes.packedRgbaToArgb(summary.accentRgba));
        }
        if (hasProgress) {
            builder.setProgress(PROGRESS_MAX_DEFAULT, progressValue, false);
        }
        if (timeoutAfterMs > 0L && canUseApi26Platform()) {
            LiveUpdatePlatform.Api26Impl.setTimeoutAfter(builder, timeoutAfterMs);
        }
        applyContentAndActions(builder, record.activityId, record.kind, url, Collections.emptyList());

        final Bundle extras = new Bundle();
        extras.putString(EXTRA_ACTIVITY_ID, record.activityId);
        extras.putString(EXTRA_ACTIVITY_KIND, record.kind);
        extras.putLong(EXTRA_ACTIVITY_REV, finalRev);
        builder.addExtras(extras);

        final Notification notification = builder.build();
        final BuiltLiveUpdate built = new BuiltLiveUpdate(
                record.activityId, record.notificationId, CHANNEL_ID, smallIconResId,
                title, subtitle, null, false, true, false, false,
                hasProgress, progressValue, PROGRESS_MAX_DEFAULT, false,
                Collections.emptyList(), Collections.emptyList(), null,
                false, false, false, null, url, Collections.emptyList(), false, timeoutAfterMs);
        sink.notify(record.notificationId, notification, built);
    }

    private void applyTimer(Notification.Builder builder, LiveUpdateTypes.LiveActivityTimer timer) {
        if (timer == null) {
            return;
        }
        builder.setWhen(timer.targetUnixMs)
                .setShowWhen(true)
                .setUsesChronometer(true)
                .setChronometerCountDown(timer.countDown);
    }

    private void applyContentAndActions(
            Notification.Builder builder,
            String activityId,
            String kind,
            String url,
            List<LiveUpdateTypes.LiveActivityAction> actions) {
        final PendingIntent contentIntent = LiveUpdateIntents.buildContentIntent(appContext, activityId, kind, url);
        if (contentIntent != null) {
            builder.setContentIntent(contentIntent);
        }
        for (LiveUpdateTypes.LiveActivityAction action : actions) {
            final PendingIntent actionPi = LiveUpdateIntents.buildActionIntent(appContext, activityId, kind, action);
            if (actionPi != null) {
                builder.addAction(new Notification.Action.Builder((Icon) null, action.label, actionPi).build());
            }
        }
    }

    @SuppressWarnings("deprecation")
    private Notification.Builder createBuilder() {
        if (canUseApi26Platform()) {
            return LiveUpdatePlatform.Api26Impl.createBuilder(appContext, CHANNEL_ID);
        }
        return new Notification.Builder(appContext);
    }

    static long saturatingDelayMs(long targetEpochS, long nowMs) {
        return LiveUpdateSupport.saturatingDelayMs(targetEpochS, nowMs);
    }
}
