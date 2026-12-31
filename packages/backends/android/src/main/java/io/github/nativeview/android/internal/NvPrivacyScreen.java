package io.github.nativeview.android.internal;

import android.app.Activity;
import android.content.ComponentName;
import android.content.pm.ActivityInfo;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.Window;
import android.view.WindowManager;

import java.util.Locale;

/**
 * Shared Activity/Application manifest metadata reader and {@link WindowManager.LayoutParams#FLAG_SECURE}
 * privacy-screen helper with UI-thread marshalling and {@code savedInstanceState} persistence.
 */
public final class NvPrivacyScreen {
    /** Manifest metadata key emitted by CLI ({@code ANDROID_META_PRIVACY_SCREEN}). */
    public static final String META_PRIVACY_SCREEN = "io.github.nativeview.PRIVACY_SCREEN";
    /** Saved-state key preserving programmatic {@link #setPrivacyScreenEnabled} overrides across recreation. */
    public static final String STATE_PRIVACY_OVERRIDE = "io.github.nativeview.privacy_screen_override";

    private static final Handler MAIN = new Handler(Looper.getMainLooper());

    private NvPrivacyScreen() {}

    /**
     * Reads {@code key} from {@code activity}'s manifest metadata first, then application metadata,
     * returning the raw boxed {@link Bundle} value without triggering {@code BaseBundle} cast warnings.
     */
    @SuppressWarnings("deprecation")
    static Object readMetaValue(Activity activity, String key) {
        if (activity == null || key == null) return null;
        final PackageManager pm = activity.getPackageManager();
        if (pm == null) return null;
        try {
            if (activity.getComponentName() != null) {
                final ActivityInfo info = getActivityInfoCompat(pm, activity.getComponentName());
                if (info != null && info.metaData != null && info.metaData.containsKey(key)) {
                    return info.metaData.get(key);
                }
            }
        } catch (Throwable ignored) {
            // Fall through to application-level metadata.
        }
        try {
            final ApplicationInfo appInfo = Build.VERSION.SDK_INT >= 33
                    ? pm.getApplicationInfo(activity.getPackageName(),
                            PackageManager.ApplicationInfoFlags.of(PackageManager.GET_META_DATA))
                    : pm.getApplicationInfo(activity.getPackageName(), PackageManager.GET_META_DATA);
            if (appInfo != null && appInfo.metaData != null && appInfo.metaData.containsKey(key)) {
                return appInfo.metaData.get(key);
            }
        } catch (Throwable ignored) {
            // Robolectric / synthetic Contexts without PackageManager metadata default cleanly.
        }
        return null;
    }

    @SuppressWarnings("deprecation")
    private static ActivityInfo getActivityInfoCompat(
            PackageManager pm, ComponentName component) throws PackageManager.NameNotFoundException {
        if (Build.VERSION.SDK_INT >= 33) {
            try {
                return pm.getActivityInfo(
                        component, PackageManager.ComponentInfoFlags.of(PackageManager.GET_META_DATA));
            } catch (PackageManager.NameNotFoundException e) {
                throw e;
            } catch (Throwable ignored) {
                // Robolectric 4.14 shadows only the (ComponentName, int) overload on SDK 33+.
            }
        }
        return pm.getActivityInfo(component, PackageManager.GET_META_DATA);
    }

    /** Manifest metadata value disabling privacy protection. */
    public static final int MODE_OFF = 0;
    /** Full {@link WindowManager.LayoutParams#FLAG_SECURE} protection (recents + capture block). */
    public static final int MODE_SECURE = 1;
    /** App-switcher privacy via {@code Activity.setRecentsScreenshotEnabled(false)} on API 33+, falling back to {@code FLAG_SECURE} on API < 33. */
    public static final int MODE_RECENTS = 2;

    /** Reads the parsed privacy-screen mode from {@code activity}'s metadata (then application metadata). */
    public static int readActivityMode(Activity activity) {
        final Object raw = readMetaValue(activity, META_PRIVACY_SCREEN);
        if (raw instanceof Boolean) return ((Boolean) raw) ? MODE_SECURE : MODE_OFF;
        if (raw instanceof Number) return ((Number) raw).intValue() != 0 ? MODE_SECURE : MODE_OFF;
        if (raw instanceof String) {
            final String s = ((String) raw).trim().toLowerCase(Locale.ROOT);
            if ("recents".equals(s)) return MODE_RECENTS;
            if ("true".equals(s) || "1".equals(s) || "yes".equals(s) || "secure".equals(s)) {
                return MODE_SECURE;
            }
        }
        return MODE_OFF;
    }

    /** Reads {@link #META_PRIVACY_SCREEN} from {@code activity}'s metadata (then application metadata). */
    public static boolean readActivityEnabled(Activity activity) {
        return readActivityMode(activity) != MODE_OFF;
    }

    /** Enables or disables {@link WindowManager.LayoutParams#FLAG_SECURE} on {@code window} (marshalled to UI thread). */
    public static void setPrivacyScreenEnabled(Window window, boolean enabled) {
        if (window == null) return;
        final Runnable apply = () -> {
            if (enabled) window.addFlags(WindowManager.LayoutParams.FLAG_SECURE);
            else window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE);
        };
        if (Looper.myLooper() == Looper.getMainLooper()) apply.run();
        else MAIN.post(apply);
    }

    /** Enables or disables {@link WindowManager.LayoutParams#FLAG_SECURE} on {@code activity}'s window. */
    public static void setPrivacyScreenEnabled(Activity activity, boolean enabled) {
        if (activity != null) setPrivacyScreenEnabled(activity.getWindow(), enabled);
    }

    /** Disables or enables Android 13+ (API 33+) recents task snapshots on {@code activity}; falls back to {@code FLAG_SECURE} on API < 33. */
    public static void setRecentsPrivacyEnabled(Activity activity, boolean enabled) {
        if (activity == null) return;
        final Runnable apply = () -> {
            if (Build.VERSION.SDK_INT >= 33) {
                activity.setRecentsScreenshotEnabled(!enabled);
            } else {
                setPrivacyScreenEnabled(activity.getWindow(), enabled);
            }
        };
        if (Looper.myLooper() == Looper.getMainLooper()) apply.run();
        else MAIN.post(apply);
    }

    /** Returns {@code true} when {@link WindowManager.LayoutParams#FLAG_SECURE} is set on {@code window}. */
    public static boolean isPrivacyScreenEnabled(Window window) {
        return window != null && window.getAttributes() != null
                && (window.getAttributes().flags & WindowManager.LayoutParams.FLAG_SECURE) != 0;
    }

    /** Returns {@code true} when {@link WindowManager.LayoutParams#FLAG_SECURE} is set on {@code activity}. */
    public static boolean isPrivacyScreenEnabled(Activity activity) {
        return activity != null && isPrivacyScreenEnabled(activity.getWindow());
    }

    /** Reads {@link #META_PRIVACY_SCREEN} and applies {@code FLAG_SECURE} or API 33+ recents privacy when enabled. */
    public static boolean applyFromActivity(Activity activity) {
        final int mode = readActivityMode(activity);
        if (activity == null || mode == MODE_OFF) return false;
        if (mode == MODE_RECENTS) {
            setRecentsPrivacyEnabled(activity, true);
            return true;
        }
        setPrivacyScreenEnabled(activity.getWindow(), true);
        return true;
    }

    /** Restores a saved programmatic privacy-screen override from {@code savedInstanceState}, if present. */
    public static Boolean restoreFromSavedState(Activity activity, Bundle savedInstanceState) {
        if (savedInstanceState == null || !savedInstanceState.containsKey(STATE_PRIVACY_OVERRIDE)) return null;
        final boolean enabled = savedInstanceState.getBoolean(STATE_PRIVACY_OVERRIDE);
        setPrivacyScreenEnabled(activity, enabled);
        return enabled;
    }

    /** Persists a programmatic privacy-screen override into {@code outState} when non-null. */
    public static void saveToInstanceState(Bundle outState, Boolean override) {
        if (outState != null && override != null) outState.putBoolean(STATE_PRIVACY_OVERRIDE, override);
    }
}
