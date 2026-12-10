package io.github.nativeview.splash;

import android.app.Activity;
import android.os.Bundle;

import java.lang.reflect.Method;

/**
 * Per-Activity lifecycle facade for {@code nativeview-splash}.
 *
 * <p>Attaches the native splash controller during {@code Activity.onCreate}, registers the
 * Direct-FFI host (preferring Kotlin {@code AndroidSplashHost} when present on the classpath and
 * falling back to pure-Java {@link SplashNative} in zero-Kotlin {@code android-view} builds),
 * forwards first-frame dismissal, and cleans up on {@code Activity.onDestroy}.
 */
public final class ActivitySplash {
    private final NativeSplashHost nativeHost;
    private final AutoCloseable registration;

    private ActivitySplash(NativeSplashHost nativeHost, AutoCloseable registration) {
        this.nativeHost = nativeHost;
        this.registration = registration;
    }

    /** Creates, attaches, and registers the Activity's splash controller for a fresh launch. */
    public static ActivitySplash onCreate(Activity activity) {
        return onCreate(activity, null);
    }

    /**
     * Creates, attaches, and registers the Activity's splash controller. When
     * {@code savedInstanceState != null} (Activity recreation), starts directly in
     * {@link NativeSplashHost#STATE_HIDDEN} without blocking {@code OnPreDrawListener}.
     */
    public static ActivitySplash onCreate(Activity activity, Bundle savedInstanceState) {
        final NativeSplashHost host = new NativeSplashHost(activity, savedInstanceState != null);
        host.attach();
        final AutoCloseable reg = tryRegisterDirectHost(host);
        return new ActivitySplash(host, reg);
    }

    private static AutoCloseable tryRegisterDirectHost(NativeSplashHost nativeHost) {
        try {
            final Class<?> hostClass =
                    Class.forName("io.github.nativeview.splash.AndroidSplashHost");
            final Method register =
                    hostClass.getMethod("registerForActivity", NativeSplashHost.class);
            final Object result = register.invoke(null, nativeHost);
            if (result instanceof AutoCloseable) {
                return (AutoCloseable) result;
            }
        } catch (ClassNotFoundException | NoSuchMethodException | UnsatisfiedLinkError e) {
            // Fall through to pure-Java Direct-FFI registration below.
        } catch (ReflectiveOperationException e) {
            // Fall through to pure-Java Direct-FFI registration below.
        }
        return SplashNative.registerForActivity(nativeHost);
    }

    /** Signals that the host surface painted its first frame. */
    public void notifyFirstFrame() {
        nativeHost.notifyFirstFrame();
    }

    /** Unconditionally dismisses the splash overlay (e.g. when displaying a fatal load error). */
    public void forceHide() {
        nativeHost.forceHide();
    }

    /** Returns the underlying {@link NativeSplashHost}. */
    public NativeSplashHost nativeHost() {
        return nativeHost;
    }

    /** Releases the splash overlay and unregisters the Direct-FFI host. */
    public void onDestroy() {
        nativeHost.destroy();
        if (registration != null) {
            try {
                registration.close();
            } catch (Exception ignored) {
                // Best-effort teardown.
            }
        }
    }
}
