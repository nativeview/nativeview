package io.github.nativeview.android.internal;

import android.content.Context;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Insets;
import android.os.Build;
import android.view.DisplayCutout;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.widget.FrameLayout;

import io.github.nativeview.host.generated.NvRuntimeAbi;

/**
 * Styles the window's status and navigation bar icons from the runtime's {@code color_scheme}
 * scene fact and provides a safe-area host container that pins content inside system bars and
 * display cutouts while keeping the gutter painted in the app's root surface background color.
 */
public final class NvSystemBars {
    private static final int UNSET = -1;
    private static final int DEFAULT_DARK_BG = Color.rgb(17, 17, 19);
    private static final int DEFAULT_LIGHT_BG = Color.WHITE;

    /** Marker container pinned around the root surface so scrolled content clears system bars. */
    static final class SafeAreaHostLayout extends FrameLayout {
        SafeAreaHostLayout(Context context) { super(context); }
    }

    private int applied = UNSET;
    private int appliedBg = 0;

    /**
     * Wraps {@code content} in a safe-area container padded by system bars and display cutouts so
     * scrolled app content never collides with the status bar or navigation bar, while forwarding
     * window-bottom IME insets untouched to {@code content}.
     */
    @SuppressWarnings("deprecation")
    public static FrameLayout wrapWithSystemBarInsets(Context context, View content) {
        final SafeAreaHostLayout host = new SafeAreaHostLayout(context);
        final boolean dark = (context.getResources().getConfiguration().uiMode
                & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
        host.setBackgroundColor(dark ? DEFAULT_DARK_BG : DEFAULT_LIGHT_BG);
        host.setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        content.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        host.addView(content);
        host.setOnApplyWindowInsetsListener((v, insets) -> {
            final WindowInsets childInsets = applySafePadding(v, insets);
            content.dispatchApplyWindowInsets(childInsets);
            return Build.VERSION.SDK_INT >= 30 ? WindowInsets.CONSUMED : childInsets;
        });
        return host;
    }

    @SuppressWarnings("deprecation")
    private static WindowInsets applySafePadding(View host, WindowInsets insets) {
        if (Build.VERSION.SDK_INT >= 30) {
            final int mask = WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout();
            final Insets safe = insets.getInsets(mask);
            host.setPadding(safe.left, safe.top, safe.right, safe.bottom);
            return new WindowInsets.Builder(insets).setInsets(mask, Insets.NONE).build();
        }
        int l = insets.getSystemWindowInsetLeft(), t = insets.getSystemWindowInsetTop();
        int r = insets.getSystemWindowInsetRight(), b = insets.getSystemWindowInsetBottom();
        if (Build.VERSION.SDK_INT >= 28) {
            final DisplayCutout c = insets.getDisplayCutout();
            if (c != null) {
                l = Math.max(l, c.getSafeInsetLeft());
                t = Math.max(t, c.getSafeInsetTop());
                r = Math.max(r, c.getSafeInsetRight());
                b = Math.max(b, c.getSafeInsetBottom());
            }
        }
        host.setPadding(l, t, r, b);
        final WindowInsets cleared = insets.replaceSystemWindowInsets(0, 0, 0, 0);
        return Build.VERSION.SDK_INT >= 28 ? cleared.consumeDisplayCutout() : cleared;
    }

    /** Applies {@code colorScheme} to {@code view}'s window when it changed since last apply. */
    public void update(View view, int colorScheme) {
        update(view, colorScheme, 0);
    }

    /** Applies {@code colorScheme} icon polarity and syncs the safe-area gutter background color. */
    public void update(View view, int colorScheme, int rootBgArgb) {
        final boolean dark = lightIcons(view, colorScheme);
        final int lightIcons = dark ? 1 : 0;
        if (lightIcons != applied && apply(view, dark)) applied = lightIcons;
        final int gutterBg = (rootBgArgb >>> 24) == 0xFF ? rootBgArgb : (dark ? DEFAULT_DARK_BG : DEFAULT_LIGHT_BG);
        if (gutterBg != appliedBg) {
            final ViewParent p = view.getParent();
            if (p instanceof SafeAreaHostLayout) {
                ((SafeAreaHostLayout) p).setBackgroundColor(gutterBg);
                appliedBg = gutterBg;
            }
        }
    }

    /** Whether the bars need light icons: the app is dark, or declares nothing and the OS is dark. */
    public static boolean lightIcons(View view, int colorScheme) {
        if (colorScheme == NvRuntimeAbi.COLOR_SCHEME_DARK) return true;
        if (colorScheme == NvRuntimeAbi.COLOR_SCHEME_LIGHT) return false;
        final Configuration config = view.getResources().getConfiguration();
        return (config.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    /** Writes the icon appearance to {@code view}'s window; {@code false} when it has none yet. */
    @SuppressWarnings("deprecation")
    public static boolean apply(View view, boolean lightIcons) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            final WindowInsetsController controller = view.getWindowInsetsController();
            if (controller == null) return false;
            final int mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                    | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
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
