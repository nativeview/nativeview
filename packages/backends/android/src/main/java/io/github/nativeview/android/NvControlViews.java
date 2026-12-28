package io.github.nativeview.android;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.res.Configuration;
import android.os.Build;
import android.view.KeyEvent;
import android.view.View;

import io.github.nativeview.android.internal.NvViewStyle;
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

    /** True when {@code view} or any logical ancestor view is disabled. */
    public static boolean isSubtreeDisabled(View view) {
        return NvViewStyle.isSubtreeDisabled(view, null);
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

    /** True when hardware key press is a standard paste shortcut ({@code KEYCODE_PASTE} or {@code Ctrl+V}). */
    public static boolean isPasteKey(int keyCode, boolean ctrl, boolean alt, boolean meta) {
        return keyCode == KeyEvent.KEYCODE_PASTE || (keyCode == KeyEvent.KEYCODE_V && ctrl && !alt && !meta);
    }

    /** Reads plain text ({@code outTextHtml[0]}) and optional HTML ({@code outTextHtml[1]}) from system clipboard. */
    public static boolean readClipboardPaste(Context context, String[] outTextHtml) {
        outTextHtml[0] = null;
        outTextHtml[1] = null;
        if (context == null) return false;
        final Object svc = context.getSystemService(Context.CLIPBOARD_SERVICE);
        if (!(svc instanceof ClipboardManager)) return false;
        final ClipData clip = ((ClipboardManager) svc).getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0) return false;
        final ClipData.Item item = clip.getItemAt(0);
        if (item == null) return false;
        final CharSequence direct = item.getText();
        if (direct != null) {
            outTextHtml[0] = direct.toString();
        } else if (item.getUri() == null) {
            final CharSequence cs = item.coerceToText(context);
            if (cs != null) outTextHtml[0] = cs.toString();
        } else {
            final String mime = context.getContentResolver() != null
                    ? context.getContentResolver().getType(item.getUri()) : null;
            if (mime != null && mime.startsWith("text/")) {
                final CharSequence cs = item.coerceToText(context);
                if (cs != null) outTextHtml[0] = cs.toString();
            }
        }
        outTextHtml[1] = item.getHtmlText();
        return outTextHtml[0] != null || outTextHtml[1] != null;
    }
}
