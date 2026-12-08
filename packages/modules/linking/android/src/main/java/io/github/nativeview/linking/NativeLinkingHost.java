package io.github.nativeview.linking;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;

import io.github.nativeview.host.WireCodec;

/**
 * Binds {@link LinkingNative} (the C++ contract queue + host ops) to {@code Intent.ACTION_VIEW} /
 * {@code PackageManager}. Hosts drive it per Activity through {@link ActivityLinking}.
 */
public final class NativeLinkingHost {
    private NativeLinkingHost() {}

    /** Registers the Linking host ops for this process (refcounted; pair with {@link LinkingNative#release}). */
    public static int acquire(Context context) {
        final Context app = context.getApplicationContext();
        return LinkingNative.acquire(createIntentOpener(app != null ? app : context));
    }

    /** Creates an {@code Intent.ACTION_VIEW} / {@code PackageManager} {@link LinkingNative.Opener}. */
    public static LinkingNative.Opener createIntentOpener(Context context) {
        return new IntentOpener(context);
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
