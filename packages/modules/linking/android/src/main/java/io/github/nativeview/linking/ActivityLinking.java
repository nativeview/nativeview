package io.github.nativeview.linking;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.os.Bundle;

import java.util.concurrent.atomic.AtomicInteger;

/**
 * The per-Activity Linking lifecycle shared by {@code hosts/android-shell} and
 * {@code packages/packs/standard-android}. Each host Activity forwards four callbacks here:
 *
 * <ul>
 *   <li><b>Surface identity:</b> every Activity instance gets a unique {@link #surfaceId()} for its
 *       runtime surface. It is kept across configuration-change recreation and process-death
 *       restore (saved state), so deep links targeted at it keep reaching it.
 *   <li><b>Launch replay:</b> every creation starts a fresh runtime (no host restores app state),
 *       so the Activity's deep link is replayed into it, targeted at its surface. That link is the
 *       latest one delivered to this Activity: persisted across process death, where the system
 *       restores only the original launch intent. A Recents relaunch of a stale original intent
 *       ({@code FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY}) with no saved state replays nothing. The
 *       replay is idempotent while undrained, so a recreation never duplicates it.
 *   <li><b>Teardown:</b> the queue survives configuration changes; a finished Activity's targeted,
 *       undrained links are discarded.
 * </ul>
 */
public final class ActivityLinking {
    static final String STATE_SURFACE_ID = "io.github.nativeview.linking.surface_id";
    static final String STATE_LATEST_URL = "io.github.nativeview.linking.latest_url";

    /** The native leaf calls; replaceable so lifecycle wiring is testable without the `.so`. */
    interface Backend {
        int acquire(Context context);

        void release(boolean changingConfigurations);

        int deliver(int surfaceId, String url, boolean launch);

        void discardSurface(int surfaceId);
    }

    static final Backend NATIVE = new Backend() {
        @Override
        public int acquire(Context context) {
            return NativeLinkingHost.acquire(context);
        }

        @Override
        public void release(boolean changingConfigurations) {
            LinkingNative.release(changingConfigurations);
        }

        @Override
        public int deliver(int surfaceId, String url, boolean launch) {
            return launch ? LinkingNative.deliverLaunch(surfaceId, url) : LinkingNative.deliver(surfaceId, url);
        }

        @Override
        public void discardSurface(int surfaceId) {
            LinkingNative.discardSurface(surfaceId);
        }
    };

    static volatile Backend backend = NATIVE;

    private static final AtomicInteger NEXT_SURFACE_ID = new AtomicInteger(1);

    private final int surfaceId;
    private final boolean acquired;
    private String latestUrl;

    private ActivityLinking(int surfaceId, boolean acquired, String latestUrl) {
        this.surfaceId = surfaceId;
        this.acquired = acquired;
        this.latestUrl = latestUrl;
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
        final String saved = savedInstanceState != null ? savedInstanceState.getString(STATE_LATEST_URL) : null;
        final String latest = saved != null ? saved : launchUrl(launchIntent);
        final Backend b = backend;
        final boolean acquired;
        try {
            acquired = b.acquire(activity) >= 0;
        } catch (UnsatisfiedLinkError e) {
            // Unit/Robolectric environments without native `libnv_android_shell.so` stay runnable.
            return new ActivityLinking(surfaceId, false, latest);
        }
        if (acquired && latest != null) b.deliver(surfaceId, latest, true);
        return new ActivityLinking(surfaceId, acquired, latest);
    }

    /** The Activity's runtime surface id (unique per instance, stable across recreation). */
    public int surfaceId() {
        return surfaceId;
    }

    /** The latest deep link delivered to this Activity (persisted across recreation), or {@code null}. */
    public String latestUrl() {
        return latestUrl;
    }

    /** Queues an {@code onNewIntent} deep link for this Activity's surface, then wakes it. */
    public void onNewIntent(Intent intent) {
        final String url = intent != null ? intent.getDataString() : null;
        if (url == null) return;
        latestUrl = url;
        if (acquired) backend.deliver(surfaceId, url, false);
    }

    /** Persists the surface id and the latest delivered link. */
    public void onSaveInstanceState(Bundle outState) {
        outState.putInt(STATE_SURFACE_ID, surfaceId);
        if (latestUrl != null) outState.putString(STATE_LATEST_URL, latestUrl);
    }

    /** Call from {@code onDestroy} after the runtime surface closed. */
    public void onDestroy(boolean changingConfigurations) {
        if (!acquired) return;
        final Backend b = backend;
        if (!changingConfigurations) b.discardSurface(surfaceId);
        b.release(changingConfigurations);
    }

    /** The launch intent's deep link, or {@code null} for a Recents relaunch of a stale intent. */
    static String launchUrl(Intent intent) {
        if (intent == null || (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) return null;
        return intent.getDataString();
    }
}
