package io.github.nativeview.linking;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;

import java.lang.ref.WeakReference;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Per-Activity Linking lifecycle shared by {@code hosts/android-shell} and
 * {@code packages/packs/standard-android}: stable surface id across recreation, unconsumed
 * deep-link replay across configuration changes / process death, and consumed deep-link exclusion
 * so one-time auth/magic-link URLs are never persisted in {@code savedInstanceState} or replayed.
 */
public final class ActivityLinking {
    static final String STATE_SURFACE_ID = "io.github.nativeview.linking.surface_id";
    static final String STATE_LATEST_URL = "io.github.nativeview.linking.latest_url";
    static final String STATE_LAUNCH_CONSUMED = "io.github.nativeview.linking.launch_consumed";
    static final String EXTRA_CONSUMED = "io.github.nativeview.linking.consumed";

    /** The native leaf calls; replaceable so lifecycle wiring is testable without the `.so`. */
    interface Backend {
        int acquire(Context context);
        void release(boolean changingConfigurations);
        int deliver(int surfaceId, String url, boolean launch);
        void discardSurface(int surfaceId);
    }

    static final Backend NATIVE = new Backend() {
        @Override public int acquire(Context context) { return NativeLinkingHost.acquire(context); }
        @Override public void release(boolean changingConfigurations) { LinkingNative.release(changingConfigurations); }
        @Override public int deliver(int surfaceId, String url, boolean launch) {
            return launch ? LinkingNative.deliverLaunch(surfaceId, url) : LinkingNative.deliver(surfaceId, url);
        }
        @Override public void discardSurface(int surfaceId) { LinkingNative.discardSurface(surfaceId); }
    };

    static volatile Backend backend = NATIVE;
    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private static final AtomicInteger NEXT_SURFACE_ID = new AtomicInteger(1);
    private static final ConcurrentHashMap<Integer, WeakReference<ActivityLinking>> INSTANCES =
            new ConcurrentHashMap<>();

    static {
        // Register the process-wide dispatcher once. Only INSTANCES tracks individual activities.
        LinkingNative.setConsumedListener(ActivityLinking::onUrlConsumed);
    }

    private final int surfaceId;
    private final boolean acquired;
    private final WeakReference<Activity> activityRef;
    private WeakReference<Intent> trackedIntentRef;
    private String latestUrl;
    private int pendingCount;
    private long generation;
    private boolean launchConsumed;

    private ActivityLinking(
            int surfaceId, boolean acquired, Activity activity, Intent intent,
            String latestUrl, boolean launchConsumed) {
        this.surfaceId = surfaceId;
        this.acquired = acquired;
        this.activityRef = activity != null ? new WeakReference<>(activity) : null;
        this.trackedIntentRef = intent != null ? new WeakReference<>(intent) : null;
        this.latestUrl = latestUrl;
        this.pendingCount = latestUrl != null ? 1 : 0;
        this.launchConsumed = launchConsumed;
    }

    /**
     * Call from {@code onCreate} before the runtime surface attaches. {@code launchIntent} is the
     * Activity's intent, or {@code null} when it is not an app deep link (e.g. a pairing intent).
     */
    public static ActivityLinking onCreate(Activity activity, Bundle savedInstanceState, Intent launchIntent) {
        final int restored = savedInstanceState != null ? savedInstanceState.getInt(STATE_SURFACE_ID, 0) : 0;
        final int surfaceId;
        if (restored > 0) {
            surfaceId = restored;
            NEXT_SURFACE_ID.accumulateAndGet(restored + 1, Math::max);
        } else {
            surfaceId = NEXT_SURFACE_ID.getAndIncrement();
        }
        final boolean consumed = (savedInstanceState != null
                && savedInstanceState.getBoolean(STATE_LAUNCH_CONSUMED, false))
                || (launchIntent != null && launchIntent.getBooleanExtra(EXTRA_CONSUMED, false));
        final String saved = savedInstanceState != null ? savedInstanceState.getString(STATE_LATEST_URL) : null;
        final String latest = saved != null ? saved : (consumed ? null : launchUrl(launchIntent));
        final Backend b = backend;
        boolean acquired;
        try {
            acquired = b.acquire(activity) >= 0;
        } catch (UnsatisfiedLinkError e) {
            acquired = false;
        }
        final ActivityLinking instance = new ActivityLinking(
                surfaceId, acquired, activity, launchIntent, latest, consumed);
        INSTANCES.put(surfaceId, new WeakReference<>(instance));
        if (acquired && latest != null) b.deliver(surfaceId, latest, true);
        return instance;
    }

    /** The Activity's runtime surface id (unique per instance, stable across recreation). */
    public int surfaceId() { return surfaceId; }

    /** The latest unconsumed deep link delivered to this Activity, or {@code null}. */
    public synchronized String latestUrl() { return latestUrl; }

    /** Returns {@code true} once the original launch deep link was consumed or superseded. */
    public synchronized boolean isLaunchConsumed() { return launchConsumed; }

    /** Queues an {@code onNewIntent} deep link for this Activity's surface, then wakes it. */
    public void onNewIntent(Intent intent) {
        final String url = intent != null ? intent.getDataString() : null;
        if (url == null) return;
        synchronized (this) {
            pendingCount = (latestUrl != null && matchesUrl(latestUrl, url)) ? pendingCount + 1 : 1;
            latestUrl = url;
            generation++;
            launchConsumed = true;
            trackedIntentRef = new WeakReference<>(intent);
        }
        if (acquired) backend.deliver(surfaceId, url, false);
    }

    /** Marks the current deep link consumed so it is omitted from {@code savedInstanceState} and never replayed. */
    public void markConsumed() { markConsumed(null); }

    /** Marks {@code url} (or the current link when {@code null}) consumed on this Activity. */
    public void markConsumed(String url) {
        final long expectedGen;
        synchronized (this) {
            if (url != null && latestUrl != null && !matchesUrl(latestUrl, url)) return;
            if (url != null && pendingCount > 1) {
                pendingCount--;
                return;
            }
            pendingCount = 0;
            latestUrl = null;
            launchConsumed = true;
            expectedGen = ++generation;
        }
        final Runnable tagIntents = () -> {
            final Intent tracked;
            final Activity act;
            synchronized (this) {
                if (generation != expectedGen) return;
                tracked = trackedIntentRef != null ? trackedIntentRef.get() : null;
                act = activityRef != null ? activityRef.get() : null;
            }
            markIntentConsumed(tracked, url);
            if (act != null) markIntentConsumed(act.getIntent(), url);
        };
        if (Looper.myLooper() == Looper.getMainLooper()) tagIntents.run();
        else MAIN.post(tagIntents);
    }

    /** Invoked by native/Kotlin hosts when {@code takePendingUrl} drains a deep link. */
    static void onUrlConsumed(int surfaceId, String url) {
        if (surfaceId > 0) {
            final WeakReference<ActivityLinking> ref = INSTANCES.get(surfaceId);
            final ActivityLinking inst = ref != null ? ref.get() : null;
            if (inst != null) inst.markConsumed(url);
            return;
        }
        for (WeakReference<ActivityLinking> ref : INSTANCES.values()) {
            final ActivityLinking inst = ref.get();
            if (inst != null) inst.markConsumed(url);
        }
    }

    /** Persists the surface id, launch-consumed marker, and only unconsumed deep links. */
    public synchronized void onSaveInstanceState(Bundle outState) {
        outState.putInt(STATE_SURFACE_ID, surfaceId);
        if (launchConsumed) outState.putBoolean(STATE_LAUNCH_CONSUMED, true);
        if (latestUrl != null) outState.putString(STATE_LATEST_URL, latestUrl);
        else outState.remove(STATE_LATEST_URL);
    }

    /** Call from {@code onDestroy} after the runtime surface closed. */
    public void onDestroy(boolean changingConfigurations) {
        final WeakReference<ActivityLinking> cur = INSTANCES.get(surfaceId);
        if (cur != null && cur.get() == this) INSTANCES.remove(surfaceId, cur);
        if (!acquired) return;
        final Backend b = backend;
        if (!changingConfigurations) b.discardSurface(surfaceId);
        b.release(changingConfigurations);
    }

    /** The launch intent's deep link, or {@code null} when consumed or relaunched from Recents. */
    static String launchUrl(Intent intent) {
        if (intent == null
                || (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0
                || intent.getBooleanExtra(EXTRA_CONSUMED, false)) {
            return null;
        }
        return intent.getDataString();
    }

    private static void markIntentConsumed(Intent intent, String url) {
        if (intent != null && (url == null || matchesUrl(intent.getDataString(), url))) {
            intent.putExtra(EXTRA_CONSUMED, true);
        }
    }

    private static boolean matchesUrl(String a, String b) {
        if (a == null || b == null) return false;
        if (a.equals(b)) return true;
        final String na = UrlValidator.validateContractUrl(a);
        return na != null && na.equals(UrlValidator.validateContractUrl(b));
    }
}
