package io.github.nativeview.notifications;

import io.github.nativeview.notifications.live.LiveUpdates;
import android.app.Notification;
import android.app.NotificationManager;
import android.graphics.drawable.Icon;
import android.os.Build;

import io.github.nativeview.notifications.generated.NvNotificationsPolicy;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * Platform helpers for universal Live Notifications isolated by API level so ART on API 24–35
 * never loads or verifies API 26 ({@code setColorized}, {@code setTimeoutAfter}) or API 36
 * ({@code Notification.ProgressStyle}, {@code setShortCriticalText},
 * {@code canPostPromotedNotifications}) classes.
 */
final class NotificationLivePlatform {
    static final int API_LEVEL_ANDROID_16 = 36;
    static final int PROGRESS_MAX_DEFAULT = 1_000;
    static final String EXTRA_REQUEST_PROMOTED_ONGOING = "android.requestPromotedOngoing";
    static final String EXTRA_LIVE_REV = "io.github.nativeview.notifications.EXTRA_LIVE_REV";
    static final String EXTRA_LIVE_KIND = "io.github.nativeview.notifications.EXTRA_LIVE_KIND";

    private static final int MAX_SCALED_SEGMENT_TOTAL = 1_000_000;

    private NotificationLivePlatform() {}

    /** Resolved progress segment ready for Android 16 {@link Notification.ProgressStyle.Segment}. */
    static final class ResolvedSegment {
        final int length;
        final Integer argbColor;

        ResolvedSegment(int length, Integer argbColor) {
            this.length = length;
            this.argbColor = argbColor;
        }
    }

    /** Resolved milestone point ready for Android 16 {@link Notification.ProgressStyle.Point}. */
    static final class ResolvedPoint {
        final int position;
        final Integer argbColor;

        ResolvedPoint(int position, Integer argbColor) {
            this.position = position;
            this.argbColor = argbColor;
        }
    }

    /** Injectable API 36 style and promotion hook compiled against {@code compileSdk = 36}. */
    interface Api36Adapter {
        void applyProgressStyle(
                Notification.Builder builder,
                List<ResolvedSegment> segments,
                List<ResolvedPoint> points,
                boolean hasProgress,
                int progressValue,
                boolean indeterminate,
                Boolean styledByProgress,
                Icon trackerIcon,
                Icon startIcon,
                Icon endIcon);

        void applyShortCriticalText(Notification.Builder builder, String shortCriticalText);

        boolean canPostPromotedNotifications(NotificationManager manager);
    }

    /** Clock seam for deterministic {@code dismissAfterEpochS} tests. */
    @FunctionalInterface
    interface Clock {
        long currentTimeMillis();
    }

    /** No-op adapter used on API 24–35 so ART never touches API 36 classes. */
    static final Api36Adapter NOOP_API36_ADAPTER = new Api36Adapter() {
        @Override
        public void applyProgressStyle(
                Notification.Builder builder,
                List<ResolvedSegment> segments,
                List<ResolvedPoint> points,
                boolean hasProgress,
                int progressValue,
                boolean indeterminate,
                Boolean styledByProgress,
                Icon trackerIcon,
                Icon startIcon,
                Icon endIcon) {}

        @Override
        public void applyShortCriticalText(Notification.Builder builder, String shortCriticalText) {}

        @Override
        public boolean canPostPromotedNotifications(NotificationManager manager) {
            return false;
        }
    };

    private static volatile Api36Adapter api36Override;
    private static volatile int sdkIntOverride;
    private static volatile Clock clockOverride;

    static void setApi36AdapterForTest(Api36Adapter adapter, int sdkInt) {
        api36Override = adapter;
        sdkIntOverride = sdkInt;
    }

    static void setClockForTest(Clock clock) {
        clockOverride = clock;
    }

    static void resetForTest() {
        api36Override = null;
        sdkIntOverride = 0;
        clockOverride = null;
    }

    static int effectiveSdkInt() {
        final int override = sdkIntOverride;
        return override > 0 ? override : Build.VERSION.SDK_INT;
    }

    static long nowMs() {
        final Clock c = clockOverride;
        return c != null ? c.currentTimeMillis() : System.currentTimeMillis();
    }

    static Api36Adapter api36Adapter() {
        final Api36Adapter override = api36Override;
        if (override != null) return override;
        return Build.VERSION.SDK_INT >= API_LEVEL_ANDROID_16
                ? Api36Holder.INSTANCE
                : NOOP_API36_ADAPTER;
    }

    static boolean canPostPromotedNotifications(NotificationManager manager) {
        if (effectiveSdkInt() < API_LEVEL_ANDROID_16 || manager == null) {
            return false;
        }
        return api36Adapter().canPostPromotedNotifications(manager);
    }

    /** Lazily-loaded API 26+ helpers; never referenced at runtime when {@code Build.VERSION.SDK_INT < 26}. */
    static final class Api26Impl {
        private Api26Impl() {}

        static void setColorized(Notification.Builder builder, boolean colorized) {
            builder.setColorized(colorized);
        }

        static void setTimeoutAfter(Notification.Builder builder, long durationMs) {
            builder.setTimeoutAfter(durationMs);
        }
    }

    /** Holder class guarantees {@link Api36Impl} is never loaded on API 24–35. */
    private static final class Api36Holder {
        static final Api36Adapter INSTANCE = new Api36Impl();
    }

    /** Direct Android 16 (API 36+) {@link Notification.ProgressStyle}, chip text, and promotion adapter. */
    private static final class Api36Impl implements Api36Adapter {
        @Override
        public void applyProgressStyle(
                Notification.Builder builder,
                List<ResolvedSegment> segments,
                List<ResolvedPoint> points,
                boolean hasProgress,
                int progressValue,
                boolean indeterminate,
                Boolean styledByProgress,
                Icon trackerIcon,
                Icon startIcon,
                Icon endIcon) {
            if (Build.VERSION.SDK_INT < API_LEVEL_ANDROID_16) return;
            final Notification.ProgressStyle style = new Notification.ProgressStyle();
            for (ResolvedSegment seg : segments) {
                final Notification.ProgressStyle.Segment nativeSeg =
                        new Notification.ProgressStyle.Segment(seg.length);
                if (seg.argbColor != null) {
                    nativeSeg.setColor(seg.argbColor);
                }
                style.addProgressSegment(nativeSeg);
            }
            for (ResolvedPoint pt : points) {
                final Notification.ProgressStyle.Point nativePt =
                        new Notification.ProgressStyle.Point(pt.position);
                if (pt.argbColor != null) {
                    nativePt.setColor(pt.argbColor);
                }
                style.addProgressPoint(nativePt);
            }
            if (styledByProgress != null) {
                style.setStyledByProgress(styledByProgress);
            }
            if (trackerIcon != null) {
                style.setProgressTrackerIcon(trackerIcon);
            }
            if (startIcon != null) {
                style.setProgressStartIcon(startIcon);
            }
            if (endIcon != null) {
                style.setProgressEndIcon(endIcon);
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
            if (Build.VERSION.SDK_INT < API_LEVEL_ANDROID_16) return;
            builder.setShortCriticalText(shortCriticalText);
        }

        @Override
        public boolean canPostPromotedNotifications(NotificationManager manager) {
            if (Build.VERSION.SDK_INT < API_LEVEL_ANDROID_16 || manager == null) return false;
            return manager.canPostPromotedNotifications();
        }
    }

    static List<ResolvedSegment> resolveSegmentsForProgressStyle(NotificationContent.LiveProgress progress) {
        if (progress == null || progress.segments.isEmpty()) {
            if (progress != null && progress.value != null && Float.isFinite(progress.value)) {
                final Integer accentArgb = progress.accentRgba != null
                        ? NotificationContent.packedRgbaToArgb(progress.accentRgba)
                        : null;
                return Collections.singletonList(new ResolvedSegment(PROGRESS_MAX_DEFAULT, accentArgb));
            }
            return Collections.emptyList();
        }

        final List<Long> positiveLengths = new ArrayList<>(progress.segments.size());
        final List<Integer> argbColors = new ArrayList<>(progress.segments.size());
        long totalRaw = 0L;
        for (NotificationContent.LiveSegment seg : progress.segments) {
            final long unsignedLen = Integer.toUnsignedLong(seg.length);
            if (unsignedLen <= 0L) continue;
            positiveLengths.add(unsignedLen);
            argbColors.add(seg.toAndroidArgb());
            totalRaw = (Long.MAX_VALUE - totalRaw < unsignedLen) ? Long.MAX_VALUE : (totalRaw + unsignedLen);
        }
        if (positiveLengths.isEmpty()) {
            if (progress.value != null && Float.isFinite(progress.value)) {
                final Integer accentArgb = progress.accentRgba != null
                        ? NotificationContent.packedRgbaToArgb(progress.accentRgba)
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

    static List<ResolvedPoint> resolvePointsForProgressStyle(
            NotificationContent.LiveProgress progress, int progressMax) {
        if (progress == null || progress.milestones.isEmpty() || progressMax <= 0) {
            return Collections.emptyList();
        }
        final int limit = Math.min(progress.milestones.size(), NvNotificationsPolicy.MAX_NOTIFICATION_LIVE_MILESTONES);
        final List<ResolvedPoint> out = new ArrayList<>(limit);
        for (int i = 0; i < limit; i++) {
            final NotificationContent.LiveMilestone ms = progress.milestones.get(i);
            if (ms == null || !Float.isFinite(ms.position)) continue;
            final int pos = Math.round(LiveUpdates.clamp01(ms.position) * progressMax);
            out.add(new ResolvedPoint(pos, ms.toAndroidArgb()));
        }
        return out;
    }
}
