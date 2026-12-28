package io.github.nativeview.android.internal;

import android.app.Activity;
import android.content.pm.ActivityInfo;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.ViewParent;
import android.view.Window;
import android.view.WindowManager;

import io.github.nativeview.host.generated.NvAbi;

import java.util.Locale;

/**
 * Single-sourced Android {@code KeyboardMode} ({@code Auto}, {@code Overlay}, {@code Resize})
 * routing and focused-field reveal helper matching {@code nativeview_abi::keyboard} and
 * {@code nativeview_abi::reveal::reveal_delta}.
 */
public final class NvKeyboardReveal {
    /** Single-sourced from {@link NvAbi#KEYBOARD_MODE_AUTO}. */
    public static final int MODE_AUTO = NvAbi.KEYBOARD_MODE_AUTO;
    /** Single-sourced from {@link NvAbi#KEYBOARD_MODE_OVERLAY}. */
    public static final int MODE_OVERLAY = NvAbi.KEYBOARD_MODE_OVERLAY;
    /** Single-sourced from {@link NvAbi#KEYBOARD_MODE_RESIZE}. */
    public static final int MODE_RESIZE = NvAbi.KEYBOARD_MODE_RESIZE;
    /** Manifest metadata key emitted by CLI ({@code ANDROID_META_KEYBOARD_MODE}). */
    public static final String META_KEYBOARD_MODE = "nv.keyboard_mode";
    /** Single-sourced from {@link NvAbi#KEYBOARD_REVEAL_MARGIN_PX}. */
    public static final float REVEAL_MARGIN_DP = (float) NvAbi.KEYBOARD_REVEAL_MARGIN_PX;

    private NvKeyboardReveal() {}

    /** Parses a manifest/config {@code keyboard_mode} string (case-insensitive), defaulting to {@link #MODE_AUTO}. */
    public static int parseMode(String raw) {
        if (raw == null) return MODE_AUTO;
        final String trimmed = raw.trim().toLowerCase(Locale.ROOT);
        if ("overlay".equals(trimmed)) return MODE_OVERLAY;
        if ("resize".equals(trimmed)) return MODE_RESIZE;
        return MODE_AUTO;
    }

    /** Reads {@link #META_KEYBOARD_MODE} from {@code activity}'s manifest metadata (or application metadata). */
    @SuppressWarnings("deprecation")
    public static int readActivityMode(Activity activity) {
        if (activity == null) return MODE_AUTO;
        final PackageManager pm = activity.getPackageManager();
        if (pm == null) return MODE_AUTO;
        try {
            if (activity.getComponentName() != null) {
                final ActivityInfo info = Build.VERSION.SDK_INT >= 33
                        ? pm.getActivityInfo(activity.getComponentName(),
                                PackageManager.ComponentInfoFlags.of(PackageManager.GET_META_DATA))
                        : pm.getActivityInfo(activity.getComponentName(), PackageManager.GET_META_DATA);
                final String actVal = readMetaString(info != null ? info.metaData : null);
                if (actVal != null) return parseMode(actVal);
            }
        } catch (Throwable ignored) {
            // Fall through to application-level metadata.
        }
        try {
            final ApplicationInfo appInfo = Build.VERSION.SDK_INT >= 33
                    ? pm.getApplicationInfo(activity.getPackageName(),
                            PackageManager.ApplicationInfoFlags.of(PackageManager.GET_META_DATA))
                    : pm.getApplicationInfo(activity.getPackageName(), PackageManager.GET_META_DATA);
            final String appVal = readMetaString(appInfo != null ? appInfo.metaData : null);
            if (appVal != null) return parseMode(appVal);
        } catch (Throwable ignored) {
            // Robolectric / synthetic Contexts without PackageManager metadata default cleanly to Auto.
        }
        return MODE_AUTO;
    }

    private static String readMetaString(Bundle meta) {
        if (meta == null || !meta.containsKey(META_KEYBOARD_MODE)) return null;
        final String str = meta.getString(META_KEYBOARD_MODE);
        if (str != null) return str;
        final int num = meta.getInt(META_KEYBOARD_MODE, -1);
        if (num == MODE_OVERLAY) return "overlay";
        if (num == MODE_RESIZE) return "resize";
        if (num == MODE_AUTO) return "auto";
        return null;
    }

    /**
     * Resolves {@code WindowManager.LayoutParams.softInputMode} for {@code mode} and {@code sdkInt}:
     * {@code Resize} uses {@code adjustResize}; {@code Overlay} uses {@code adjustNothing};
     * {@code Auto} uses {@code adjustNothing} on API 30+ (where {@code WindowInsetsAnimation}
     * reports exact IME geometry) and {@code adjustResize} on API 24-29.
     */
    @SuppressWarnings("deprecation")
    public static int resolveSoftInputMode(int mode, int sdkInt) {
        final boolean useResize = (mode == MODE_RESIZE) || (mode == MODE_AUTO && sdkInt < 30);
        final int adjust = useResize
                ? WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE
                : WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING;
        return adjust | WindowManager.LayoutParams.SOFT_INPUT_STATE_HIDDEN;
    }

    /** Applies the resolved {@code softInputMode} for {@code mode} to {@code window}. */
    public static void applySoftInputMode(Window window, int mode) {
        if (window != null) window.setSoftInputMode(resolveSoftInputMode(mode, Build.VERSION.SDK_INT));
    }

    /** Reads {@code activity}'s configured {@code KeyboardMode} and configures its window's {@code softInputMode}. */
    public static int applyFromActivity(Activity activity) {
        final int mode = readActivityMode(activity);
        if (activity != null) applySoftInputMode(activity.getWindow(), mode);
        return mode;
    }

    /**
     * Exact port of {@code nativeview_abi::keyboard::keyboard_reveal_limit}: returns the layout y
     * (dp) a focused field's bottom edge must stay above, or {@link Float#NaN} when no keyboard shows.
     */
    public static float keyboardRevealLimitDp(
            float layoutHeightDp, float keyboardHeightDp, boolean visible, boolean osAdjustsResize) {
        if (!visible || !Float.isFinite(layoutHeightDp) || layoutHeightDp <= 0f) return Float.NaN;
        final float covered = osAdjustsResize ? 0f : (Float.isFinite(keyboardHeightDp) ? Math.max(0f, keyboardHeightDp) : 0f);
        return Math.max(0f, layoutHeightDp - covered - REVEAL_MARGIN_DP);
    }

    /**
     * Exact port of {@code nativeview_abi::reveal::reveal_delta}: minimal 1D scroll delta bringing
     * {@code [targetStart, targetEnd]} into {@code [viewStart, viewEnd]}.
     */
    public static float revealDelta(float targetStart, float targetEnd, float viewStart, float viewEnd) {
        if (targetStart < viewStart) return targetStart - viewStart;
        if (targetEnd > viewEnd) return Math.min(targetEnd - viewEnd, targetStart - viewStart);
        return 0f;
    }

    /**
     * Scrolls vertically scrollable ancestors of {@code root.findFocus()} so the focused field sits
     * above an overlaying soft keyboard (leaving horizontal scroll untouched). Returns {@code true}
     * if any ancestor scrolled.
     */
    public static boolean revealFocusedField(
            View root, float keyboardHeightDp, boolean visible, boolean osAdjustsResize, float density) {
        return revealFocusedField(root, keyboardHeightDp, visible, osAdjustsResize, density, new int[2], new int[2]);
    }

    /** Zero-allocation overload taking caller-owned 2-element scratch coordinate buffers. */
    public static boolean revealFocusedField(
            View root, float keyboardHeightDp, boolean visible, boolean osAdjustsResize, float density,
            int[] rootLoc, int[] loc) {
        if (root == null || osAdjustsResize || !visible) return false;
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        final int rootH = root.getHeight();
        if (rootH <= 0) return false;
        final float limitDp = keyboardRevealLimitDp(rootH / d, keyboardHeightDp, true, false);
        if (!Float.isFinite(limitDp)) return false;

        final View focused = root.findFocus();
        if (focused == null || focused == root) return false;

        final int[] rLoc = rootLoc != null && rootLoc.length >= 2 ? rootLoc : new int[2];
        final int[] aLoc = loc != null && loc.length >= 2 ? loc : new int[2];
        root.getLocationInWindow(rLoc);
        focused.getLocationInWindow(aLoc);
        float targetTop = aLoc[1];
        float targetBottom = aLoc[1] + focused.getHeight();
        final float limitWindowY = rLoc[1] + limitDp * d;

        boolean scrolledAny = false;
        ViewParent p = focused.getParent();
        while (p instanceof View) {
            final View anc = (View) p;
            if (anc.canScrollVertically(1) || anc.canScrollVertically(-1)) {
                anc.getLocationInWindow(aLoc);
                final float viewTop = aLoc[1] + anc.getPaddingTop();
                final float rawViewBottom = aLoc[1] + anc.getHeight() - anc.getPaddingBottom();
                final float effViewBottom = Math.min(rawViewBottom, limitWindowY);
                if (effViewBottom > viewTop) {
                    final float dy = revealDelta(targetTop, targetBottom, viewTop, effViewBottom);
                    if (Math.abs(dy) > 0.5f) {
                        final int beforeY = anc.getScrollY();
                        anc.scrollBy(0, Math.round(dy));
                        final int actualDelta = anc.getScrollY() - beforeY;
                        if (actualDelta != 0) {
                            scrolledAny = true;
                            targetTop -= actualDelta;
                            targetBottom -= actualDelta;
                        }
                    }
                }
            }
            if (anc == root) break;
            p = anc.getParent();
        }
        return scrolledAny;
    }
}
