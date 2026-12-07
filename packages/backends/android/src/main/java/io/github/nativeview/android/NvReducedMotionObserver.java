package io.github.nativeview.android;

import android.content.ContentResolver;
import android.content.Context;
import android.database.ContentObserver;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;

/** Observes {@code Settings.Global.ANIMATOR_DURATION_SCALE} for live {@code prefers-reduced-motion} updates. */
public final class NvReducedMotionObserver {
    @FunctionalInterface
    public interface Listener {
        void onReducedMotionChanged(boolean reduced);
    }

    private final ContentResolver resolver;
    private final Listener listener;
    private final ContentObserver observer;
    private boolean registered;

    public NvReducedMotionObserver(Context context, Handler handler, Listener listener) {
        this.resolver = context != null ? context.getContentResolver() : null;
        this.listener = listener;
        this.observer = new ContentObserver(handler != null ? handler : new Handler(Looper.getMainLooper())) {
            @Override
            public void onChange(boolean selfChange) {
                sync();
            }

            @Override
            public void onChange(boolean selfChange, Uri uri) {
                sync();
            }
        };
    }

    public static boolean isReduced(ContentResolver resolver) {
        return resolver != null
                && Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f;
    }

    public void sync() {
        if (resolver != null && listener != null) {
            listener.onReducedMotionChanged(isReduced(resolver));
        }
    }

    public void register() {
        if (resolver == null) return;
        if (!registered) {
            final Uri uri = Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE);
            if (uri != null) {
                resolver.registerContentObserver(uri, false, observer);
                registered = true;
            }
        }
        sync();
    }

    public void unregister() {
        if (!registered || resolver == null) return;
        registered = false;
        resolver.unregisterContentObserver(observer);
    }
}
