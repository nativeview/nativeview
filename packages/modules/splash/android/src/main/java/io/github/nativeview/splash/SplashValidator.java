package io.github.nativeview.splash;

import io.github.nativeview.splash.generated.NvSplashExitKindPolicy;
import io.github.nativeview.splash.generated.NvSplashPolicy;

/**
 * Pure-Java splash exit, metrics, and icon-width validator matching {@code nativeview_splash::contract}
 * and {@link NvSplashPolicy}. Zero AndroidX dependencies.
 */
public final class SplashValidator {
    private SplashValidator() {}

    public static int defaultImageWidthDp() {
        return NvSplashPolicy.DEFAULT_IMAGE_WIDTH_DP;
    }

    public static int defaultExitDurationMs() {
        return NvSplashPolicy.DEFAULT_EXIT_DURATION_MS;
    }

    public static int defaultExitScaleX1000() {
        return NvSplashPolicy.DEFAULT_EXIT_SCALE_X1000;
    }

    public static boolean isValidImageWidthDp(int widthDp) {
        return widthDp >= NvSplashPolicy.MIN_IMAGE_WIDTH_DP
                && widthDp <= NvSplashPolicy.MAX_IMAGE_WIDTH_DP;
    }

    public static boolean isValidExit(int kindRaw, int durationMs, int scaleX1000) {
        if (durationMs < 0 || durationMs > NvSplashPolicy.MAX_EXIT_DURATION_MS) {
            return false;
        }
        if (kindRaw == NvSplashExitKindPolicy.EXIT_KIND_INSTANT) {
            return durationMs == 0;
        }
        if (kindRaw == NvSplashExitKindPolicy.EXIT_KIND_FADE) {
            return true;
        }
        if (kindRaw == NvSplashExitKindPolicy.EXIT_KIND_SCALE_FADE) {
            return scaleX1000 >= NvSplashPolicy.MIN_EXIT_SCALE_X1000
                    && scaleX1000 <= NvSplashPolicy.MAX_EXIT_SCALE_X1000;
        }
        return false;
    }

    public static boolean isValidMetrics(
            float iconX,
            float iconY,
            float iconWidth,
            float iconHeight,
            float viewportWidth,
            float viewportHeight) {
        if (!Float.isFinite(iconX)
                || !Float.isFinite(iconY)
                || !Float.isFinite(iconWidth)
                || !Float.isFinite(iconHeight)
                || !Float.isFinite(viewportWidth)
                || !Float.isFinite(viewportHeight)) {
            return false;
        }
        return iconWidth >= 0f && iconHeight >= 0f && viewportWidth >= 0f && viewportHeight >= 0f;
    }
}
