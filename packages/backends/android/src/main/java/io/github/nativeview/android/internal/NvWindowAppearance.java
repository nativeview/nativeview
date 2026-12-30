package io.github.nativeview.android.internal;

import android.content.ContentResolver;
import android.content.Context;
import android.content.res.Configuration;
import android.database.ContentObserver;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import android.view.accessibility.AccessibilityManager;

import io.github.nativeview.host.WindowEvents;

/** Observes the embedding window independently of the appearance declared by the rendered scene. */
public final class NvWindowAppearance {
    // Readable in Settings.Secure, but the SDK does not expose a named key.
    private static final String HIGH_TEXT_CONTRAST = "high_text_contrast_enabled";
    private final WindowEvents.AppearancePublisher publisher;
    private final Runnable render;
    private Runnable unsubscribe;
    private Object attachment;

    public NvWindowAppearance(WindowEvents.Sink sink, Runnable render) {
        this.publisher = new WindowEvents.AppearancePublisher(sink);
        this.render = render;
    }

    public static boolean isDark(Configuration config) {
        return config != null && (config.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    /** Also valid before window attachment, so an app started off screen receives both traits on tick zero. */
    public boolean sync(Context context, Configuration config) {
        return publisher.sync(isDark(config), highContrast(context));
    }

    public void sourceStarted() { publisher.sourceStarted(); }
    public void replay() { publisher.replay(); }

    public void onNightModeChanged(boolean dark) {
        if (attachment != null && publisher.colorScheme(dark)) render.run();
    }

    public boolean attach(Context context, Configuration config) {
        if (attachment == null) {
            Object token = new Object();
            attachment = token;
            try {
                unsubscribe = observe(context, () -> {
                    // A change can already be in the main queue when the old window detaches.
                    if (attachment == token && publisher.contrast(highContrast(context))) render.run();
                });
            } catch (SecurityException unavailable) {
                // A restricted settings provider can deny observation independently of reads.
            }
        }
        return sync(context, config);
    }

    public void detach() {
        attachment = null;
        publisher.reset();
        if (unsubscribe != null) {
            unsubscribe.run();
            unsubscribe = null;
        }
    }

    private static boolean highContrast(Context context) {
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) {
                AccessibilityManager manager = context.getSystemService(AccessibilityManager.class);
                if (manager != null) return manager.isHighContrastTextEnabled();
            }
            return Settings.Secure.getInt(context.getContentResolver(), HIGH_TEXT_CONTRAST, 0) != 0;
        } catch (SecurityException unavailable) {
            return false;
        }
    }

    private static Runnable observe(Context context, Runnable changed) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) {
            AccessibilityManager manager = context.getSystemService(AccessibilityManager.class);
            if (manager != null) return Api36.observe(context, manager, changed);
        }
        ContentResolver resolver = context.getContentResolver();
        ContentObserver observer = new ContentObserver(new Handler(Looper.getMainLooper())) {
            @Override public void onChange(boolean selfChange) { changed.run(); }
        };
        resolver.registerContentObserver(Settings.Secure.getUriFor(HIGH_TEXT_CONTRAST), false, observer);
        return () -> resolver.unregisterContentObserver(observer);
    }

    /** Keep the listener type out of classes loaded on pre-36 devices. */
    private static final class Api36 {
        static Runnable observe(Context context, AccessibilityManager manager, Runnable changed) {
            AccessibilityManager.HighContrastTextStateChangeListener listener = enabled -> changed.run();
            manager.addHighContrastTextStateChangeListener(context.getMainExecutor(), listener);
            return () -> manager.removeHighContrastTextStateChangeListener(listener);
        }
    }
}
