package io.github.nativeview.android.internal;

import android.content.res.Configuration;
import android.os.Build;
import android.view.View;
import android.view.WindowInsetsController;

import io.github.nativeview.host.generated.NvRuntimeAbi;

/**
 * Styles the window's status and navigation bar icons from the runtime's {@code color_scheme}
 * scene fact: light icons over a dark app, dark icons over a light one. With no declared scheme
 * ({@code NV_COLOR_SCHEME_NONE}) the bars follow the configuration's night mode, as
 * {@code enableEdgeToEdge()} sets them. Shared by the View and Compose backends.
 */
public final class NvSystemBars {
    private static final int UNSET = -1;

    private int applied = UNSET;

    /**
     * Applies {@code colorScheme} to {@code view}'s window when it changed since the last
     * successful apply (a detached view applies on a later frame). Main thread only.
     */
    public void update(View view, int colorScheme) {
        final int lightIcons = lightIcons(view, colorScheme) ? 1 : 0;
        if (lightIcons != applied && apply(view, lightIcons == 1)) applied = lightIcons;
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
