package io.github.nativeview.notifications;

import android.app.Notification;
import android.app.NotificationManager;
import android.content.Context;
import android.content.res.Resources;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.drawable.Icon;
import android.net.Uri;
import android.os.Build;

import io.github.nativeview.notifications.generated.NvNotificationsPolicy;

import java.io.File;
import java.io.IOException;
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
    private static final int MAX_ICON_PX = 256;
    private static final String SCHEME_RES_DRAWABLE = "res://drawable/";
    private static final String SCHEME_FILE = "file://";
    private static final String SCHEME_ANDROID_RESOURCE = "android.resource://";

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
            final int pos = Math.round(clamp01(ms.position) * progressMax);
            out.add(new ResolvedPoint(pos, ms.toAndroidArgb()));
        }
        return out;
    }

    /**
     * Resolves an optional platform-neutral icon URI to an Android {@link Icon}:
     * <ul>
     *   <li>{@code res://drawable/<name>} — app drawable resource by validated identifier name.
     *   <li>{@code file://<abs-path>} — confined to the app's own {@code filesDir} or {@code cacheDir},
     *       decoded bounded to {@code <= 256 px}.
     *   <li>{@code android.resource://<own-package>/...} — {@link Icon#createWithContentUri(String)}.
     * </ul>
     * Returns {@code null} when unset, invalid, outside app storage, or missing (never throws).
     */
    static Icon resolveIcon(Context context, String uri) {
        final String clean = trimToNull(uri);
        if (clean == null || context == null) return null;
        try {
            if (clean.startsWith(SCHEME_RES_DRAWABLE)) {
                final String name = clean.substring(SCHEME_RES_DRAWABLE.length()).trim();
                if (!isValidDrawableName(name)) return null;
                final Resources res = context.getResources();
                if (res == null) return null;
                final int id = res.getIdentifier(name, "drawable", context.getPackageName());
                return id != 0 ? Icon.createWithResource(context, id) : null;
            }
            if (clean.startsWith(SCHEME_FILE)) {
                final String path = Uri.parse(clean).getPath();
                if (path == null || path.isEmpty()) return null;
                final File f = new File(path);
                if (!f.isFile() || !isConfinedToAppStorage(context, f)) return null;
                final Bitmap bmp = decodeBoundedBitmap(f.getCanonicalPath());
                return bmp != null ? Icon.createWithBitmap(bmp) : null;
            }
            if (clean.startsWith(SCHEME_ANDROID_RESOURCE)) {
                final String pkg = context.getPackageName();
                if (pkg == null || !clean.startsWith(SCHEME_ANDROID_RESOURCE + pkg + "/")) {
                    return null;
                }
                return Icon.createWithContentUri(clean);
            }
        } catch (IOException | RuntimeException ignored) {
            return null;
        }
        return null;
    }

    static boolean isValidDrawableName(String name) {
        if (name == null || name.isEmpty() || name.length() > 128) return false;
        for (int i = 0; i < name.length(); i++) {
            final char c = name.charAt(i);
            final boolean ok = (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '_';
            if (!ok) return false;
        }
        return true;
    }

    static float clamp01(float value) {
        if (value < 0f) return 0f;
        if (value > 1f) return 1f;
        return value;
    }

    static long saturatingDelayMs(long targetEpochS, long nowMs) {
        if (targetEpochS <= Long.MIN_VALUE / 1000L) return 0L;
        final long targetMs = targetEpochS >= Long.MAX_VALUE / 1000L
                ? Long.MAX_VALUE
                : targetEpochS * 1000L;
        if (targetMs <= nowMs) return 0L;
        final long diff = targetMs - nowMs;
        return diff < 0L ? Long.MAX_VALUE : diff;
    }

    static String trimToNull(String value) {
        if (value == null) return null;
        final String trimmed = value.trim();
        return trimmed.isEmpty() ? null : trimmed;
    }

    private static boolean isConfinedToAppStorage(Context context, File candidate) throws IOException {
        final String canonical = candidate.getCanonicalPath();
        return isUnderDir(canonical, context.getFilesDir()) || isUnderDir(canonical, context.getCacheDir());
    }

    private static boolean isUnderDir(String canonicalPath, File root) throws IOException {
        if (root == null) return false;
        final String rootPath = root.getCanonicalPath();
        final String prefix = rootPath.endsWith(File.separator) ? rootPath : (rootPath + File.separator);
        return canonicalPath.startsWith(prefix);
    }

    private static Bitmap decodeBoundedBitmap(String path) {
        final BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        BitmapFactory.decodeFile(path, bounds);
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null;
        int sample = 1;
        while ((bounds.outWidth / sample) > MAX_ICON_PX || (bounds.outHeight / sample) > MAX_ICON_PX) {
            sample *= 2;
        }
        final BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inSampleSize = sample;
        return BitmapFactory.decodeFile(path, opts);
    }
}
