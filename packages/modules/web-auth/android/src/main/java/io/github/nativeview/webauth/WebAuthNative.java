package io.github.nativeview.webauth;

import android.app.Activity;
import android.os.Handler;
import android.os.Looper;

import java.lang.ref.WeakReference;
import java.nio.charset.StandardCharsets;
import java.util.Iterator;
import java.util.LinkedHashSet;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Pure-Java Direct-FFI bridge for {@code packages/modules/web-auth/android/jni/Core.cpp} (linked
 * into {@code libnv_android_shell.so}), enabling zero-Kotlin {@code android-view} APKs to launch
 * Android Custom Tabs via {@link NativeWebAuthHost} and settle redirects/cancellations cleanly.
 */
public final class WebAuthNative {
    private static final int MAX_CANCEL_TOMBSTONES = 256;

    private static final Object STATIC_LOCK = new Object();
    private static WebAuthNative activeHost;
    private static int refCount;

    private final NativeWebAuthHost nativeHost;
    private final Looper mainLooper;
    private final Handler mainHandler;
    private final Object lock = new Object();
    private final LinkedHashSet<Long> cancelled = new LinkedHashSet<>();
    private Long activeRequestId;
    private volatile WeakReference<Activity> activityRef;
    private volatile boolean disposed;

    private WebAuthNative(NativeWebAuthHost nativeHost, Activity activity) {
        this.nativeHost = nativeHost;
        this.mainLooper = Looper.getMainLooper();
        this.mainHandler = this.mainLooper != null ? new Handler(this.mainLooper) : null;
        this.activityRef = activity != null ? new WeakReference<>(activity) : null;
    }

    /**
     * Registers the pure-Java WebAuth Direct-FFI host backed by {@code nativeHost} and
     * {@code activity}, returning an {@link AutoCloseable} teardown handle.
     */
    public static AutoCloseable registerForActivity(NativeWebAuthHost nativeHost, Activity activity) {
        if (nativeHost == null) return null;
        final WebAuthNative instance = new WebAuthNative(nativeHost, activity);
        synchronized (STATIC_LOCK) {
            final WebAuthNative prev = activeHost;
            activeHost = instance;
            if (refCount == 0) {
                final int rc;
                try {
                    rc = nativeRegister();
                } catch (UnsatisfiedLinkError e) {
                    activeHost = prev;
                    return null;
                }
                if (rc < 0) {
                    activeHost = prev;
                    return null;
                }
            }
            refCount += 1;
        }
        return () -> release(instance);
    }

    private static void release(WebAuthNative instance) {
        instance.dispose();
        synchronized (STATIC_LOCK) {
            if (refCount == 0) return;
            refCount -= 1;
            if (activeHost == instance) {
                activeHost = null;
            }
            if (refCount == 0) {
                try {
                    nativeUnregister();
                } catch (UnsatisfiedLinkError ignored) {
                }
            }
        }
    }

    private int startAuthenticate(long requestId, String url, String callbackScheme, boolean ephemeralSession) {
        if (disposed) {
            return NativeWebAuthHost.STATUS_CANCELLED;
        }
        if (!WebAuthValidator.isValidAuthUrl(url) || !WebAuthValidator.isValidCallbackScheme(callbackScheme)) {
            return NativeWebAuthHost.STATUS_INVALID_ARG;
        }
        synchronized (lock) {
            if (disposed) return NativeWebAuthHost.STATUS_CANCELLED;
            if (cancelled.remove(requestId)) return NativeWebAuthHost.STATUS_CANCELLED;
            if (activeRequestId != null) return NativeWebAuthHost.STATUS_INVALID_ARG;
            activeRequestId = requestId;
        }

        final Runnable launch = () -> {
            final boolean stillActive;
            synchronized (lock) {
                stillActive = !disposed && activeRequestId != null && activeRequestId == requestId;
            }
            if (!stillActive) return;

            final AtomicBoolean completed = new AtomicBoolean(false);
            final Activity activity = activityRef != null ? activityRef.get() : null;
            final int status = nativeHost.authenticate(
                    activity,
                    url,
                    callbackScheme,
                    ephemeralSession,
                    (resStatus, outcomeRaw, callbackUrl) -> {
                        final boolean wasActive = clearIfActive(requestId);
                        if (!wasActive || !completed.compareAndSet(false, true)) return;
                        final byte[] cbBytes = (resStatus == NativeWebAuthHost.STATUS_OK
                                && outcomeRaw == NativeWebAuthHost.OUTCOME_COMPLETED
                                && callbackUrl != null)
                                ? callbackUrl.getBytes(StandardCharsets.UTF_8)
                                : null;
                        completeNative(requestId, resStatus, outcomeRaw, cbBytes);
                    });

            if (status != NativeWebAuthHost.STATUS_OK) {
                final boolean wasActive = clearIfActive(requestId);
                if (wasActive && completed.compareAndSet(false, true)) {
                    completeNative(requestId, status, 0, null);
                }
            }
        };

        if (mainHandler != null && Looper.myLooper() != mainLooper) {
            mainHandler.post(launch);
        } else {
            launch.run();
        }
        return NativeWebAuthHost.STATUS_OK;
    }

    private boolean clearIfActive(long requestId) {
        synchronized (lock) {
            if (activeRequestId != null && activeRequestId == requestId) {
                activeRequestId = null;
                return !disposed;
            }
            return false;
        }
    }

    private void cancelRequest(long requestId) {
        final boolean cancelNative;
        synchronized (lock) {
            if (activeRequestId != null && activeRequestId == requestId) {
                activeRequestId = null;
                cancelNative = true;
            } else {
                if (cancelled.size() >= MAX_CANCEL_TOMBSTONES) {
                    final Iterator<Long> it = cancelled.iterator();
                    if (it.hasNext()) {
                        it.next();
                        it.remove();
                    }
                }
                cancelled.add(requestId);
                cancelNative = false;
            }
        }
        if (cancelNative) {
            nativeHost.cancelSession();
        }
    }

    private void dispose() {
        final Long pending;
        synchronized (lock) {
            disposed = true;
            pending = activeRequestId;
            activeRequestId = null;
            cancelled.clear();
        }
        if (pending != null) {
            completeNative(pending, NativeWebAuthHost.STATUS_OK, NativeWebAuthHost.OUTCOME_CANCELLED, null);
        }
    }

    private static void completeNative(long requestId, int status, int outcome, byte[] callbackUrl) {
        try {
            nativeCompleteAuth(requestId, status, outcome, callbackUrl);
        } catch (UnsatisfiedLinkError ignored) {
        }
    }

    static int canAuthenticateFromNative() {
        final WebAuthNative host;
        synchronized (STATIC_LOCK) {
            host = activeHost;
        }
        return host != null && host.nativeHost.canAuthenticate() ? 1 : 0;
    }

    static int authenticateFromNative(long requestId, byte[] url, byte[] callbackScheme, boolean ephemeralSession) {
        final WebAuthNative host;
        synchronized (STATIC_LOCK) {
            host = activeHost;
        }
        if (host == null) return NativeWebAuthHost.STATUS_UNSUPPORTED;
        final String urlStr = url != null ? new String(url, StandardCharsets.UTF_8) : "";
        final String schemeStr = callbackScheme != null ? new String(callbackScheme, StandardCharsets.UTF_8) : "";
        return host.startAuthenticate(requestId, urlStr, schemeStr, ephemeralSession);
    }

    static int cancelSessionFromNative() {
        final WebAuthNative host;
        synchronized (STATIC_LOCK) {
            host = activeHost;
        }
        return host != null ? host.nativeHost.cancelSession() : NativeWebAuthHost.STATUS_OK;
    }

    static void cancelFromNative(long requestId) {
        final WebAuthNative host;
        synchronized (STATIC_LOCK) {
            host = activeHost;
        }
        if (host != null) {
            host.cancelRequest(requestId);
        }
    }

    private static native int nativeRegister();

    private static native void nativeUnregister();

    private static native void nativeCompleteAuth(long requestId, int status, int outcome, byte[] callbackUrl);
}
