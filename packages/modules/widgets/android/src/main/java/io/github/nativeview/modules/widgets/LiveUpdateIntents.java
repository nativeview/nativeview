package io.github.nativeview.modules.widgets;

import io.github.nativeview.notifications.live.LiveUpdates;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.drawable.Icon;
import android.net.Uri;
import io.github.nativeview.host.WireCodec;
import io.github.nativeview.host.Xxh64;

/**
 * Deterministic {@link PendingIntent} builders and URI-based {@link Icon} resolution for Android
 * Live Update notifications (zero-AndroidX, Android 12+ trampoline-safe).
 */
final class LiveUpdateIntents {
    static final String EXTRA_LIVE_ACTION_ID = "io.github.nativeview.widgets.EXTRA_LIVE_ACTION_ID";
    static final String EXTRA_LIVE_UPDATE_URL = "io.github.nativeview.widgets.EXTRA_LIVE_UPDATE_URL";

    private static final long REQUEST_CODE_SEED = 0x517C_C1B7_2722_0A95L;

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
        final String cleanUrl = LiveUpdates.trimToNull(action.url);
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
        final String cleanUrl = LiveUpdates.trimToNull(url);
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
}
