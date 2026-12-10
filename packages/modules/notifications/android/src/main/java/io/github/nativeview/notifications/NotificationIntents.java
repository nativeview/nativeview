package io.github.nativeview.notifications;

import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ThreadLocalRandom;

/**
 * Builds the {@link PendingIntent}s attached to posted notifications and decodes them back into
 * {@link NotificationEvents} records.
 *
 * Body taps and {@code foreground = true} action buttons open the app's launch Activity directly
 * ({@link PendingIntent#getActivity}, no broadcast trampoline); background buttons, inline replies,
 * and swipe-dismissals go to {@link NotificationActionReceiver}. Each intent records in
 * {@link NotificationActionReceiver#EXTRA_FOREGROUND} whether it actually opens the app: Activity
 * launches do, receiver broadcasts (including inline replies on {@code foreground = true}
 * text-input actions and foreground buttons without a launch Activity) do not.
 */
final class NotificationIntents {
    private NotificationIntents() {}

    static final String REPLY_KEY = "nv_reply_text";

    private static final int SALT_BODY = 0;
    private static final int SALT_DISMISS = 1;
    private static final int SALT_ACTION_BASE = 10;

    /** Private preferences holding the launch-intent dedupe state. */
    static final String PREFS = "nv_notifications_launch";
    /** Handled launch-intent keys (survives process death + Activity recreation). */
    private static final KeyRing HANDLED = new KeyRing(PREFS, "handled", 32, false);

    /** Fresh non-zero identity for one posted notification's intents. */
    static long newNonce() {
        long n;
        do {
            n = ThreadLocalRandom.current().nextLong();
        } while (n == 0L);
        return n;
    }

    static PendingIntent body(Context ctx, NotificationContent c, long nonce) {
        final PendingIntent launch = activity(ctx, c, null, NotificationActionReceiver.NO_ACTION_INDEX, nonce, SALT_BODY);
        if (launch != null) return launch;
        return broadcast(ctx, NotificationActionReceiver.ACTION_CLICKED, c, null,
                NotificationActionReceiver.NO_ACTION_INDEX, nonce, SALT_BODY, false);
    }

    static PendingIntent dismiss(Context ctx, NotificationContent c, long nonce) {
        return broadcast(ctx, NotificationActionReceiver.ACTION_DISMISSED, c, null,
                NotificationActionReceiver.NO_ACTION_INDEX, nonce, SALT_DISMISS, false);
    }

    static PendingIntent action(Context ctx, NotificationContent c, int index, long nonce) {
        final NotificationContent.Action a = c.actions.get(index);
        final int salt = SALT_ACTION_BASE + index;
        if (a.isTextInput()) {
            return broadcast(ctx, NotificationActionReceiver.ACTION_REPLY, c, a.id, index, nonce, salt, true);
        }
        if (a.foreground) {
            final PendingIntent launch = activity(ctx, c, a.id, index, nonce, salt);
            if (launch != null) return launch;
        }
        return broadcast(ctx, NotificationActionReceiver.ACTION_CLICKED, c, a.id, index, nonce, salt, false);
    }

    private static PendingIntent activity(
            Context ctx, NotificationContent c, String actionId, int index, long nonce, int salt) {
        final Intent launch = ctx.getPackageManager().getLaunchIntentForPackage(ctx.getPackageName());
        if (launch == null) return null;
        launch.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP
                | Intent.FLAG_ACTIVITY_CLEAR_TOP
                | Intent.FLAG_ACTIVITY_NEW_TASK);
        // Never filterEquals the task's root (MAIN/LAUNCHER) intent, which would only bring the
        // task forward without delivering this intent (API 24-28 have no Intent identifier).
        launch.removeCategory(Intent.CATEGORY_LAUNCHER);
        launch.setAction(NotificationActionReceiver.ACTION_LAUNCH);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            launch.setIdentifier("nvnotif:" + c.id + ":" + salt);
        }
        putPayload(launch, c, actionId, index, nonce, true);
        launch.putExtra(NotificationActionReceiver.EXTRA_LAUNCH, true);
        LaunchAuth.sign(ctx, launch);
        return PendingIntent.getActivity(ctx, requestCode(c.id, salt), launch, immutableFlags());
    }

    private static PendingIntent broadcast(
            Context ctx,
            String action,
            NotificationContent c,
            String actionId,
            int index,
            long nonce,
            int salt,
            boolean mutable) {
        final Intent intent = new Intent(ctx, NotificationActionReceiver.class);
        intent.setAction(action);
        intent.setData(Uri.fromParts("nvnotif", c.id, Integer.toString(salt)));
        // A body tap is a body click even without a launch Activity (normalized to foreground).
        final boolean bodyTap = index < 0 && NotificationActionReceiver.ACTION_CLICKED.equals(action);
        putPayload(intent, c, actionId, index, nonce, bodyTap);
        int flags = PendingIntent.FLAG_UPDATE_CURRENT;
        if (mutable) {
            // RemoteInput fills the reply into the intent, which requires a mutable PendingIntent.
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) flags |= PendingIntent.FLAG_MUTABLE;
        } else {
            flags = immutableFlags();
        }
        return PendingIntent.getBroadcast(ctx, requestCode(c.id, salt), intent, flags);
    }

    private static int immutableFlags() {
        return PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE;
    }

    private static void putPayload(
            Intent intent, NotificationContent c, String actionId, int index, long nonce, boolean foreground) {
        intent.putExtra(NotificationActionReceiver.EXTRA_ID, c.id);
        intent.putExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, index);
        intent.putExtra(NotificationActionReceiver.EXTRA_NONCE, nonce);
        intent.putExtra(NotificationActionReceiver.EXTRA_IS_REMOTE, c.isRemote);
        intent.putExtra(NotificationActionReceiver.EXTRA_FOREGROUND, foreground);
        if (actionId != null) intent.putExtra(NotificationActionReceiver.EXTRA_ACTION_ID, actionId);
        if (c.url != null) intent.putExtra(NotificationActionReceiver.EXTRA_URL, c.url);
        if (!c.data.isEmpty()) {
            final int n = c.data.size();
            final String[] keys = new String[n];
            final String[] values = new String[n];
            for (int i = 0; i < n; i++) {
                keys[i] = c.data.get(i).key;
                values[i] = c.data.get(i).value;
            }
            intent.putExtra(NotificationActionReceiver.EXTRA_DATA_KEYS, keys);
            intent.putExtra(NotificationActionReceiver.EXTRA_DATA_VALUES, values);
        }
    }

    /** Decodes and dispatches the event carried by {@code intent}; returns {@code null} if invalid. */
    static NotificationEvents.Record dispatch(Intent intent, int kind, CharSequence replyText) {
        final String id = intent.getStringExtra(NotificationActionReceiver.EXTRA_ID);
        final int idx = intent.getIntExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX,
                NotificationActionReceiver.NO_ACTION_INDEX);
        return NotificationEvents.dispatch(
                kind,
                id,
                idx >= 0 ? intent.getStringExtra(NotificationActionReceiver.EXTRA_ACTION_ID) : null,
                idx >= 0 ? Integer.valueOf(idx) : null,
                replyText,
                intent.getStringExtra(NotificationActionReceiver.EXTRA_URL),
                readData(intent),
                intent.getBooleanExtra(NotificationActionReceiver.EXTRA_IS_REMOTE, false),
                // Untracked intents (no per-action flag) default to foreground.
                intent.getBooleanExtra(NotificationActionReceiver.EXTRA_FOREGROUND, true));
    }

    private static List<NotificationContent.DataEntry> readData(Intent intent) {
        final String[] keys = intent.getStringArrayExtra(NotificationActionReceiver.EXTRA_DATA_KEYS);
        final String[] values = intent.getStringArrayExtra(NotificationActionReceiver.EXTRA_DATA_VALUES);
        if (keys == null || values == null) return null;
        final int n = Math.min(keys.length, values.length);
        final List<NotificationContent.DataEntry> out = new ArrayList<>(n);
        for (int i = 0; i < n; i++) {
            out.add(new NotificationContent.DataEntry(keys[i], values[i]));
        }
        return out;
    }

    /**
     * Dispatches the {@code Clicked} event carried by a launch intent exactly once. Re-reading the
     * same intent (a second {@code handleLaunchIntent} call, Activity recreation, process restore,
     * or a launch from Recents) never dispatches again.
     *
     * Intents with {@link NotificationActionReceiver#ACTION_LAUNCH} or an
     * {@link NotificationActionReceiver#EXTRA_LAUNCH} marker are NativeView's own and must carry a
     * valid {@link LaunchAuth} MAC; they never reach the push transport, also on later re-reads (the
     * marker stays, set to {@code false}). Any other intent is offered to the installed
     * {@link PushTokenProvider}, which recognizes taps on notifications it displayed itself (see
     * {@link NotificationPush#opened}). Malformed extras (the launch Activity is exported, so another
     * app may send unparcelable ones) dispatch nothing.
     */
    static boolean consumeLaunch(Context ctx, Intent intent) {
        if (intent == null) return false;
        try {
            final boolean nativeView = intent.hasExtra(NotificationActionReceiver.EXTRA_LAUNCH)
                    || NotificationActionReceiver.ACTION_LAUNCH.equals(intent.getAction());
            if (!nativeView) {
                return !launchedFromHistory(intent) && NotificationPush.handleLaunchIntent(ctx, intent);
            }
            return consumeLocalLaunch(ctx, intent);
        } catch (RuntimeException malformed) {
            // BadParcelableException and friends from unparcelling a foreign intent's extras.
            return false;
        }
    }

    private static boolean consumeLocalLaunch(Context ctx, Intent intent) {
        final boolean marked = intent.getBooleanExtra(NotificationActionReceiver.EXTRA_LAUNCH, false);
        intent.putExtra(NotificationActionReceiver.EXTRA_LAUNCH, false);
        // Verify (and strip the MAC) before anything else: the launch Activity is exported.
        if (!LaunchAuth.verify(ctx, intent) || !marked || launchedFromHistory(intent)) return false;
        final String key = intent.getLongExtra(NotificationActionReceiver.EXTRA_NONCE, 0L) + "/"
                + intent.getIntExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, -1);
        if (!HANDLED.add(ctx, key)) return false;
        final String id = intent.getStringExtra(NotificationActionReceiver.EXTRA_ID);
        if (intent.getIntExtra(NotificationActionReceiver.EXTRA_ACTION_INDEX, -1) >= 0
                && NotificationValidator.isValidId(id)) {
            cancelPosted(ctx, id);
        }
        return dispatch(intent, NativeNotificationsHost.EVENT_CLICKED, null) != null;
    }

    private static boolean launchedFromHistory(Intent intent) {
        return (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0;
    }

    static void cancelPosted(Context ctx, String id) {
        final NotificationManager nm = (NotificationManager) ctx.getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm != null) nm.cancel(id, NativeNotificationsHost.stableNotificationId(id));
    }

    private static int requestCode(String id, int salt) {
        return ((id.hashCode() * 31) ^ salt) & 0x7FFFFFFF;
    }
}
