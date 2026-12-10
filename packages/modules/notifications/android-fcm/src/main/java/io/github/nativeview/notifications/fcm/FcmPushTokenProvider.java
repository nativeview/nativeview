package io.github.nativeview.notifications.fcm;

import android.content.Context;
import android.content.Intent;

import com.google.firebase.messaging.FirebaseMessaging;

import io.github.nativeview.notifications.NativeNotificationsHost;
import io.github.nativeview.notifications.PushTokenProvider;

/**
 * Firebase Cloud Messaging {@link PushTokenProvider}. Call {@link #install()} once (typically in
 * {@code Application.onCreate}, after Firebase is configured through {@code google-services.json}
 * or {@code FirebaseApp.initializeApp}); {@link NvFirebaseMessagingService} then forwards token
 * rotations and inbound messages into {@link NativeNotificationsHost}.
 *
 * Installing the provider also makes {@link NativeNotificationsHost#handleLaunchIntent} report taps
 * on notifications Firebase displayed while the app was in the background (see
 * {@link #handleLaunchIntent}).
 */
public final class FcmPushTokenProvider implements PushTokenProvider {
    /** {@code PushTransportKind.Fcm}. */
    public static final int TRANSPORT_FCM = 2;

    /** Token operations, separated from {@link FirebaseMessaging} so they can be substituted in tests. */
    interface TokenSource {
        void getToken(Callback callback);

        void deleteToken(Callback callback);
    }

    private final TokenSource source;

    public FcmPushTokenProvider() {
        this(new FirebaseTokenSource());
    }

    FcmPushTokenProvider(TokenSource source) {
        this.source = source;
    }

    /** Creates the provider and installs it as the process-wide push transport. */
    public static FcmPushTokenProvider install() {
        final FcmPushTokenProvider provider = new FcmPushTokenProvider();
        NativeNotificationsHost.setPushTokenProvider(provider);
        return provider;
    }

    @Override
    public int getTransportKind() {
        return TRANSPORT_FCM;
    }

    @Override
    public void registerToken(Callback callback) {
        source.getToken(callback);
    }

    @Override
    public void unregisterToken(Callback callback) {
        source.deleteToken(callback);
    }

    /**
     * Reports a tap on a notification Firebase displayed while the app was in the background: a
     * launch intent carrying {@code google.message_id} of a message {@link NvFirebaseMessagingService}
     * received. Dispatches {@code Clicked} with {@code isRemote = true} and {@code foreground = true},
     * the {@code nv_id} / {@code url} conventions of {@link NvFirebaseMessagingService}, and the
     * sender's data entries; each message id is reported at most once and the marker is stripped.
     */
    @Override
    public boolean handleLaunchIntent(Context context, Intent intent) {
        return FcmMessages.openLaunch(context, intent);
    }

    private static final class FirebaseTokenSource implements TokenSource {
        @Override
        public void getToken(Callback callback) {
            final FirebaseMessaging fcm = instance(callback);
            if (fcm == null) return;
            fcm.getToken().addOnCompleteListener(task -> {
                if (task.isSuccessful() && task.getResult() != null) {
                    callback.onComplete(NativeNotificationsHost.STATUS_OK, task.getResult());
                } else {
                    callback.onComplete(NativeNotificationsHost.STATUS_IO_ERROR, null);
                }
            });
        }

        @Override
        public void deleteToken(Callback callback) {
            final FirebaseMessaging fcm = instance(callback);
            if (fcm == null) return;
            fcm.deleteToken().addOnCompleteListener(task -> callback.onComplete(
                    task.isSuccessful() ? NativeNotificationsHost.STATUS_OK : NativeNotificationsHost.STATUS_IO_ERROR,
                    null));
        }

        /** {@code null} (after reporting {@code UNSUPPORTED}) when Firebase is not configured. */
        private static FirebaseMessaging instance(Callback callback) {
            try {
                return FirebaseMessaging.getInstance();
            } catch (IllegalStateException notInitialized) {
                callback.onComplete(NativeNotificationsHost.STATUS_UNSUPPORTED, null);
                return null;
            }
        }
    }
}
