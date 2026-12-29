package io.github.nativeview.notifications.live;

import android.app.Notification;
import android.content.Context;
import android.content.res.Resources;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.drawable.Icon;
import android.net.Uri;
import android.os.Build;
import android.util.Base64;

import java.io.File;
import java.io.IOException;
import java.util.List;

/**
 * Live Update content policy shared by every Android Live Update producer (notifications and
 * widget Live Activities): icon URI resolution confined to the app, drawable-name validation,
 * text and progress normalization, and saturating delays.
 */
public final class LiveUpdates {
    private LiveUpdates() {}

    private static final int MAX_ICON_PX = 256;
    public static final int API_LEVEL_ANDROID_16 = 36;
    public static final String SCHEME_RES_DRAWABLE = "res://drawable/";
    private static final String SCHEME_FILE = "file://";
    private static final String SCHEME_ANDROID_RESOURCE = "android.resource://";

    /** Resolved progress segment ready for Android 16 {@link Notification.ProgressStyle.Segment}. */
    public static class ProgressSegment {
        public final int length;
        public final Integer argbColor;

        public ProgressSegment(int length, Integer argbColor) {
            this.length = length;
            this.argbColor = argbColor;
        }
    }

    /** Resolved milestone point ready for Android 16 {@link Notification.ProgressStyle.Point}. */
    public static class ProgressPoint {
        public final int position;
        public final Integer argbColor;

        public ProgressPoint(int position, Integer argbColor) {
            this.position = position;
            this.argbColor = argbColor;
        }
    }

    /** Decodes a bounded base64 push state payload, returning empty bytes when absent or {@code null} when invalid/oversized. */
    public static byte[] decodeStateB64(String b64, int maxChars, int maxBytes) {
        final String clean = trimToNull(b64);
        if (clean == null) return new byte[0];
        if (clean.length() > maxChars) return null;
        try {
            final byte[] decoded = Base64.decode(clean, Base64.DEFAULT);
            return decoded.length > maxBytes ? null : decoded;
        } catch (IllegalArgumentException ignored) {
            return null;
        }
    }

    /** Applies Android 16 (API 36+) {@link Notification.ProgressStyle}; lazily isolated so ART on API 24–35 never verifies it. */
    public static void applyApi36ProgressStyle(
            Notification.Builder builder,
            List<? extends ProgressSegment> segments,
            List<? extends ProgressPoint> points,
            boolean hasProgress,
            int progressValue,
            boolean indeterminate,
            Boolean styledByProgress,
            Icon trackerIcon,
            Icon startIcon,
            Icon endIcon) {
        if (Build.VERSION.SDK_INT < API_LEVEL_ANDROID_16) return;
        Api36ProgressStyle.apply(
                builder, segments, points, hasProgress, progressValue, indeterminate,
                styledByProgress, trackerIcon, startIcon, endIcon);
    }

    private static final class Api36ProgressStyle {
        private Api36ProgressStyle() {}

        static void apply(
                Notification.Builder builder,
                List<? extends ProgressSegment> segments,
                List<? extends ProgressPoint> points,
                boolean hasProgress,
                int progressValue,
                boolean indeterminate,
                Boolean styledByProgress,
                Icon trackerIcon,
                Icon startIcon,
                Icon endIcon) {
            final Notification.ProgressStyle style = new Notification.ProgressStyle();
            for (ProgressSegment seg : segments) {
                final Notification.ProgressStyle.Segment nativeSeg =
                        new Notification.ProgressStyle.Segment(seg.length);
                if (seg.argbColor != null) nativeSeg.setColor(seg.argbColor);
                style.addProgressSegment(nativeSeg);
            }
            for (ProgressPoint pt : points) {
                final Notification.ProgressStyle.Point nativePt =
                        new Notification.ProgressStyle.Point(pt.position);
                if (pt.argbColor != null) nativePt.setColor(pt.argbColor);
                style.addProgressPoint(nativePt);
            }
            if (styledByProgress != null) style.setStyledByProgress(styledByProgress);
            if (trackerIcon != null) style.setProgressTrackerIcon(trackerIcon);
            if (startIcon != null) style.setProgressStartIcon(startIcon);
            if (endIcon != null) style.setProgressEndIcon(endIcon);
            if (indeterminate || !hasProgress) style.setProgressIndeterminate(true);
            else style.setProgress(progressValue);
            builder.setStyle(style);
        }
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
    public static Icon resolveIcon(Context context, String uri) {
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

    public static boolean isValidDrawableName(String name) {
        if (name == null || name.isEmpty() || name.length() > 128) return false;
        for (int i = 0; i < name.length(); i++) {
            final char c = name.charAt(i);
            final boolean ok = (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '_';
            if (!ok) return false;
        }
        return true;
    }

    public static float clamp01(float value) {
        if (value < 0f) return 0f;
        if (value > 1f) return 1f;
        return value;
    }

    public static long saturatingDelayMs(long targetEpochS, long nowMs) {
        if (targetEpochS <= Long.MIN_VALUE / 1000L) return 0L;
        final long targetMs = targetEpochS >= Long.MAX_VALUE / 1000L
                ? Long.MAX_VALUE
                : targetEpochS * 1000L;
        if (targetMs <= nowMs) return 0L;
        final long diff = targetMs - nowMs;
        return diff < 0L ? Long.MAX_VALUE : diff;
    }

    public static String trimToNull(String value) {
        if (value == null) return null;
        final String trimmed = value.trim();
        return trimmed.isEmpty() ? null : trimmed;
    }

    public static Integer parseHexRgba(String raw) {
        final String clean = trimToNull(raw);
        if (clean == null) return null;
        String hex = clean;
        if (hex.startsWith("#")) hex = hex.substring(1);
        else if (hex.startsWith("0x") || hex.startsWith("0X")) hex = hex.substring(2);
        if (hex.length() != 8) return null;
        try {
            return (int) Long.parseUnsignedLong(hex, 16);
        } catch (NumberFormatException ignored) {
            return null;
        }
    }

    public static Long parseUnsignedLongOrDefault(String raw, long fallback) {
        final String clean = trimToNull(raw);
        if (clean == null) return fallback;
        if (clean.startsWith("-") || clean.startsWith("+")) return null;
        try {
            return Long.parseUnsignedLong(clean);
        } catch (NumberFormatException ignored) {
            return null;
        }
    }

    public static Long parseOptLong(String raw) {
        final String clean = trimToNull(raw);
        if (clean == null) return null;
        try {
            return Long.parseLong(clean);
        } catch (NumberFormatException ignored) {
            return null;
        }
    }

    public static Boolean parseOptBool(String raw) {
        final String clean = trimToNull(raw);
        if (clean == null) return null;
        if ("true".equalsIgnoreCase(clean) || "1".equals(clean)) return Boolean.TRUE;
        if ("false".equalsIgnoreCase(clean) || "0".equals(clean)) return Boolean.FALSE;
        return null;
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
