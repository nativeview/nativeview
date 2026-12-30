package io.github.nativeview.android.internal;

import android.app.UiModeManager;
import android.content.ContentResolver;
import android.content.Context;
import android.content.res.Configuration;
import android.database.ContentObserver;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import android.view.accessibility.AccessibilityManager;

import io.github.nativeview.host.AndroidContrast;
import io.github.nativeview.host.WindowEvents;

import java.util.ArrayList;

/** Observes the embedding window independently of the appearance declared by the rendered scene. */
public final class NvWindowAppearance {
    private final WindowEvents.AppearancePublisher publisher;
    private final Runnable render;
    private Runnable unsubscribe;
    private Contrast contrast;
    private final ArrayList<Attachment> windows = new ArrayList<>();
    private Attachment active;

    public NvWindowAppearance(WindowEvents.Sink sink, Runnable render) {
        this.publisher = new WindowEvents.AppearancePublisher(sink);
        this.render = render;
    }

    public static boolean isDark(Configuration config) {
        return config != null && (config.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    /** Also valid before window attachment, so an app started off screen receives both traits on tick zero. */
    public boolean sync(Context context, Configuration config) {
        return publisher.sync(isDark(config), contrast(context.getApplicationContext()).isHigh());
    }

    // Only the night-mode bit comes from the window. Settings and observers outlive Activities.
    private Contrast contrast(Context context) {
        if (contrast == null || contrast.context != context) contrast = new Contrast(context);
        return contrast;
    }

    /** The most recently mounted window supplies traits until it leaves, including a reversed crossfade. */
    public final class Attachment implements AutoCloseable {
        private final Context context;
        private boolean dark;

        private Attachment(Context context, Configuration config) {
            this.context = context.getApplicationContext();
            dark = isDark(config);
        }

        public void onNightModeChanged(boolean dark) {
            this.dark = dark;
            if (active == this && publisher.colorScheme(dark)) render.run();
        }

        @Override public void close() {
            if (windows.remove(this) && active == this) activateLastWindow();
        }
    }

    public Attachment attach(Context context, Configuration config) {
        Attachment window = new Attachment(context, config);
        windows.add(window);
        activateLastWindow();
        return window;
    }

    /** The owning surface or controller is closing. Individual compositions close only their own handle. */
    public void detach() {
        windows.clear();
        activateLastWindow();
    }

    private void activateLastWindow() {
        active = null;
        if (unsubscribe != null) {
            unsubscribe.run();
            unsubscribe = null;
        }
        if (windows.isEmpty()) {
            contrast = null;
            return;
        }
        Attachment window = windows.get(windows.size() - 1);
        active = window;
        Contrast source = contrast(window.context);
        unsubscribe = source.observe(() -> {
            if (active == window && publisher.contrast(source.isHigh())) render.run();
        });
        if (publisher.sync(window.dark, source.isHigh())) render.run();
    }

    private static final class Contrast extends AndroidContrast {
        final Context context;

        Contrast(Context context) { this.context = context; }

        @Override protected boolean highContrastText() {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) {
                AccessibilityManager manager = context.getSystemService(AccessibilityManager.class);
                if (manager != null) return manager.isHighContrastTextEnabled();
            }
            return Settings.Secure.getInt(context.getContentResolver(), HIGH_TEXT_CONTRAST, 0) != 0;
        }

        @Override protected float colorContrast() {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) return 0f;
            UiModeManager manager = context.getSystemService(UiModeManager.class);
            return manager == null ? 0f : manager.getContrast();
        }

        @Override protected Runnable observeText(Runnable changed) {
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

        @Override protected Runnable observeColor(Runnable changed) {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) return null;
            UiModeManager manager = context.getSystemService(UiModeManager.class);
            return manager == null ? null : Api34.observe(context, manager, changed);
        }
    }

    private static final class Api34 {
        static Runnable observe(Context context, UiModeManager manager, Runnable changed) {
            UiModeManager.ContrastChangeListener listener = value -> changed.run();
            manager.addContrastChangeListener(context.getMainExecutor(), listener);
            return () -> manager.removeContrastChangeListener(listener);
        }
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
