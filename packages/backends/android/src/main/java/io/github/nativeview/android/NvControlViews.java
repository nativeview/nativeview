package io.github.nativeview.android;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.res.Configuration;
import android.content.res.TypedArray;
import android.graphics.Color;
import android.os.Build;
import android.util.TypedValue;
import android.view.ContextThemeWrapper;
import android.view.KeyEvent;
import android.view.View;

import io.github.nativeview.android.internal.NvViewStyle;
import io.github.nativeview.android.internal.NvWindowAppearance;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;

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
        final Configuration config = ctx != null && ctx.getResources() != null ? ctx.getResources().getConfiguration() : null;
        return SceneSemantics.isDark(scene, tables, nodeIndex, NvWindowAppearance.isDark(config));
    }

    private static final int[] THEME_COLORS = {
        android.R.attr.colorBackground, android.R.attr.textColorPrimary, android.R.attr.isLightTheme
    };

    /** Keep the host's colors and widget styles unless the control requests the opposite polarity. */
    public static Context materialContext(Context context, boolean dark) {
        final TypedArray theme = context.obtainStyledAttributes(THEME_COLORS);
        try {
            // Before API 29, compare the background with the default ink. A pastel surface
            // can be below 0.5 luminance and still belong to a light theme.
            final boolean hostDark;
            if (Build.VERSION.SDK_INT >= 29 && theme.hasValue(2)) {
                hostDark = !theme.getBoolean(2, true);
            } else if (theme.hasValue(0)) {
                final float ink = theme.hasValue(1) && theme.getType(1) != TypedValue.TYPE_ATTRIBUTE
                        ? Color.luminance(theme.getColor(1, Color.BLACK)) : 0.5f;
                hostDark = Color.luminance(theme.getColor(0, Color.WHITE)) < ink;
            } else {
                hostDark = NvWindowAppearance.isDark(context.getResources().getConfiguration());
            }
            if (hostDark == dark) return context;
        } finally {
            theme.recycle();
        }
        return new ContextThemeWrapper(context, dark ? android.R.style.Theme_Material : android.R.style.Theme_Material_Light);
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

    public static int keyModifiers(KeyEvent e) {
        return (e.isMetaPressed() ? NvAbi.EVENT_FLAG_MOD_META : 0)
                | (e.isCtrlPressed() ? NvAbi.EVENT_FLAG_MOD_CTRL : 0)
                | (e.isAltPressed() ? NvAbi.EVENT_FLAG_MOD_ALT : 0)
                | (e.isShiftPressed() ? NvAbi.EVENT_FLAG_MOD_SHIFT : 0)
                | (e.getRepeatCount() > 0 ? NvAbi.EVENT_FLAG_MOD_REPEAT : 0);
    }

    /** Ctrl and Meta can suppress the printable character. Preserve the active layout and Shift. */
    public static int keyCharacter(KeyEvent e) {
        int ch = e.getUnicodeChar();
        if (ch >= 0 && ch < 32 && (e.isCtrlPressed() || e.isMetaPressed())) {
            return e.getUnicodeChar(e.getMetaState() & ~(KeyEvent.META_CTRL_MASK | KeyEvent.META_META_MASK));
        }
        return ch;
    }

    public static boolean isTraversalKey(KeyEvent e) {
        return e.getKeyCode() == KeyEvent.KEYCODE_TAB && !e.isCtrlPressed() && !e.isAltPressed() && !e.isMetaPressed();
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
