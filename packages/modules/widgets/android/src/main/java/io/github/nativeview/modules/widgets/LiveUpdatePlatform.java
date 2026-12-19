package io.github.nativeview.modules.widgets;

import android.app.Notification;
import android.app.NotificationManager;
import android.content.Context;
import android.graphics.drawable.Icon;
import android.os.Build;
import android.service.notification.StatusBarNotification;
import io.github.nativeview.host.WireCodec;
import io.github.nativeview.host.DirectException;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

/**
 * Platform notification adapters isolated by API level so ART on API 24–35 never loads or verifies
 * API 26 ({@code NotificationChannel}, 2-arg {@code Notification.Builder}, {@code setColorized},
 * {@code setTimeoutAfter}) or API 36 ({@code Notification.ProgressStyle}) classes.
 */
final class LiveUpdatePlatform {
    private LiveUpdatePlatform() {}

    /** Lazily-loaded API 26+ helpers; never referenced at runtime when {@code Build.VERSION.SDK_INT < 26}. */
    static final class Api26Impl {
        private Api26Impl() {}

        static void ensureChannel(
                NotificationManager notificationManager,
                String channelId,
                String name,
                String description,
                int importance) {
            if (notificationManager.getNotificationChannel(channelId) != null) {
                return;
            }
            final android.app.NotificationChannel channel =
                    new android.app.NotificationChannel(channelId, name, importance);
            channel.setDescription(description);
            notificationManager.createNotificationChannel(channel);
        }

        static Notification.Builder createBuilder(Context context, String channelId) {
            return new Notification.Builder(context, channelId);
        }

        static void setColorized(Notification.Builder builder, boolean colorized) {
            builder.setColorized(colorized);
        }

        static void setTimeoutAfter(Notification.Builder builder, long durationMs) {
            builder.setTimeoutAfter(durationMs);
        }
    }

    /** Real Android {@link NotificationManager} sink used in production. */
    static final class AndroidNotificationSink implements NvLiveUpdateManager.NotificationSink {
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
            Api26Impl.ensureChannel(notificationManager, channelId, name, description, importance);
        }

        @Override
        public void notify(int notificationId, Notification notification, NvLiveUpdateManager.BuiltLiveUpdate built) {
            if (notificationManager == null) {
                throw new DirectException(
                        WireCodec.ModStatus.UNSUPPORTED.code, "NotificationManager service unavailable");
            }
            notificationManager.notify(NvLiveUpdateManager.NOTIFICATION_TAG, notificationId, notification);
        }

        @Override
        public void cancel(int notificationId) {
            if (notificationManager == null) {
                return;
            }
            notificationManager.cancel(NvLiveUpdateManager.NOTIFICATION_TAG, notificationId);
        }

        @Override
        public boolean areNotificationsEnabled() {
            return notificationManager != null && notificationManager.areNotificationsEnabled();
        }

        @Override
        public Set<Integer> activeNotificationIds() {
            if (notificationManager == null) {
                return null;
            }
            try {
                final StatusBarNotification[] active = notificationManager.getActiveNotifications();
                if (active == null) {
                    return Collections.emptySet();
                }
                final Set<Integer> ids = new HashSet<>(active.length);
                for (StatusBarNotification sbn : active) {
                    if (sbn != null && NvLiveUpdateManager.NOTIFICATION_TAG.equals(sbn.getTag())) {
                        ids.add(sbn.getId());
                    }
                }
                return ids;
            } catch (RuntimeException ignored) {
                return null;
            }
        }

        NotificationManager notificationManager() {
            return notificationManager;
        }
    }

    /** Direct Android 16 (API 36+) {@link Notification.ProgressStyle}, promotion, and chip text adapter. */
    static final class PlatformApi36Adapter implements NvLiveUpdateManager.Api36Adapter {
        private final NotificationManager notificationManager;

        PlatformApi36Adapter(Context context) {
            final Context app = context != null ? context.getApplicationContext() : null;
            final Context ctx = app != null ? app : context;
            this.notificationManager = ctx != null
                    ? (NotificationManager) ctx.getSystemService(Context.NOTIFICATION_SERVICE)
                    : null;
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
            if (Build.VERSION.SDK_INT < NvLiveUpdateManager.API_LEVEL_ANDROID_16) {
                return;
            }
            final Notification.ProgressStyle style = new Notification.ProgressStyle();
            for (NvLiveUpdateManager.ResolvedSegment seg : segments) {
                final Notification.ProgressStyle.Segment nativeSeg =
                        new Notification.ProgressStyle.Segment(seg.length);
                if (seg.argbColor != null) {
                    nativeSeg.setColor(seg.argbColor);
                }
                style.addProgressSegment(nativeSeg);
            }
            for (NvLiveUpdateManager.ResolvedPoint pt : points) {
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
            if (Build.VERSION.SDK_INT < NvLiveUpdateManager.API_LEVEL_ANDROID_16) {
                return;
            }
            builder.setShortCriticalText(shortCriticalText);
        }

        @Override
        public boolean canPostPromotedNotifications() {
            if (Build.VERSION.SDK_INT < NvLiveUpdateManager.API_LEVEL_ANDROID_16 || notificationManager == null) {
                return false;
            }
            return notificationManager.canPostPromotedNotifications();
        }

        @Override
        public boolean hasPromotableCharacteristics(Notification notification) {
            if (Build.VERSION.SDK_INT < NvLiveUpdateManager.API_LEVEL_ANDROID_16 || notification == null) {
                return false;
            }
            return notification.hasPromotableCharacteristics();
        }
    }
}
