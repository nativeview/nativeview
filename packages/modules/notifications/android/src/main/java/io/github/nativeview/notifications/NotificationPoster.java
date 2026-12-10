package io.github.nativeview.notifications;

import android.Manifest;
import android.app.ActivityManager;
import android.app.Notification;
import android.app.NotificationManager;
import android.app.RemoteInput;
import android.content.Context;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.content.res.Resources;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.net.Uri;
import android.os.Build;

import java.io.IOException;
import java.io.InputStream;
import java.io.FileInputStream;

/**
 * Turns a sanitized {@link NotificationContent} into a posted {@link Notification}: channel
 * selection, foreground presentation policy, badge number, actions with {@link RemoteInput}
 * replies, and bounded image attachments. Stateless apart from the process-wide presentation
 * policy and the persisted badge / small-icon preferences, so {@link NotificationAlarmReceiver} and
 * push transports post exactly like {@link NativeNotificationsHost}.
 */
final class NotificationPoster {
    private NotificationPoster() {}

    static final int PRESENT_BANNER = 1;
    static final int PRESENT_SOUND = 1 << 1;
    static final int PRESENT_BADGE = 1 << 2;
    static final int PRESENT_LIST = 1 << 3;
    static final int PRESENT_ALL = PRESENT_BANNER | PRESENT_SOUND | PRESENT_BADGE | PRESENT_LIST;

    /** Longest edge of a decoded big-picture attachment (bounds memory and Binder payload). */
    static final int MAX_PICTURE_PX = 1024;
    /** Longest edge of the collapsed large icon derived from the attachment. */
    static final int MAX_LARGE_ICON_PX = 256;

    private static final String PREFS = "nv_notifications_prefs";
    private static final String KEY_BADGE = "badge_count";
    private static final String KEY_SMALL_ICON = "small_icon";
    static final String QUIET_GROUP = "nv_notifications_quiet";

    private static volatile int presentation = PRESENT_ALL;

    static void setPresentation(int flags) {
        presentation = flags;
    }

    static int presentation() {
        return presentation;
    }

    private static SharedPreferences prefs(Context ctx) {
        return ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    /** Tracked app badge count ({@code 0} = none). */
    static int badge(Context ctx) {
        return prefs(ctx).getInt(KEY_BADGE, 0);
    }

    static void setBadge(Context ctx, int count) {
        prefs(ctx).edit().putInt(KEY_BADGE, Math.max(0, count)).apply();
    }

    /** Persists {@code resId} by resource name so alarm/boot receivers post with the same icon. */
    static void rememberSmallIcon(Context ctx, int resId) {
        try {
            final String name = ctx.getResources().getResourceName(resId);
            if (!name.equals(prefs(ctx).getString(KEY_SMALL_ICON, null))) {
                prefs(ctx).edit().putString(KEY_SMALL_ICON, name).apply();
            }
        } catch (Resources.NotFoundException ignored) {
            // Not a real resource: keep the default icon resolution.
        }
    }

    static int resolveSmallIcon(Context ctx) {
        final String name = prefs(ctx).getString(KEY_SMALL_ICON, null);
        if (name != null) {
            final int id = ctx.getResources().getIdentifier(name, null, null);
            if (id != 0) return id;
        }
        final int appIcon = ctx.getApplicationInfo() != null ? ctx.getApplicationInfo().icon : 0;
        return appIcon != 0 ? appIcon : android.R.drawable.ic_dialog_info;
    }

    static boolean hasPostPermission(Context ctx) {
        return Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU
                || ctx.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED;
    }

    static boolean isAppInForeground() {
        final ActivityManager.RunningAppProcessInfo info = new ActivityManager.RunningAppProcessInfo();
        ActivityManager.getMyMemoryState(info);
        return info.importance == ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND;
    }

    /** Posts {@code c} (already sanitized) and returns a {@code NativeNotificationsHost.STATUS_*}. */
    @SuppressWarnings("deprecation")
    static int post(Context ctx, NotificationManager nm, NotificationContent c, int smallIcon) {
        if (nm == null) return NativeNotificationsHost.STATUS_UNSUPPORTED;
        if (!hasPostPermission(ctx)) return NativeNotificationsHost.STATUS_PERMISSION_DENIED;
        NotificationChannels.ensureBuiltIns(nm);
        if (c.channelId != null && !NotificationChannels.exists(nm, c.channelId)) {
            return NativeNotificationsHost.STATUS_NOT_FOUND;
        }
        if (c.badge != null) setBadge(ctx, c.badge);

        final int policy = isAppInForeground() ? presentation : PRESENT_ALL;
        if ((policy & (PRESENT_BANNER | PRESENT_LIST)) == 0) {
            // Foreground policy hides both banner and list entry: deliver nothing visible.
            return NativeNotificationsHost.STATUS_OK;
        }
        final boolean quiet = c.silent || (policy & PRESENT_BANNER) == 0 || (policy & PRESENT_SOUND) == 0;
        final String channelId = c.channelId != null ? c.channelId : NotificationChannels.builtIn(c.urgency, quiet);

        final Notification.Builder b = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? new Notification.Builder(ctx, channelId)
                : new Notification.Builder(ctx);
        final long nonce = NotificationIntents.newNonce();
        b.setSmallIcon(smallIcon)
                .setContentTitle(c.title)
                .setContentText(c.body)
                .setAutoCancel(true)
                .setContentIntent(NotificationIntents.body(ctx, c, nonce))
                .setDeleteIntent(NotificationIntents.dismiss(ctx, c, nonce));
        if (c.subtitle != null) b.setSubText(c.subtitle);
        if (c.tag != null) b.setGroup(c.tag);
        if (quiet && c.channelId != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            // An app channel owns its sound: silence this one post the way NotificationCompat does,
            // as a grouped child that only alerts through a (never posted) summary.
            if (c.tag == null) b.setGroup(QUIET_GROUP);
            b.setGroupAlertBehavior(Notification.GROUP_ALERT_SUMMARY);
        }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) {
            b.setPriority(c.urgency == NativeNotificationsHost.URGENCY_LOW
                    ? Notification.PRIORITY_LOW
                    : c.urgency == NativeNotificationsHost.URGENCY_CRITICAL && !quiet
                            ? Notification.PRIORITY_HIGH
                            : Notification.PRIORITY_DEFAULT);
            if (quiet) b.setSound(null);
        }
        applyBadge(ctx, b, c, policy);
        applyStyle(ctx, b, c);
        for (int i = 0; i < c.actions.size(); i++) {
            b.addAction(buildAction(ctx, c, i, nonce));
        }
        try {
            nm.notify(c.id, NativeNotificationsHost.stableNotificationId(c.id), b.build());
            return NativeNotificationsHost.STATUS_OK;
        } catch (SecurityException ex) {
            return NativeNotificationsHost.STATUS_PERMISSION_DENIED;
        }
    }

    private static void applyBadge(Context ctx, Notification.Builder b, NotificationContent c, int policy) {
        if ((policy & PRESENT_BADGE) == 0) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) b.setBadgeIconType(Notification.BADGE_ICON_NONE);
            return;
        }
        final int number = c.badge != null ? c.badge : badge(ctx);
        if (number > 0) b.setNumber(number);
    }

    private static void applyStyle(Context ctx, Notification.Builder b, NotificationContent c) {
        final Bitmap picture = firstImage(ctx, c);
        if (picture != null) {
            b.setLargeIcon(scaleDown(picture, MAX_LARGE_ICON_PX));
            b.setStyle(new Notification.BigPictureStyle()
                    .bigPicture(picture)
                    .bigLargeIcon((Bitmap) null)
                    .setSummaryText(c.body));
        } else if (!c.body.isEmpty()) {
            b.setStyle(new Notification.BigTextStyle().bigText(c.body));
        }
    }

    private static Notification.Action buildAction(Context ctx, NotificationContent c, int index, long nonce) {
        final NotificationContent.Action a = c.actions.get(index);
        final Notification.Action.Builder ab =
                new Notification.Action.Builder(null, a.label, NotificationIntents.action(ctx, c, index, nonce));
        if (a.isTextInput()) {
            ab.addRemoteInput(new RemoteInput.Builder(NotificationIntents.REPLY_KEY)
                    .setLabel(a.inputPlaceholder != null ? a.inputPlaceholder : a.label)
                    .build());
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                ab.setSemanticAction(Notification.Action.SEMANTIC_ACTION_REPLY);
            }
        } else if (a.destructive && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            ab.setSemanticAction(Notification.Action.SEMANTIC_ACTION_DELETE);
        }
        return ab.build();
    }

    /** Decodes the first local ({@code file://} / {@code asset://}) image attachment, if any. */
    static Bitmap firstImage(Context ctx, NotificationContent c) {
        for (NotificationContent.Attachment att : c.attachments) {
            if (att.kind != NotificationContent.ATTACHMENT_IMAGE) continue;
            final Bitmap bmp = decodeBounded(ctx, att.uri, MAX_PICTURE_PX);
            if (bmp != null) return bmp;
        }
        return null;
    }

    /**
     * Decodes a local image with a power-of-two {@link BitmapFactory.Options#inSampleSize} so the
     * longest edge is at most {@code maxPx}; never allocates the full-resolution bitmap. Remote
     * ({@code https://}) URIs return {@code null}: posting never blocks on the network.
     */
    static Bitmap decodeBounded(Context ctx, String uri, int maxPx) {
        final BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        if (!decode(ctx, uri, bounds) || bounds.outWidth <= 0 || bounds.outHeight <= 0) return null;
        int sample = 1;
        while (bounds.outWidth / sample > maxPx || bounds.outHeight / sample > maxPx) {
            sample *= 2;
        }
        final BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inSampleSize = sample;
        final Bitmap[] out = new Bitmap[1];
        return decodeInto(ctx, uri, opts, out) ? scaleDown(out[0], maxPx) : null;
    }

    private static boolean decode(Context ctx, String uri, BitmapFactory.Options opts) {
        return decodeInto(ctx, uri, opts, null);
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

    private static InputStream open(Context ctx, String uri) throws IOException {
        if (uri.startsWith("file://")) {
            final String path = Uri.parse(uri).getPath();
            return path != null ? new FileInputStream(path) : null;
        }
        if (uri.startsWith("asset://")) {
            return ctx.getAssets().open(uri.substring("asset://".length()));
        }
        return null;
    }

    /** Sampled decodes may round dimensions up past {@code maxPx}: scale any remainder down. */
    private static Bitmap scaleDown(Bitmap src, int maxPx) {
        final int w = src.getWidth();
        final int h = src.getHeight();
        final int longest = Math.max(w, h);
        if (longest <= maxPx) return src;
        final float k = maxPx / (float) longest;
        return Bitmap.createScaledBitmap(src, Math.max(1, Math.round(w * k)), Math.max(1, Math.round(h * k)), true);
    }
}
