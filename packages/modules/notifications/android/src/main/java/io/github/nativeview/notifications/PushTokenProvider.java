package io.github.nativeview.notifications;

import android.content.Context;
import android.content.Intent;

/**
 * Pluggable remote push transport (FCM, UnifiedPush, or an app's own service) registered with
 * {@link NativeNotificationsHost#setPushTokenProvider}. The core module has no Google Play Services
 * or Firebase dependency; the optional {@code nativeview-notifications-android-fcm} library supplies
 * an FCM implementation.
 *
 * Providers report later token rotations through {@link NativeNotificationsHost#onPushTokenRefreshed}
 * and inbound messages through {@link NativeNotificationsHost#onRemotePushReceived}. Transports that
 * display notifications themselves report them through
 * {@link NativeNotificationsHost#onRemoteNotificationDelivered} and recognize their taps in
 * {@link #handleLaunchIntent}.
 */
public interface PushTokenProvider {
    /** Completion callback; {@code status} is a {@code NativeNotificationsHost.STATUS_*} code. */
    interface Callback {
        void onComplete(int status, String token);
    }

    /** {@code PushTransportKind} raw value ({@code Fcm = 2}, {@code UnifiedPush = 5}, {@code Custom = 6}). */
    int getTransportKind();

    /** Obtains (or creates) the device token / endpoint; may complete on any thread. */
    void registerToken(Callback callback);

    /** Invalidates the device token / endpoint; completes with a {@code null} token. */
    void unregisterToken(Callback callback);

    /**
     * Recognizes the launch intent of a tap on a notification this transport displayed itself (for
     * example an FCM {@code notification} message shown while the app was in the background) and
     * reports it through {@link NativeNotificationsHost#onRemoteNotificationOpened}.
     * {@link NativeNotificationsHost#handleLaunchIntent} offers every intent that is not a NativeView
     * launch intent and was not relaunched from Recents. Returns {@code true} when a
     * {@code Clicked} event was dispatched. The default recognizes nothing.
     */
    default boolean handleLaunchIntent(Context context, Intent intent) {
        return false;
    }
}
