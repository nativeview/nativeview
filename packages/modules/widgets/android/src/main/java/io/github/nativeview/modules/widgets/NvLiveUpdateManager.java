package io.github.nativeview.modules.widgets;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.content.Context;
import android.os.Build;
import android.os.Bundle;
import io.github.nativeview.host.WireCodec;
import io.github.nativeview.host.Xxh64;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Objects;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Android 16+ Live Updates manager ({@code Notification.ProgressStyle} + promoted ongoing
 * notifications) with graceful API 24–35 ongoing progress notification fallback.
 *
 * <p>Strictly obeys Android 16's promotability rules:
 * <ul>
 *   <li>Dedicated channel {@value #CHANNEL_ID} with {@code IMPORTANCE_DEFAULT} (never {@code IMPORTANCE_MIN}).
 *   <li>Ongoing flag ({@code setOngoing(true)}), non-empty title, and small icon.
 *   <li>Zero {@code customContentView}/{@code RemoteViews}, never colorized, never a group summary.
 *   <li>Requests promotion via {@value #EXTRA_REQUEST_PROMOTED_ONGOING} and applies
 *       {@link Notification.ProgressStyle} + {@code setShortCriticalText} on API 36+.
 * </ul>
 */
public final class NvLiveUpdateManager {
    public static final String CHANNEL_ID = "nv_live_updates";
    public static final String CHANNEL_NAME = "Live Updates";
    public static final String CHANNEL_DESCRIPTION = "Live progress and ongoing activity updates";

    /** Platform extras key ({@code Notification.EXTRA_REQUEST_PROMOTED_ONGOING} from API 36.1 / Android 16). */
    public static final String EXTRA_REQUEST_PROMOTED_ONGOING = "android.requestPromotedOngoing";
    public static final String EXTRA_ACTIVITY_ID = "io.github.nativeview.widgets.EXTRA_ACTIVITY_ID";
    public static final String EXTRA_ACTIVITY_KIND = "io.github.nativeview.widgets.EXTRA_ACTIVITY_KIND";
    public static final String EXTRA_ACTIVITY_REV = "io.github.nativeview.widgets.EXTRA_ACTIVITY_REV";

    public static final int API_LEVEL_ANDROID_16 = 36;
    public static final int PROGRESS_MAX_DEFAULT = 1_000;
    private static final int MAX_SCALED_SEGMENT_TOTAL = 1_000_000;
    private static final long NOTIFICATION_ID_HASH_SEED = 0x4E56_4C49_5645_5550L;

    /** Resolved progress segment ready for Android 16 {@link Notification.ProgressStyle.Segment}. */
    public static final class ResolvedSegment {
        public final int length;
        public final Integer argbColor;

        public ResolvedSegment(int length, Integer argbColor) {
            this.length = length;
            this.argbColor = argbColor;
        }
    }

    /** Immutable snapshot of the notification parameters built for an active or ended Live Activity. */
    public static final class BuiltLiveUpdate {
        public final String activityId;
        public final int notificationId;
        public final String channelId;
        public final String title;
        public final String subtitle;
        public final String shortCriticalText;
        public final boolean ongoing;
        public final boolean onlyAlertOnce;
        public final boolean requestPromotedOngoing;
        public final boolean usesProgressStyle;
        public final boolean hasProgress;
        public final int progressValue;
        public final int progressMax;
        public final boolean progressIndeterminate;
        public final List<ResolvedSegment> segments;
        public final long timeoutAfterMs;

        BuiltLiveUpdate(
                String activityId, int notificationId, String channelId, String title, String subtitle,
                String shortCriticalText, boolean ongoing, boolean onlyAlertOnce, boolean requestPromotedOngoing,
                boolean usesProgressStyle, boolean hasProgress, int progressValue, int progressMax,
                boolean progressIndeterminate, List<ResolvedSegment> segments, long timeoutAfterMs) {
            this.activityId = activityId;
            this.notificationId = notificationId;
            this.channelId = channelId;
            this.title = title;
            this.subtitle = subtitle;
            this.shortCriticalText = shortCriticalText;
            this.ongoing = ongoing;
            this.onlyAlertOnce = onlyAlertOnce;
            this.requestPromotedOngoing = requestPromotedOngoing;
            this.usesProgressStyle = usesProgressStyle;
            this.hasProgress = hasProgress;
            this.progressValue = progressValue;
            this.progressMax = progressMax;
            this.progressIndeterminate = progressIndeterminate;
            this.segments = Collections.unmodifiableList(new ArrayList<>(segments));
            this.timeoutAfterMs = timeoutAfterMs;
        }
    }

    /** Injectable notification dispatch seam so JVM tests verify full behavior without a real OS service. */
    public interface NotificationSink {
        void ensureChannel(String channelId, String name, String description, int importance);
        void notify(int notificationId, Notification notification, BuiltLiveUpdate built);
        void cancel(int notificationId);
    }

    /** Injectable API 36 style hook compiled against {@code compileSdk = 36} for zero-reflection live runs. */
    public interface Api36Adapter {
        void applyProgressStyle(
                Notification.Builder builder, List<ResolvedSegment> segments,
                boolean hasProgress, int progressValue, boolean indeterminate);
        void applyShortCriticalText(Notification.Builder builder, String shortCriticalText);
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

        ActiveRecord(String activityId, int notificationId, String kind, long lastRev,
                WidgetTypes.LiveActivitySummary lastSummary) {
            this.activityId = activityId;
            this.notificationId = notificationId;
            this.kind = kind;
            this.lastRev = lastRev;
            this.lastSummary = lastSummary;
        }
    }

    private final Context appContext;
    private final NotificationSink sink;
    private final Api36Adapter api36Adapter;
    private final Clock clock;
    private final int sdkInt;
    private final ConcurrentHashMap<String, ActiveRecord> active = new ConcurrentHashMap<>();

    public NvLiveUpdateManager(Context context) {
        this(context, new AndroidNotificationSink(context), new PlatformApi36Adapter(), System::currentTimeMillis, Build.VERSION.SDK_INT);
    }

    public NvLiveUpdateManager(
            Context context,
            NotificationSink sink,
            Api36Adapter api36Adapter,
            Clock clock,
            int sdkInt) {
        Objects.requireNonNull(context, "context");
        final Context app = context.getApplicationContext();
        this.appContext = app != null ? app : context;
        this.sink = Objects.requireNonNull(sink, "sink");
        this.api36Adapter = Objects.requireNonNull(api36Adapter, "api36Adapter");
        this.clock = Objects.requireNonNull(clock, "clock");
        this.sdkInt = sdkInt;
    }

    /** Computes a deterministic, positive non-zero notification ID from {@code activityId} using XXH64. */
    public static int notificationIdFor(String activityId) {
        Objects.requireNonNull(activityId, "activityId");
        final byte[] utf8 = WireCodec.utf8BytesStrict(activityId);
        final long h = Xxh64.hash(utf8, 0, utf8.length, NOTIFICATION_ID_HASH_SEED);
        final int folded = (int) (h ^ (h >>> 32)) & 0x7FFF_FFFF;
        return folded == 0 ? 1 : folded;
    }

    /** Returns {@code true} when {@code activityId} is currently tracked as active. */
    public boolean isActive(String activityId) {
        return activityId != null && active.containsKey(activityId);
    }

    /** Returns the number of currently tracked active Live Activities. */
    public int activeCount() {
        return active.size();
    }

    /** Starts a Live Activity and posts an ongoing (API 36+ promoted) notification. */
    public String startLiveActivity(WidgetTypes.LiveActivityStartRequest req) {
        Objects.requireNonNull(req, "req");
        if (req.kind.trim().isEmpty()) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code, "live activity kind must be non-empty");
        }
        validateStateBytes(req.stateBytes(), "state_bytes");

        final String activityId = req.instanceId.trim().isEmpty()
                ? req.kind + ":" + UUID.randomUUID().toString()
                : req.kind + ":" + req.instanceId;
        final int notificationId = notificationIdFor(activityId);
        final ActiveRecord record = new ActiveRecord(activityId, notificationId, req.kind, req.rev, req.summary);
        active.put(activityId, record);

        ensureChannel();
        postActiveNotification(record, req.rev, req.summary, false);
        return activityId;
    }

    /** Updates an existing active Live Activity in place with {@code setOnlyAlertOnce(true)}. */
    public void updateLiveActivity(WidgetTypes.LiveActivityUpdateRequest req) {
        Objects.requireNonNull(req, "req");
        if (req.activityId.trim().isEmpty()) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code, "live activity activity_id must be non-empty");
        }
        validateStateBytes(req.stateBytes(), "state_bytes");

        final ActiveRecord record = active.get(req.activityId);
        if (record == null) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.NOT_FOUND.code, "unknown live activity: " + req.activityId);
        }

        final WidgetTypes.LiveActivitySummary effectiveSummary;
        synchronized (record) {
            if (Long.compareUnsigned(req.rev, record.lastRev) < 0) {
                return;
            }
            record.lastRev = req.rev;
            if (req.summary != null) {
                record.lastSummary = req.summary;
            }
            effectiveSummary = record.lastSummary;
        }

        ensureChannel();
        postActiveNotification(record, req.rev, effectiveSummary, true);
    }

    /** Ends an active Live Activity honoring {@link WidgetTypes.LiveActivityDismissalPolicy}. */
    public void endLiveActivity(WidgetTypes.LiveActivityEndRequest req) {
        Objects.requireNonNull(req, "req");
        if (req.activityId.trim().isEmpty()) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code, "live activity activity_id must be non-empty");
        }
        validateStateBytes(req.finalStateBytes(), "final_state_bytes");

        final ActiveRecord record = active.remove(req.activityId);
        if (record == null) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.NOT_FOUND.code, "unknown live activity: " + req.activityId);
        }

        if (req.dismissalPolicy == WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE) {
            sink.cancel(record.notificationId);
            return;
        }

        long timeoutAfterMs = 0L;
        if (req.dismissalPolicy == WidgetTypes.LiveActivityDismissalPolicy.AFTER_DATE
                && req.dismissAfterEpochS != null) {
            final long delayMs = saturatingDelayMs(req.dismissAfterEpochS, clock.currentTimeMillis());
            if (delayMs <= 0L) {
                sink.cancel(record.notificationId);
                return;
            }
            timeoutAfterMs = delayMs;
        }

        final WidgetTypes.LiveActivitySummary effectiveSummary;
        synchronized (record) {
            effectiveSummary = req.summary != null ? req.summary : record.lastSummary;
        }
        ensureChannel();
        postFinalNotification(record, req.finalRev, effectiveSummary, timeoutAfterMs);
    }

    private void ensureChannel() {
        if (sdkInt >= Build.VERSION_CODES.O) {
            sink.ensureChannel(CHANNEL_ID, CHANNEL_NAME, CHANNEL_DESCRIPTION, NotificationManager.IMPORTANCE_DEFAULT);
        }
    }

    private void postActiveNotification(
            ActiveRecord record,
            long rev,
            WidgetTypes.LiveActivitySummary summary,
            boolean isUpdate) {
        final String title = resolveTitle(summary, record.kind);
        final String subtitle = resolveOptionalText(summary != null ? summary.subtitle : null);
        final String shortCritical = resolveOptionalText(summary != null ? summary.shortCriticalText : null);
        final boolean hasProgress = summary != null && summary.progress != null && Float.isFinite(summary.progress);
        final float clampedProgress = hasProgress ? clamp01(summary.progress) : 0f;
        final boolean isAndroid16Plus = sdkInt >= API_LEVEL_ANDROID_16;

        final Notification.Builder builder = createBuilder();
        builder.setSmallIcon(resolveSmallIcon())
                .setContentTitle(title)
                .setOngoing(true)
                .setOnlyAlertOnce(isUpdate)
                .setGroupSummary(false);
        if (sdkInt >= Build.VERSION_CODES.O) {
            builder.setColorized(false);
        }

        if (subtitle != null) {
            builder.setContentText(subtitle);
        }
        if (summary != null && summary.accentRgba != null) {
            builder.setColor(WidgetTypes.packedRgbaToArgb(summary.accentRgba));
        }

        final Bundle extras = new Bundle();
        extras.putString(EXTRA_ACTIVITY_ID, record.activityId);
        extras.putString(EXTRA_ACTIVITY_KIND, record.kind);
        extras.putLong(EXTRA_ACTIVITY_REV, rev);
        if (isAndroid16Plus) {
            extras.putBoolean(EXTRA_REQUEST_PROMOTED_ONGOING, true);
        }
        builder.addExtras(extras);

        final List<ResolvedSegment> resolvedSegments;
        final int progressValue;
        final int progressMax;
        final boolean indeterminate;

        if (isAndroid16Plus) {
            resolvedSegments = resolveSegmentsForProgressStyle(summary);
            if (!resolvedSegments.isEmpty()) {
                int total = 0;
                for (ResolvedSegment seg : resolvedSegments) {
                    total += seg.length;
                }
                progressMax = total;
            } else {
                progressMax = PROGRESS_MAX_DEFAULT;
            }
            if (hasProgress) {
                progressValue = Math.round(clampedProgress * progressMax);
                indeterminate = false;
            } else {
                progressValue = 0;
                indeterminate = true;
            }
            api36Adapter.applyProgressStyle(builder, resolvedSegments, hasProgress, progressValue, indeterminate);
            if (shortCritical != null) {
                api36Adapter.applyShortCriticalText(builder, shortCritical);
            }
        } else {
            resolvedSegments = Collections.emptyList();
            progressMax = PROGRESS_MAX_DEFAULT;
            progressValue = hasProgress ? Math.round(clampedProgress * PROGRESS_MAX_DEFAULT) : 0;
            indeterminate = false;
            if (hasProgress) {
                builder.setProgress(PROGRESS_MAX_DEFAULT, progressValue, false);
            }
        }

        final Notification notification = builder.build();
        final BuiltLiveUpdate built = new BuiltLiveUpdate(
                record.activityId,
                record.notificationId,
                CHANNEL_ID,
                title,
                subtitle,
                shortCritical,
                true,
                isUpdate,
                isAndroid16Plus,
                isAndroid16Plus,
                hasProgress,
                progressValue,
                progressMax,
                indeterminate,
                resolvedSegments,
                0L);
        sink.notify(record.notificationId, notification, built);
    }

    private void postFinalNotification(
            ActiveRecord record,
            long finalRev,
            WidgetTypes.LiveActivitySummary summary,
            long timeoutAfterMs) {
        final String title = resolveTitle(summary, record.kind);
        final String subtitle = resolveOptionalText(summary != null ? summary.subtitle : null);
        final boolean hasProgress = summary != null && summary.progress != null && Float.isFinite(summary.progress);
        final float clampedProgress = hasProgress ? clamp01(summary.progress) : 0f;
        final int progressValue = hasProgress ? Math.round(clampedProgress * PROGRESS_MAX_DEFAULT) : 0;

        final Notification.Builder builder = createBuilder();
        builder.setSmallIcon(resolveSmallIcon())
                .setContentTitle(title)
                .setOngoing(false)
                .setAutoCancel(true)
                .setOnlyAlertOnce(true)
                .setGroupSummary(false);
        if (sdkInt >= Build.VERSION_CODES.O) {
            builder.setColorized(false);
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
        if (timeoutAfterMs > 0L && sdkInt >= Build.VERSION_CODES.O) {
            builder.setTimeoutAfter(timeoutAfterMs);
        }

        final Bundle extras = new Bundle();
        extras.putString(EXTRA_ACTIVITY_ID, record.activityId);
        extras.putString(EXTRA_ACTIVITY_KIND, record.kind);
        extras.putLong(EXTRA_ACTIVITY_REV, finalRev);
        builder.addExtras(extras);

        final Notification notification = builder.build();
        final BuiltLiveUpdate built = new BuiltLiveUpdate(
                record.activityId,
                record.notificationId,
                CHANNEL_ID,
                title,
                subtitle,
                null,
                false,
                true,
                false,
                false,
                hasProgress,
                progressValue,
                PROGRESS_MAX_DEFAULT,
                false,
                Collections.emptyList(),
                timeoutAfterMs);
        sink.notify(record.notificationId, notification, built);
    }

    @SuppressWarnings("deprecation")
    private Notification.Builder createBuilder() {
        if (sdkInt >= Build.VERSION_CODES.O) {
            return new Notification.Builder(appContext, CHANNEL_ID);
        }
        return new Notification.Builder(appContext);
    }

    private int resolveSmallIcon() {
        final int appIcon = appContext.getApplicationInfo() != null ? appContext.getApplicationInfo().icon : 0;
        return appIcon != 0 ? appIcon : android.R.drawable.ic_dialog_info;
    }

    private static List<ResolvedSegment> resolveSegmentsForProgressStyle(WidgetTypes.LiveActivitySummary summary) {
        if (summary == null || summary.segments.isEmpty()) {
            if (summary != null && summary.progress != null && Float.isFinite(summary.progress)) {
                final Integer accentArgb = summary.accentRgba != null
                        ? WidgetTypes.packedRgbaToArgb(summary.accentRgba)
                        : null;
                return Collections.singletonList(new ResolvedSegment(PROGRESS_MAX_DEFAULT, accentArgb));
            }
            return Collections.emptyList();
        }

        final List<Long> positiveLengths = new ArrayList<>(summary.segments.size());
        final List<Integer> argbColors = new ArrayList<>(summary.segments.size());
        long totalRaw = 0L;
        for (WidgetTypes.LiveActivitySegment seg : summary.segments) {
            final long unsignedLen = Integer.toUnsignedLong(seg.length);
            if (unsignedLen <= 0L) {
                continue;
            }
            positiveLengths.add(unsignedLen);
            argbColors.add(seg.toAndroidArgb());
            totalRaw = (Long.MAX_VALUE - totalRaw < unsignedLen) ? Long.MAX_VALUE : (totalRaw + unsignedLen);
        }
        if (positiveLengths.isEmpty()) {
            if (summary.progress != null && Float.isFinite(summary.progress)) {
                final Integer accentArgb = summary.accentRgba != null
                        ? WidgetTypes.packedRgbaToArgb(summary.accentRgba)
                        : null;
                return Collections.singletonList(new ResolvedSegment(PROGRESS_MAX_DEFAULT, accentArgb));
            }
            return Collections.emptyList();
        }

        final List<ResolvedSegment> out = new ArrayList<>(positiveLengths.size());
        if (totalRaw <= MAX_SCALED_SEGMENT_TOTAL) {
            for (int i = 0; i < positiveLengths.size(); i++) {
                out.add(new ResolvedSegment(positiveLengths.get(i).intValue(), argbColors.get(i)));
            }
        } else {
            final double scale = (double) MAX_SCALED_SEGMENT_TOTAL / (double) totalRaw;
            for (int i = 0; i < positiveLengths.size(); i++) {
                final int scaled = Math.max(1, (int) Math.round(positiveLengths.get(i) * scale));
                out.add(new ResolvedSegment(scaled, argbColors.get(i)));
            }
        }
        return out;
    }

    private static void validateStateBytes(byte[] bytes, String fieldName) {
        if (bytes != null && bytes.length > WidgetTypes.MAX_LIVE_ACTIVITY_STATE_BYTES) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    fieldName + " exceeds " + WidgetTypes.MAX_LIVE_ACTIVITY_STATE_BYTES + " bytes: " + bytes.length);
        }
    }

    private static String resolveTitle(WidgetTypes.LiveActivitySummary summary, String fallbackKind) {
        if (summary != null && summary.title != null && !summary.title.trim().isEmpty()) {
            return summary.title;
        }
        return fallbackKind;
    }

    private static String resolveOptionalText(String value) {
        if (value == null) return null;
        final String trimmed = value.trim();
        return trimmed.isEmpty() ? null : trimmed;
    }

    private static float clamp01(float value) {
        if (value < 0f) return 0f;
        if (value > 1f) return 1f;
        return value;
    }

    static long saturatingDelayMs(long targetEpochS, long nowMs) {
        if (targetEpochS <= Long.MIN_VALUE / 1000L) {
            return 0L;
        }
        final long targetMs = targetEpochS >= Long.MAX_VALUE / 1000L
                ? Long.MAX_VALUE
                : targetEpochS * 1000L;
        if (targetMs <= nowMs) {
            return 0L;
        }
        final long diff = targetMs - nowMs;
        return diff < 0L ? Long.MAX_VALUE : diff;
    }

    /** Real Android {@link NotificationManager} sink used in production. */
    private static final class AndroidNotificationSink implements NotificationSink {
        private final NotificationManager notificationManager;

        AndroidNotificationSink(Context context) {
            final Context app = context.getApplicationContext();
            final Context ctx = app != null ? app : context;
            this.notificationManager = (NotificationManager) ctx.getSystemService(Context.NOTIFICATION_SERVICE);
        }

        @Override
        public void ensureChannel(String channelId, String name, String description, int importance) {
            if (notificationManager == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.O) {
                return;
            }
            if (notificationManager.getNotificationChannel(channelId) != null) {
                return;
            }
            final NotificationChannel channel = new NotificationChannel(channelId, name, importance);
            channel.setDescription(description);
            notificationManager.createNotificationChannel(channel);
        }

        @Override
        public void notify(int notificationId, Notification notification, BuiltLiveUpdate built) {
            if (notificationManager == null) {
                throw new WireCodec.DirectException(
                        WireCodec.ModStatus.UNSUPPORTED.code, "NotificationManager service unavailable");
            }
            notificationManager.notify(notificationId, notification);
        }

        @Override
        public void cancel(int notificationId) {
            if (notificationManager == null) {
                return;
            }
            notificationManager.cancel(notificationId);
        }
    }

    /** Direct Android 16 (API 36+) {@link Notification.ProgressStyle} and chip text adapter. */
    static final class PlatformApi36Adapter implements Api36Adapter {
        @Override
        public void applyProgressStyle(
                Notification.Builder builder,
                List<ResolvedSegment> segments,
                boolean hasProgress,
                int progressValue,
                boolean indeterminate) {
            if (Build.VERSION.SDK_INT < API_LEVEL_ANDROID_16) {
                return;
            }
            final Notification.ProgressStyle style = new Notification.ProgressStyle();
            for (ResolvedSegment seg : segments) {
                final Notification.ProgressStyle.Segment nativeSeg =
                        new Notification.ProgressStyle.Segment(seg.length);
                if (seg.argbColor != null) {
                    nativeSeg.setColor(seg.argbColor);
                }
                style.addProgressSegment(nativeSeg);
            }
            if (indeterminate || !hasProgress) {
                style.setProgressIndeterminate(true);
            } else {
                style.setProgress(progressValue);
            }
            builder.setStyle(style);
        }

        @Override
        public void applyShortCriticalText(Notification.Builder builder, String shortCriticalText) {
            if (Build.VERSION.SDK_INT < API_LEVEL_ANDROID_16) {
                return;
            }
            builder.setShortCriticalText(shortCriticalText);
        }
    }
}
