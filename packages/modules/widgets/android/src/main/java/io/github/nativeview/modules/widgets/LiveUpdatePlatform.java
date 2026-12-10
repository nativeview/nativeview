package io.github.nativeview.modules.widgets;

import android.app.Notification;
import android.app.NotificationManager;
import android.content.Context;
import android.os.Build;
import io.github.nativeview.host.WireCodec;
import java.util.List;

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
    static final class PlatformApi36Adapter implements NvLiveUpdateManager.Api36Adapter {
        @Override
        public void applyProgressStyle(
                Notification.Builder builder,
                List<NvLiveUpdateManager.ResolvedSegment> segments,
                boolean hasProgress,
                int progressValue,
                boolean indeterminate) {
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
    }
}
