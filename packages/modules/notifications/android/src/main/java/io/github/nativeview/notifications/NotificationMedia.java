package io.github.nativeview.notifications;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.drawable.Icon;
import android.net.Uri;
import android.os.Build;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;

/**
 * Loads the image attachment of a notification within Binder-safe bounds.
 *
 * A posted {@link android.app.Notification} travels to the system server in one Binder transaction
 * (about 1 MiB shared by the whole process), so pictures are kept small: on API 31+ the picture is
 * sent as a compressed {@link Icon#createWithData} payload of at most {@link #MAX_PICTURE_BYTES};
 * below API 31 it is a bitmap of at most {@link #MAX_LEGACY_PICTURE_BYTES}. Only app-owned
 * {@code file://} paths and app {@code asset://} entries are read; {@code https://} is never
 * fetched on the post path.
 */
final class NotificationMedia {
    private NotificationMedia() {}

    static final int MAX_PICTURE_PX = 1024;
    static final int MAX_PICTURE_BYTES = 256 * 1024;
    static final int MAX_LEGACY_PICTURE_PX = 512;
    static final int MAX_LEGACY_PICTURE_BYTES = 256 * 1024;
    static final int MAX_LARGE_ICON_PX = 128;
    static final int MAX_LARGE_ICON_BYTES = 64 * 1024;
    /** Largest attachment file read from disk. */
    static final long MAX_ATTACHMENT_BYTES = 16L * 1024 * 1024;

    /** Decoded picture: {@link #icon} on API 31+, otherwise {@link #bitmap}. */
    static final class Picture {
        final Icon icon;
        final Bitmap bitmap;
        final Bitmap largeIcon;

        Picture(Icon icon, Bitmap bitmap, Bitmap largeIcon) {
            this.icon = icon;
            this.bitmap = bitmap;
            this.largeIcon = largeIcon;
        }
    }

    /** First readable local image attachment, or {@code null}. */
    static Picture load(Context ctx, NotificationContent c) {
        for (NotificationContent.Attachment att : c.attachments) {
            if (att.kind != NotificationContent.ATTACHMENT_IMAGE) continue;
            final Picture p = loadOne(ctx, att.uri);
            if (p != null) return p;
        }
        return null;
    }

    private static Picture loadOne(Context ctx, String uri) {
        final Bitmap icon = decodeBounded(ctx, uri, MAX_LARGE_ICON_PX, MAX_LARGE_ICON_BYTES);
        if (icon == null) return null;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            final Bitmap full = decodeBounded(ctx, uri, MAX_PICTURE_PX, Integer.MAX_VALUE);
            final byte[] data = full != null ? compress(full, MAX_PICTURE_BYTES) : null;
            if (full != null) full.recycle();
            return data != null ? new Picture(Icon.createWithData(data, 0, data.length), null, icon) : null;
        }
        final Bitmap legacy = decodeBounded(ctx, uri, MAX_LEGACY_PICTURE_PX, MAX_LEGACY_PICTURE_BYTES);
        return legacy != null ? new Picture(null, legacy, icon) : null;
    }

    /**
     * WebP-compresses {@code bmp}, lowering quality and then halving the size until the payload
     * fits {@code maxBytes}; {@code null} if it never does.
     */
    @SuppressWarnings("deprecation")
    static byte[] compress(Bitmap bmp, int maxBytes) {
        final Bitmap.CompressFormat format = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
                ? Bitmap.CompressFormat.WEBP_LOSSY
                : Bitmap.CompressFormat.WEBP;
        Bitmap current = bmp;
        try {
            while (true) {
                for (int quality = 85; quality >= 45; quality -= 20) {
                    final ByteArrayOutputStream out = new ByteArrayOutputStream();
                    if (!current.compress(format, quality, out)) return null;
                    if (out.size() <= maxBytes) return out.toByteArray();
                }
                if (Math.max(current.getWidth(), current.getHeight()) <= 64) return null;
                final Bitmap half = Bitmap.createScaledBitmap(
                        current, Math.max(1, current.getWidth() / 2), Math.max(1, current.getHeight() / 2), true);
                if (current != bmp) current.recycle();
                current = half;
            }
        } finally {
            if (current != bmp) current.recycle();
        }
    }

    /**
     * Decodes a local image with a power-of-two {@link BitmapFactory.Options#inSampleSize} so the
     * longest edge is at most {@code maxPx} and the bitmap at most {@code maxBytes}; never allocates
     * the full-resolution image.
     */
    static Bitmap decodeBounded(Context ctx, String uri, int maxPx, int maxBytes) {
        final BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        if (!decodeInto(ctx, uri, bounds, null) || bounds.outWidth <= 0 || bounds.outHeight <= 0) return null;
        int sample = 1;
        while (bounds.outWidth / sample > maxPx
                || bounds.outHeight / sample > maxPx
                || 4L * (bounds.outWidth / sample) * (bounds.outHeight / sample) > 4L * maxBytes) {
            sample *= 2;
        }
        final BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inSampleSize = sample;
        final Bitmap[] out = new Bitmap[1];
        return decodeInto(ctx, uri, opts, out) ? fit(out[0], maxPx, maxBytes) : null;
    }

    private static boolean decodeInto(Context ctx, String uri, BitmapFactory.Options opts, Bitmap[] out) {
        try (InputStream in = open(ctx, uri)) {
            if (in == null) return false;
            final Bitmap bmp = BitmapFactory.decodeStream(in, null, opts);
            if (out == null) return true;
            out[0] = bmp;
            return bmp != null;
        } catch (IOException | RuntimeException | OutOfMemoryError e) {
            return false;
        }
    }

    /** Scales {@code src} down (recycling it) until it fits both bounds. */
    private static Bitmap fit(Bitmap src, int maxPx, int maxBytes) {
        final int w = src.getWidth();
        final int h = src.getHeight();
        double k = Math.min(1.0, maxPx / (double) Math.max(w, h));
        final long bytes = src.getByteCount();
        if (bytes > maxBytes) k = Math.min(k, Math.sqrt(maxBytes / (double) bytes));
        if (k >= 1.0) return src;
        final Bitmap scaled = Bitmap.createScaledBitmap(
                src, Math.max(1, (int) (w * k)), Math.max(1, (int) (h * k)), true);
        if (scaled != src) src.recycle();
        return scaled;
    }

    /**
     * Opens an attachment: {@code file://} only without authority and only inside app-owned
     * storage (canonical path, regular non-empty file up to {@link #MAX_ATTACHMENT_BYTES});
     * {@code asset://} without {@code .} / {@code ..} segments. Anything else yields {@code null}.
     */
    static InputStream open(Context ctx, String uri) throws IOException {
        if (uri.startsWith("file://")) {
            final File f = appOwnedFile(ctx, Uri.parse(uri));
            return f != null ? new FileInputStream(f) : null;
        }
        if (uri.startsWith("asset://")) {
            String path = uri.substring("asset://".length());
            while (path.startsWith("/")) path = path.substring(1);
            if (path.isEmpty()) return null;
            for (String segment : path.split("/", -1)) {
                if (segment.isEmpty() || segment.equals(".") || segment.equals("..")) return null;
            }
            return ctx.getAssets().open(path);
        }
        return null;
    }

    private static File appOwnedFile(Context ctx, Uri uri) throws IOException {
        final String authority = uri.getEncodedAuthority();
        if (authority != null && !authority.isEmpty()) return null;
        final String path = uri.getPath();
        if (path == null || path.isEmpty()) return null;
        final File f = new File(path).getCanonicalFile();
        if (!f.isFile() || f.length() <= 0 || f.length() > MAX_ATTACHMENT_BYTES) return null;
        final File[] roots = {
            ctx.getFilesDir(), ctx.getCacheDir(), ctx.getNoBackupFilesDir(),
            ctx.getExternalFilesDir(null), ctx.getExternalCacheDir(),
        };
        final String target = f.getPath();
        for (File root : roots) {
            if (root == null) continue;
            final String base = root.getCanonicalPath() + File.separator;
            if (target.startsWith(base)) return f;
        }
        return null;
    }
}
