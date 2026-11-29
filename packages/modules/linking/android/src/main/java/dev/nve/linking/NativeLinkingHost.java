package dev.nve.linking;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;

import dev.nve.host.WireCodec;

/**
 * The one Android Linking leaf, shared by {@code hosts/android-shell} and {@code hosts/compose-kit}:
 * binds {@link LinkingNative} (the C++ contract queue + host ops) to {@code Intent.ACTION_VIEW} /
 * {@code PackageManager}, and owns the launch-intent replay policy.
 */
public final class NativeLinkingHost {
    private NativeLinkingHost() {}

    /** Registers the Linking host ops for this process (refcounted; pair with {@link LinkingNative#release}). */
    public static int acquire(Context context) {
        final Context app = context.getApplicationContext();
        return LinkingNative.acquire(new IntentOpener(app != null ? app : context));
    }

    /** Queues an incoming deep link from {@code onNewIntent}, then wakes the runtime. */
    public static int deliverIntent(Intent intent) {
        final String url = intent != null ? intent.getDataString() : null;
        return url == null ? WireCodec.ModStatus.OK.code : LinkingNative.deliver(url);
    }

    /** Replays the Activity's launch deep link into its freshly started runtime (see {@link #launchUrl}). */
    public static int deliverLaunchIntent(Intent intent) {
        final String url = launchUrl(intent);
        return url == null ? WireCodec.ModStatus.OK.code : LinkingNative.deliverLaunch(url);
    }

    /**
     * The launch deep link to replay into a freshly created Activity's runtime, or {@code null}.
     *
     * <p>Every Activity creation (first launch, configuration change, process-death restore)
     * starts a fresh runtime because no host restores app state, so its launch deep link is
     * replayed. The only exception is a Recents relaunch ({@code FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY}),
     * whose intent is the stale original. The replay is idempotent while still undrained.
     */
    public static String launchUrl(Intent intent) {
        if (intent == null || (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) return null;
        return intent.getDataString();
    }

    /** {@code Intent.ACTION_VIEW} opener over an application (or Activity) {@link Context}. */
    static final class IntentOpener implements LinkingNative.Opener {
        private final Context context;

        IntentOpener(Context context) {
            this.context = context;
        }

        private Intent viewIntent(String url) {
            final Intent intent = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
            intent.addCategory(Intent.CATEGORY_BROWSABLE);
            if (!(context instanceof Activity)) intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            return intent;
        }

        @Override
        public int open(String url) {
            try {
                context.startActivity(viewIntent(url));
                return WireCodec.ModStatus.OK.code;
            } catch (ActivityNotFoundException e) {
                return WireCodec.ModStatus.UNSUPPORTED.code;
            } catch (SecurityException e) {
                return WireCodec.ModStatus.PERMISSION_DENIED.code;
            }
        }

        @Override
        @SuppressWarnings("deprecation")
        public int canOpen(String url) {
            final PackageManager pm = context.getPackageManager();
            if (pm == null) return 0;
            final Intent intent = viewIntent(url);
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                return pm.resolveActivity(intent, PackageManager.ResolveInfoFlags.of(PackageManager.MATCH_DEFAULT_ONLY)) != null ? 1 : 0;
            }
            return pm.resolveActivity(intent, PackageManager.MATCH_DEFAULT_ONLY) != null ? 1 : 0;
        }
    }
}
