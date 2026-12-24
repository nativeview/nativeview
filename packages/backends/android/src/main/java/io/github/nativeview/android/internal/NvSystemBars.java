package io.github.nativeview.android.internal;

import android.content.Context;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Insets;
import android.os.Build;
import android.view.DisplayCutout;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.widget.FrameLayout;

import io.github.nativeview.host.generated.NvRuntimeAbi;

/**
 * Styles the window's status and navigation bar icons from the runtime's {@code color_scheme}
 * scene fact and provides a safe-area host container that pins content inside system bars and
 * display cutouts while keeping the gutter painted in the app's opaque root background color.
 */
public final class NvSystemBars {
    private static final int UNSET = -1;

    /** Container pinned around the root surface so scrolled content clears system bars without double-dispatch. */
    static final class SafeAreaHostLayout extends FrameLayout {
        SafeAreaHostLayout(Context context) { super(context); }

        @Override
        public WindowInsets dispatchApplyWindowInsets(WindowInsets insets) {
            final WindowInsets childInsets = applySafePadding(this, insets);
            for (int i = 0, n = getChildCount(); i < n; i++) getChildAt(i).dispatchApplyWindowInsets(childInsets);
            return Build.VERSION.SDK_INT >= 30 ? WindowInsets.CONSUMED : childInsets;
        }
    }

    private int applied = UNSET;
    private int appliedBg = Color.TRANSPARENT;

    /**
     * Wraps {@code content} in a safe-area container padded by system bars and display cutouts so
     * scrolled app content never collides with the status bar or navigation bar, while forwarding
     * window-bottom IME insets untouched to {@code content}.
     */
    public static FrameLayout wrapWithSystemBarInsets(Context context, View content) {
        final SafeAreaHostLayout host = new SafeAreaHostLayout(context);
        final int match = ViewGroup.LayoutParams.MATCH_PARENT;
        host.setLayoutParams(new ViewGroup.LayoutParams(match, match));
        content.setLayoutParams(new FrameLayout.LayoutParams(match, match));
        host.addView(content);
        return host;
    }

    @SuppressWarnings("deprecation")
    private static WindowInsets applySafePadding(View host, WindowInsets insets) {
        if (Build.VERSION.SDK_INT >= 30) {
            final int mask = WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout();
            final Insets safe = insets.getInsets(mask);
            host.setPadding(safe.left, safe.top, safe.right, safe.bottom);
            return new WindowInsets.Builder(insets).setInsets(mask, Insets.NONE).setDisplayCutout(null).build();
        }
        int l = insets.getSystemWindowInsetLeft(), t = insets.getSystemWindowInsetTop();
        int r = insets.getSystemWindowInsetRight(), b = insets.getSystemWindowInsetBottom();
        if (Build.VERSION.SDK_INT >= 28 && insets.getDisplayCutout() != null) {
            final DisplayCutout c = insets.getDisplayCutout();
            l = Math.max(l, c.getSafeInsetLeft()); t = Math.max(t, c.getSafeInsetTop());
            r = Math.max(r, c.getSafeInsetRight()); b = Math.max(b, c.getSafeInsetBottom());
        }
        host.setPadding(l, t, r, b);
        final WindowInsets cleared = insets.replaceSystemWindowInsets(0, 0, 0, 0);
        return Build.VERSION.SDK_INT >= 28 ? cleared.consumeDisplayCutout() : cleared;
    }

    /** Applies {@code colorScheme} to {@code view}'s window when it changed since last apply. */
    public void update(View view, int colorScheme) { update(view, colorScheme, Color.TRANSPARENT); }

    /** Applies {@code colorScheme} icon polarity and syncs the safe-area gutter background color. */
    public void update(View view, int colorScheme, int rootBgArgb) {
        final boolean dark = lightIcons(view, colorScheme);
        final int lightIcons = dark ? 1 : 0;
        if (lightIcons != applied && apply(view, dark)) applied = lightIcons;
        final int gutterBg = (rootBgArgb >>> 24) == 0xFF ? rootBgArgb : Color.TRANSPARENT;
        if (gutterBg != appliedBg && view.getParent() instanceof SafeAreaHostLayout) {
            ((SafeAreaHostLayout) view.getParent()).setBackgroundColor(gutterBg);
            appliedBg = gutterBg;
        }
    }

    /** Whether the bars need light icons: the app is dark, or declares nothing and the OS is dark. */
    public static boolean lightIcons(View view, int colorScheme) {
        if (colorScheme == NvRuntimeAbi.COLOR_SCHEME_DARK) return true;
        if (colorScheme == NvRuntimeAbi.COLOR_SCHEME_LIGHT) return false;
        return (view.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    /** Writes the icon appearance to {@code view}'s window; {@code false} when it has none yet. */
    @SuppressWarnings("deprecation")
    public static boolean apply(View view, boolean lightIcons) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            final WindowInsetsController controller = view.getWindowInsetsController();
            if (controller == null) return false;
            final int mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
            controller.setSystemBarsAppearance(lightIcons ? 0 : mask, mask);
            return true;
        }
        final View decor = view.getRootView();
        if (decor == null || !view.isAttachedToWindow()) return false;
        int mask = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) mask |= View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
        final int flags = decor.getSystemUiVisibility();
        decor.setSystemUiVisibility(lightIcons ? flags & ~mask : flags | mask);
        return true;
    }
}
