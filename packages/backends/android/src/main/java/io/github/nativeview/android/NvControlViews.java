package io.github.nativeview.android;

import android.app.Activity;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.res.Configuration;
import android.os.Build;
import android.view.View;
import android.view.ViewParent;

import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.generated.NvTables;

/** View-level policy shared by native control components (focusability, disabled ancestry, color scheme). */
public final class NvControlViews {
    private NvControlViews() {}

    /** {@code density} when finite and positive, else {@code 1}. */
    public static float sanitizeDensity(float density) {
        return Float.isFinite(density) && density > 0f ? density : 1f;
    }

    /** Monotonic event timestamp in microseconds. */
    public static long nowUs() {
        return System.nanoTime() / 1000L;
    }

    /** Keyboard focusability without touch-mode focus (a tap never parks focus on the control). */
    public static void applyFocusable(View view, boolean focusable) {
        if (Build.VERSION.SDK_INT >= 26) {
            final int mode = focusable ? View.FOCUSABLE : View.NOT_FOCUSABLE;
            if (view.getFocusable() != mode) view.setFocusable(mode);
        } else if (view.isFocusable() != focusable) {
            view.setFocusable(focusable);
        }
        if (view.isFocusableInTouchMode()) view.setFocusableInTouchMode(false);
    }

    /** True when {@code view} or any ancestor view is disabled. */
    public static boolean isSubtreeDisabled(View view) {
        for (View v = view; v != null; ) {
            if (!v.isEnabled()) return true;
            final ViewParent p = v.getParent();
            v = p instanceof View ? (View) p : null;
        }
        return false;
    }

    /** The node's effective {@code color_scheme}, falling back to the system night mode for {@code AUTO}. */
    public static boolean isDark(SceneReader scene, SceneSemantics.Tables tables, int nodeIndex, Context ctx) {
        final int cs = SceneSemantics.effectiveColorScheme(scene, tables, nodeIndex);
        if (cs == NvTables.Values.ColorSchemeHint.DARK) return true;
        if (cs == NvTables.Values.ColorSchemeHint.LIGHT) return false;
        final Configuration config = ctx != null && ctx.getResources() != null ? ctx.getResources().getConfiguration() : null;
        return config != null && (config.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    /** Unwraps {@link ContextWrapper} chains to find the hosting {@link Activity}, or {@code null}. */
    public static Activity findActivity(Context context) {
        Context c = context;
        while (c instanceof ContextWrapper) {
            if (c instanceof Activity) return (Activity) c;
            c = ((ContextWrapper) c).getBaseContext();
        }
        return null;
    }
}
