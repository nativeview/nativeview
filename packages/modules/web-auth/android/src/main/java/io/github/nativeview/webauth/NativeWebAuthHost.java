package io.github.nativeview.webauth;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;

import java.lang.ref.WeakReference;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.Iterator;
import java.util.List;
import java.util.Set;

/**
 * Pure Android SDK Custom Tabs web-auth host (zero AndroidX).
 *
 * <p>Launches {@link Intent#ACTION_VIEW} with the standard Custom Tabs session extra
 * ({@code android.support.customtabs.extra.SESSION} null Binder), {@link Intent#EXTRA_REFERRER},
 * and {@code androidx.browser.customtabs.extra.ENABLE_EPHEMERAL_BROWSING} when ephemeral sessions
 * are requested, preferring an installed browser package that handles browsable {@code https://}
 * intents AND advertises {@code CustomTabsService}, falling back cleanly to the default browser.
 *
 * <p>Host Activities forward callback intents to {@link #deliverCallbackUri(Uri)} (from
 * {@code onNewIntent}/{@code onCreate}) and pause/resume lifecycle transitions to
 * {@link #onHostPause()} / {@link #onHostResume()} so returning from Custom Tabs without a redirect
 * resolves {@link #OUTCOME_CANCELLED} without racing {@code onNewIntent}.
 */
public final class NativeWebAuthHost {
    /** Matches {@code NvModStatus::Ok}. */
    public static final int STATUS_OK = 0;
    /** Matches {@code NvModStatus::Unsupported}. */
    public static final int STATUS_UNSUPPORTED = -2;
    /** Matches {@code NvModStatus::PermissionDenied}. */
    public static final int STATUS_PERMISSION_DENIED = -3;
    /** Matches {@code NvModStatus::InvalidArg}. */
    public static final int STATUS_INVALID_ARG = -4;
    /** Matches {@code NvModStatus::Cancelled}. */
    public static final int STATUS_CANCELLED = -6;
    /** Matches {@code NvModStatus::IoError}. */
    public static final int STATUS_IO_ERROR = -7;

    /** Matches {@code WebAuthOutcome::Completed}. */
    public static final int OUTCOME_COMPLETED = 1;
    /** Matches {@code WebAuthOutcome::Cancelled}. */
    public static final int OUTCOME_CANCELLED = 2;

    /** Standard Custom Tabs binder extra key (zero AndroidX dependency). */
    public static final String EXTRA_CUSTOM_TABS_SESSION =
            "android.support.customtabs.extra.SESSION";
    /** Standard Custom Tabs ephemeral browsing extra key (zero AndroidX dependency). */
    public static final String EXTRA_ENABLE_EPHEMERAL_BROWSING =
            "androidx.browser.customtabs.extra.ENABLE_EPHEMERAL_BROWSING";
    /** Standard Custom Tabs service action used to discover Custom Tabs browsers. */
    public static final String ACTION_CUSTOM_TABS_SERVICE =
            "android.support.customtabs.action.CustomTabsService";

    /** Completion callback invoked once per accepted authentication session. */
    public interface AuthCallback {
        void onResult(int status, int outcome, String callbackUrl);
    }

    private static final class ActiveSession {
        final String expectedScheme;
        final AuthCallback callback;
        boolean launched;
        boolean pausedAfterLaunch;

        ActiveSession(String expectedScheme, AuthCallback callback) {
            this.expectedScheme = expectedScheme;
            this.callback = callback;
        }
    }

    private static final Object ACTIVE_HOSTS_LOCK = new Object();
    private static final List<WeakReference<NativeWebAuthHost>> ACTIVE_HOSTS = new ArrayList<>();

    private final Context appContext;
    private final Object lock = new Object();
    private ActiveSession activeSession;
    private boolean disposed;

    public NativeWebAuthHost(Context context) {
        if (context == null) {
            throw new IllegalArgumentException("context must not be null");
        }
        this.appContext = context.getApplicationContext() != null
                ? context.getApplicationContext()
                : context;
        synchronized (ACTIVE_HOSTS_LOCK) {
            pruneDeadHostsLocked();
            ACTIVE_HOSTS.add(new WeakReference<>(this));
        }
    }

    private static void pruneDeadHostsLocked() {
        final Iterator<WeakReference<NativeWebAuthHost>> it = ACTIVE_HOSTS.iterator();
        while (it.hasNext()) {
            if (it.next().get() == null) {
                it.remove();
            }
        }
    }

    private static List<NativeWebAuthHost> snapshotLiveHosts() {
        final List<NativeWebAuthHost> out = new ArrayList<>();
        synchronized (ACTIVE_HOSTS_LOCK) {
            final Iterator<WeakReference<NativeWebAuthHost>> it = ACTIVE_HOSTS.iterator();
            while (it.hasNext()) {
                final NativeWebAuthHost h = it.next().get();
                if (h == null) {
                    it.remove();
                } else {
                    out.add(h);
                }
            }
        }
        return out;
    }

    /** Delivers an incoming callback URI to any live host with a matching active session. */
    public static boolean deliverCallbackUriIfActive(Uri uri) {
        if (uri == null) return false;
        final List<NativeWebAuthHost> hosts = snapshotLiveHosts();
        for (int i = hosts.size() - 1; i >= 0; i--) {
            if (hosts.get(i).deliverCallbackUri(uri)) {
                return true;
            }
        }
        return false;
    }

    /** Notifies live hosts that the hosting Activity paused. */
    public static void onHostPauseIfActive() {
        for (NativeWebAuthHost host : snapshotLiveHosts()) {
            host.onHostPause();
        }
    }

    /** Notifies live hosts that the hosting Activity resumed. */
    public static void onHostResumeIfActive() {
        for (NativeWebAuthHost host : snapshotLiveHosts()) {
            host.onHostResume();
        }
    }

    /** Returns {@code true} when a browser or Custom Tabs handler can handle {@code https://}. */
    public boolean canAuthenticate() {
        synchronized (lock) {
            if (disposed) return false;
        }
        if (resolveCustomTabsPackage(appContext) != null) {
            return true;
        }
        final Intent probe = new Intent(Intent.ACTION_VIEW, Uri.parse("https://example.com"));
        probe.addCategory(Intent.CATEGORY_BROWSABLE);
        final PackageManager pm = appContext.getPackageManager();
        return pm != null && pm.resolveActivity(probe, PackageManager.MATCH_DEFAULT_ONLY) != null;
    }

    /**
     * Resolves an installed Custom Tabs browser package by intersecting packages that handle
     * browsable {@code https://} intents with packages advertising
     * {@link #ACTION_CUSTOM_TABS_SERVICE}, preferring the user's default browser.
     */
    @SuppressWarnings("deprecation")
    public static String resolveCustomTabsPackage(Context context) {
        final PackageManager pm = context.getPackageManager();
        if (pm == null) return null;

        final Intent viewIntent = new Intent(Intent.ACTION_VIEW, Uri.parse("https://example.com"));
        viewIntent.addCategory(Intent.CATEGORY_BROWSABLE);
        final List<ResolveInfo> browsers = pm.queryIntentActivities(viewIntent, 0);
        if (browsers == null || browsers.isEmpty()) {
            return null;
        }
        final Set<String> browserPackages = new HashSet<>(browsers.size());
        for (ResolveInfo info : browsers) {
            if (info != null && info.activityInfo != null && info.activityInfo.packageName != null) {
                browserPackages.add(info.activityInfo.packageName);
            }
        }
        if (browserPackages.isEmpty()) return null;

        final Intent serviceIntent = new Intent(ACTION_CUSTOM_TABS_SERVICE);
        final List<ResolveInfo> services = pm.queryIntentServices(serviceIntent, 0);
        if (services == null || services.isEmpty()) {
            return null;
        }

        final List<String> packages = new ArrayList<>(services.size());
        for (ResolveInfo info : services) {
            if (info != null && info.serviceInfo != null && info.serviceInfo.packageName != null) {
                final String pkg = info.serviceInfo.packageName;
                if (browserPackages.contains(pkg) && !packages.contains(pkg)) {
                    packages.add(pkg);
                }
            }
        }
        if (packages.isEmpty()) return null;

        final ResolveInfo defaultHandler =
                pm.resolveActivity(viewIntent, PackageManager.MATCH_DEFAULT_ONLY);
        if (defaultHandler != null && defaultHandler.activityInfo != null) {
            final String defPkg = defaultHandler.activityInfo.packageName;
            if (defPkg != null && packages.contains(defPkg)) {
                return defPkg;
            }
        }
        return packages.get(0);
    }

    /** Builds the pure Android SDK Custom Tabs {@link Intent} (with default browser fallback). */
    public Intent buildAuthIntent(String url, boolean ephemeralSession) {
        final Intent intent = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
        intent.addCategory(Intent.CATEGORY_BROWSABLE);

        final Bundle extras = new Bundle();
        extras.putBinder(EXTRA_CUSTOM_TABS_SESSION, null);
        intent.putExtras(extras);
        intent.putExtra(
                Intent.EXTRA_REFERRER,
                Uri.parse("android-app://" + appContext.getPackageName()));

        if (ephemeralSession) {
            intent.putExtra(EXTRA_ENABLE_EPHEMERAL_BROWSING, true);
            intent.addFlags(Intent.FLAG_ACTIVITY_NO_HISTORY);
        }

        final String customTabsPkg = resolveCustomTabsPackage(appContext);
        if (customTabsPkg != null) {
            intent.setPackage(customTabsPkg);
        }
        return intent;
    }

    /**
     * Launches a Custom Tabs / browser authentication flow.
     *
     * <p>Returns {@link #STATUS_OK} when accepted (invoking {@code callback} exactly once), or a
     * negative {@code STATUS_*} code on synchronous rejection (never invoking {@code callback}).
     * Enforces single active session ({@link #STATUS_INVALID_ARG} on concurrent call).
     */
    public int authenticate(
            Activity activity,
            String url,
            String callbackScheme,
            boolean ephemeralSession,
            AuthCallback callback) {
        if (callback == null
                || !WebAuthValidator.isValidAuthUrl(url)
                || !WebAuthValidator.isValidCallbackScheme(callbackScheme)) {
            return STATUS_INVALID_ARG;
        }

        final ActiveSession session = new ActiveSession(callbackScheme, callback);
        synchronized (lock) {
            if (disposed) return STATUS_CANCELLED;
            if (activeSession != null) {
                return STATUS_INVALID_ARG;
            }
            activeSession = session;
        }

        final Intent intent = buildAuthIntent(url, ephemeralSession);
        final Context launchCtx = activity != null ? activity : appContext;
        if (!(launchCtx instanceof Activity)) {
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        }

        try {
            launchCtx.startActivity(intent);
        } catch (ActivityNotFoundException e) {
            clearIfSame(session);
            return STATUS_UNSUPPORTED;
        } catch (SecurityException e) {
            clearIfSame(session);
            return STATUS_PERMISSION_DENIED;
        } catch (RuntimeException e) {
            clearIfSame(session);
            return STATUS_IO_ERROR;
        }

        synchronized (lock) {
            if (activeSession == session) {
                session.launched = true;
            }
        }
        return STATUS_OK;
    }

    /**
     * Delivers an incoming redirect callback URI (e.g. from {@code Activity.onNewIntent} or
     * {@code Activity.onCreate}).
     *
     * @return {@code true} if the URI matched and completed the active auth session.
     */
    public boolean deliverCallbackUri(Uri uri) {
        if (uri == null) return false;
        final String raw = uri.toString();
        final ActiveSession matched;
        synchronized (lock) {
            if (disposed || activeSession == null) return false;
            if (!WebAuthValidator.isValidCallbackUrl(raw, activeSession.expectedScheme)) {
                return false;
            }
            matched = activeSession;
            activeSession = null;
        }
        matched.callback.onResult(STATUS_OK, OUTCOME_COMPLETED, raw);
        return true;
    }

    /**
     * Called when the hosting Activity pauses (e.g. as Custom Tabs enters foreground).
     * Gates {@link #onHostResume()} so an {@code onResume} firing before the browser actually took
     * focus never prematurely cancels the session.
     */
    public void onHostPause() {
        synchronized (lock) {
            if (!disposed && activeSession != null && activeSession.launched) {
                activeSession.pausedAfterLaunch = true;
            }
        }
    }

    /**
     * Called when the hosting Activity resumes. Posts the cancel check to the main looper so an
     * {@code onNewIntent} redirect delivered in the same Activity resume turn completes the session
     * first; if no callback arrived, resolves the pending session as {@link #OUTCOME_CANCELLED}.
     */
    public void onHostResume() {
        final ActiveSession candidate;
        synchronized (lock) {
            if (disposed || activeSession == null
                    || !activeSession.launched
                    || !activeSession.pausedAfterLaunch) {
                return;
            }
            candidate = activeSession;
        }
        final Runnable checkCancel = () -> {
            final ActiveSession cancelled;
            synchronized (lock) {
                if (disposed || activeSession != candidate) return;
                cancelled = activeSession;
                activeSession = null;
            }
            cancelled.callback.onResult(STATUS_OK, OUTCOME_CANCELLED, null);
        };
        final Looper mainLooper = Looper.getMainLooper();
        if (mainLooper != null) {
            new Handler(mainLooper).post(checkCancel);
        } else {
            checkCancel.run();
        }
    }

    /** Cancels the currently active session, resolving it as {@link #OUTCOME_CANCELLED}. */
    public int cancelSession() {
        final ActiveSession cancelled;
        synchronized (lock) {
            cancelled = activeSession;
            activeSession = null;
        }
        if (cancelled != null) {
            cancelled.callback.onResult(STATUS_OK, OUTCOME_CANCELLED, null);
        }
        return STATUS_OK;
    }

    /** Returns {@code true} while an auth session is pending. */
    public boolean hasActiveSession() {
        synchronized (lock) {
            return activeSession != null;
        }
    }

    /** Disposes the host and clears any pending session. */
    public void dispose() {
        final ActiveSession pending;
        synchronized (lock) {
            disposed = true;
            pending = activeSession;
            activeSession = null;
        }
        synchronized (ACTIVE_HOSTS_LOCK) {
            final Iterator<WeakReference<NativeWebAuthHost>> it = ACTIVE_HOSTS.iterator();
            while (it.hasNext()) {
                final NativeWebAuthHost h = it.next().get();
                if (h == null || h == this) {
                    it.remove();
                }
            }
        }
        if (pending != null) {
            pending.callback.onResult(STATUS_OK, OUTCOME_CANCELLED, null);
        }
    }

    private void clearIfSame(ActiveSession session) {
        synchronized (lock) {
            if (activeSession == session) {
                activeSession = null;
            }
        }
    }
}
