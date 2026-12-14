package io.github.nativeview.modules.widgets;

import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Resources;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.drawable.Icon;
import android.net.Uri;
import io.github.nativeview.host.WireCodec;
import io.github.nativeview.host.Xxh64;
import java.io.File;
import java.io.IOException;

/**
 * Deterministic {@link PendingIntent} builders and URI-based {@link Icon} resolution for Android
 * Live Update notifications (zero-AndroidX, Android 12+ trampoline-safe).
 */
final class LiveUpdateIntents {
    static final String EXTRA_LIVE_ACTION_ID = "io.github.nativeview.widgets.EXTRA_LIVE_ACTION_ID";
    static final String EXTRA_LIVE_UPDATE_URL = "io.github.nativeview.widgets.EXTRA_LIVE_UPDATE_URL";

    private static final long REQUEST_CODE_SEED = 0x517C_C1B7_2722_0A95L;
    private static final int MAX_ICON_PX = 256;
    private static final String SCHEME_RES_DRAWABLE = "res://drawable/";
    private static final String SCHEME_FILE = "file://";
    private static final String SCHEME_ANDROID_RESOURCE = "android.resource://";

    private LiveUpdateIntents() {}

    /** Deterministic {@link PendingIntent} request code derived via XXH64. */
    static int requestCodeFor(String activityId, String actionId) {
        final String key = actionId == null ? (activityId + "\0body") : (activityId + "\0act\0" + actionId);
        final byte[] utf8 = WireCodec.utf8BytesStrict(key);
        final long h = Xxh64.hash(utf8, 0, utf8.length, REQUEST_CODE_SEED);
        return (int) (h ^ (h >>> 32));
    }

    /**
     * Builds the body-tap {@link PendingIntent}: opens {@code url} inside this app when set, or
     * launches the app's launcher Activity carrying {@code EXTRA_ACTIVITY_ID} / {@code EXTRA_ACTIVITY_KIND}.
     */
    static PendingIntent buildContentIntent(Context context, String activityId, String kind, String url) {
        final Intent intent = buildActivityIntent(context, activityId, kind, null, url);
        if (intent == null) {
            return null;
        }
        return PendingIntent.getActivity(
                context,
                requestCodeFor(activityId, null),
                intent,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    /**
     * Builds an action-button {@link PendingIntent}:
     * <ul>
     *   <li>{@code foreground == true}: always uses {@link PendingIntent#getActivity} (Android 12+
     *       trampoline-safe); the launched Activity forwards its intent to
     *       {@link NvWidgetsHost#handleLaunchIntent(Intent)} to emit {@code live_activity_action}.
     *   <li>{@code foreground == false}: uses {@link PendingIntent#getBroadcast} targeting
     *       {@link NvLiveUpdateActionReceiver} to emit {@code live_activity_action} in the background.
     * </ul>
     */
    static PendingIntent buildActionIntent(
            Context context,
            String activityId,
            String kind,
            LiveUpdateTypes.LiveActivityAction action) {
        final String cleanUrl = LiveUpdateSupport.resolveOptionalText(action.url);
        final int requestCode = requestCodeFor(activityId, action.id);
        final int flags = PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE;

        if (action.foreground) {
            final Intent intent = buildActivityIntent(context, activityId, kind, action.id, cleanUrl);
            if (intent != null) {
                return PendingIntent.getActivity(context, requestCode, intent, flags);
            }
        }

        final Intent broadcast = new Intent(NvLiveUpdateActionReceiver.ACTION_LIVE_UPDATE_ACTION);
        broadcast.setClass(context, NvLiveUpdateActionReceiver.class);
        broadcast.setPackage(context.getPackageName());
        broadcast.setData(Uri.parse(
                "nv-live://action/" + Uri.encode(activityId) + "/" + Uri.encode(action.id)));
        broadcast.putExtra(NvLiveUpdateManager.EXTRA_ACTIVITY_ID, activityId);
        broadcast.putExtra(NvLiveUpdateManager.EXTRA_ACTIVITY_KIND, kind);
        broadcast.putExtra(EXTRA_LIVE_ACTION_ID, action.id);
        if (cleanUrl != null) {
            broadcast.putExtra(EXTRA_LIVE_UPDATE_URL, cleanUrl);
        }
        return PendingIntent.getBroadcast(context, requestCode, broadcast, flags);
    }

    static Intent buildActivityIntent(
            Context context, String activityId, String kind, String actionId, String url) {
        final String cleanUrl = LiveUpdateSupport.resolveOptionalText(url);
        Intent intent = null;
        if (cleanUrl != null) {
            intent = new Intent(Intent.ACTION_VIEW, Uri.parse(cleanUrl));
            intent.setPackage(context.getPackageName());
        } else {
            final PackageManager pm = context.getPackageManager();
            if (pm != null) {
                intent = pm.getLaunchIntentForPackage(context.getPackageName());
            }
        }
        if (intent == null) {
            return null;
        }
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        intent.putExtra(NvLiveUpdateManager.EXTRA_ACTIVITY_ID, activityId);
        intent.putExtra(NvLiveUpdateManager.EXTRA_ACTIVITY_KIND, kind);
        if (actionId != null) {
            intent.putExtra(EXTRA_LIVE_ACTION_ID, actionId);
        }
        if (cleanUrl != null) {
            intent.putExtra(EXTRA_LIVE_UPDATE_URL, cleanUrl);
        }
        return intent;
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
        final String clean = LiveUpdateSupport.resolveOptionalText(uri);
        if (clean == null || context == null) {
            return null;
        }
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
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) {
            return null;
        }
        int sample = 1;
        while ((bounds.outWidth / sample) > MAX_ICON_PX || (bounds.outHeight / sample) > MAX_ICON_PX) {
            sample *= 2;
        }
        final BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inSampleSize = sample;
        return BitmapFactory.decodeFile(path, opts);
    }
}
