package io.github.nativeview.splash;

import android.app.Activity;
import android.content.pm.ActivityInfo;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;

/** Declarative splash settings read from {@code AndroidManifest.xml} {@code <meta-data>}. */
public final class SplashConfig {
    public static final String META_HOLD = "nv.splash.hold";
    public static final String META_BACKGROUND = "nv.splash.background";
    public static final String META_DARK_BACKGROUND = "nv.splash.dark_background";
    public static final String META_IMAGE_WIDTH = "nv.splash.image_width";

    public final boolean hasSplash;
    public final boolean holdManual;
    public final String backgroundHex;
    public final String darkBackgroundHex;
    public final int imageWidthDp;

    public SplashConfig(
            boolean hasSplash,
            boolean holdManual,
            String backgroundHex,
            String darkBackgroundHex,
            int imageWidthDp) {
        this.hasSplash = hasSplash;
        this.holdManual = holdManual;
        this.backgroundHex = backgroundHex;
        this.darkBackgroundHex = darkBackgroundHex;
        this.imageWidthDp = SplashValidator.isValidImageWidthDp(imageWidthDp)
                ? imageWidthDp
                : SplashValidator.defaultImageWidthDp();
    }

    public static SplashConfig fromActivity(Activity activity) {
        if (activity == null) {
            return new SplashConfig(
                    false, false, null, null, SplashValidator.defaultImageWidthDp());
        }
        final Bundle appMeta = readApplicationMetaData(activity);
        final Bundle actMeta = readActivityMetaData(activity);

        final String hold = readMetaString(actMeta, appMeta, META_HOLD);
        final String bg = readMetaString(actMeta, appMeta, META_BACKGROUND);
        final String darkBg = readMetaString(actMeta, appMeta, META_DARK_BACKGROUND);
        final Integer widthObj = readMetaInt(actMeta, appMeta, META_IMAGE_WIDTH);

        final boolean hasSplash =
                hold != null || bg != null || darkBg != null || widthObj != null;
        final boolean holdManual = hold != null && "manual".equalsIgnoreCase(hold.trim());
        final int widthDp = widthObj != null && SplashValidator.isValidImageWidthDp(widthObj)
                ? widthObj
                : SplashValidator.defaultImageWidthDp();
        return new SplashConfig(hasSplash, holdManual, bg, darkBg, widthDp);
    }

    @SuppressWarnings("deprecation")
    private static Bundle readApplicationMetaData(Activity activity) {
        try {
            final PackageManager pm = activity.getPackageManager();
            if (pm == null) return null;
            final ApplicationInfo info = Build.VERSION.SDK_INT >= 33
                    ? pm.getApplicationInfo(
                            activity.getPackageName(),
                            PackageManager.ApplicationInfoFlags.of(PackageManager.GET_META_DATA))
                    : pm.getApplicationInfo(
                            activity.getPackageName(), PackageManager.GET_META_DATA);
            return info != null ? info.metaData : null;
        } catch (Throwable ignored) {
            return null;
        }
    }

    @SuppressWarnings("deprecation")
    private static Bundle readActivityMetaData(Activity activity) {
        try {
            final PackageManager pm = activity.getPackageManager();
            if (pm == null || activity.getComponentName() == null) return null;
            final ActivityInfo info = Build.VERSION.SDK_INT >= 33
                    ? pm.getActivityInfo(
                            activity.getComponentName(),
                            PackageManager.ComponentInfoFlags.of(PackageManager.GET_META_DATA))
                    : pm.getActivityInfo(
                            activity.getComponentName(), PackageManager.GET_META_DATA);
            return info != null ? info.metaData : null;
        } catch (Throwable ignored) {
            return null;
        }
    }

    private static String readMetaString(Bundle primary, Bundle fallback, String key) {
        final String v = readBundleString(primary, key);
        return v != null ? v : readBundleString(fallback, key);
    }

    @SuppressWarnings("deprecation")
    private static String readBundleString(Bundle bundle, String key) {
        if (bundle == null || !bundle.containsKey(key)) return null;
        final Object raw = bundle.get(key);
        if (raw == null) return null;
        final String s = String.valueOf(raw).trim();
        return s.isEmpty() ? null : s;
    }

    private static Integer readMetaInt(Bundle primary, Bundle fallback, String key) {
        final String raw = readMetaString(primary, fallback, key);
        if (raw == null) return null;
        try {
            return Integer.parseInt(raw);
        } catch (NumberFormatException ignored) {
            return null;
        }
    }
}
