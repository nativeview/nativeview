package io.github.nativeview.notifications;

/**
 * Pluggable remote push transport (FCM, UnifiedPush, or an app's own service) registered with
 * {@link NativeNotificationsHost#setPushTokenProvider}. The core module has no Google Play Services
 * or Firebase dependency; the optional {@code nativeview-notifications-android-fcm} library supplies
 * an FCM implementation.
 *
 * Providers report later token rotations through {@link NativeNotificationsHost#onPushTokenRefreshed}
 * and inbound messages through {@link NativeNotificationsHost#onRemotePushReceived}.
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
}
