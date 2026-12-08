package io.github.nativeview.webauth;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;

import java.lang.reflect.Method;

/**
 * Per-Activity lifecycle & Direct-FFI registration helper for {@code hosts/android-shell} and
 * pure-Java Android hosts.
 *
 * <p>Instantiates {@link NativeWebAuthHost} and, when the Kotlin Direct-FFI bridge
 * ({@code AndroidWebAuthHost} + {@code WebAuthHostBridge}) and native JNI runtime are present,
 * registers {@code AndroidWebAuthHost} into Direct-FFI so Rust apps receive live browser auth
 * calls. In pure-Java or unit-test environments without Kotlin/JNI, falls back gracefully while
 * preserving {@link NativeWebAuthHost} callback and lifecycle delivery.
 */
public final class ActivityWebAuth {
    private final NativeWebAuthHost nativeHost;
    private final AutoCloseable registration;

    private ActivityWebAuth(NativeWebAuthHost nativeHost, AutoCloseable registration) {
        this.nativeHost = nativeHost;
        this.registration = registration;
    }

    /**
     * Creates and registers the Activity's web-auth host and delivers any initial redirect URI on
     * {@code launchIntent}.
     */
    public static ActivityWebAuth onCreate(Activity activity, Intent launchIntent) {
        final NativeWebAuthHost host = new NativeWebAuthHost(activity);
        final AutoCloseable reg = tryRegisterDirectHost(host, activity);
        final ActivityWebAuth handle = new ActivityWebAuth(host, reg);
        if (launchIntent != null && launchIntent.getData() != null) {
            handle.deliverCallbackUri(launchIntent.getData());
        }
        return handle;
    }

    private static AutoCloseable tryRegisterDirectHost(NativeWebAuthHost nativeHost, Activity activity) {
        try {
            final Class<?> hostClass = Class.forName("io.github.nativeview.webauth.AndroidWebAuthHost");
            final Method register = hostClass.getMethod(
                    "registerForActivity", NativeWebAuthHost.class, Activity.class);
            final Object result = register.invoke(null, nativeHost, activity);
            if (result instanceof AutoCloseable) {
                return (AutoCloseable) result;
            }
        } catch (ClassNotFoundException | NoSuchMethodException | UnsatisfiedLinkError e) {
            // Fall through to pure-Java Direct-FFI registration below.
        } catch (ReflectiveOperationException e) {
            // Fall through to pure-Java Direct-FFI registration below.
        }
        return WebAuthNative.registerForActivity(nativeHost, activity);
    }

    /** Delivers an incoming callback URI to this Activity's host or any other active host. */
    public boolean deliverCallbackUri(Uri uri) {
        if (uri == null) return false;
        return nativeHost.deliverCallbackUri(uri)
                || NativeWebAuthHost.deliverCallbackUriIfActive(uri);
    }

    /** Forwards {@code Activity.onPause()} to gate Custom Tabs cancellation. */
    public void onPause() {
        nativeHost.onHostPause();
        NativeWebAuthHost.onHostPauseIfActive();
    }

    /** Forwards {@code Activity.onResume()} so dismissed Custom Tabs resolve {@code Cancelled}. */
    public void onResume() {
        nativeHost.onHostResume();
        NativeWebAuthHost.onHostResumeIfActive();
    }

    /** Unregisters the Direct-FFI host and disposes the underlying {@link NativeWebAuthHost}. */
    public void onDestroy() {
        if (registration != null) {
            try {
                registration.close();
            } catch (Exception ignored) {
                // Best-effort teardown during Activity destruction.
            }
        }
        nativeHost.dispose();
    }
}
