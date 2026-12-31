package io.github.nativeview.android.internal;

import android.app.Activity;
import android.content.Context;
import android.graphics.Color;
import android.graphics.Insets;
import android.os.Build;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.widget.FrameLayout;

import io.github.nativeview.host.BackgroundFill;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.util.Arrays;
import java.util.Map;

/**
 * Styles the window's status and navigation bar icons from the runtime's {@code color_scheme}
 * scene fact and provides a full-window edge-to-edge host container so surfaces draw behind
 * transparent system bars and display cutouts while receiving live {@code SafeAreaInsets}.
 */
public final class NvSystemBars {
    private static final int UNSET = -1;
    private static final float LEGACY_IME_THRESHOLD_DP = 100f;

    /** Typed host contract implemented by containers that shrink their child above the IME. */
    public interface ImeResizeHost {
        /** Returns {@code true} when this container shrinks its child for IME insets. */
        boolean resizesForIme();
    }

    /**
     * Full-window edge-to-edge host container: never pads for status bars, navigation bars, or
     * display cutouts so app content draws behind transparent system bars and receives live
     * {@code SafeAreaInsets}. Only shrinks its bottom edge above the soft keyboard when the
     * hosting Activity opts into {@link NvKeyboardReveal#MODE_RESIZE} (or legacy API 24-29
     * {@code SOFT_INPUT_ADJUST_RESIZE}).
     */
    static final class EdgeToEdgeHostLayout extends FrameLayout implements ImeResizeHost {
        /** Cached once at construction so 120Hz IME animation frames never hit PackageManager IPC. */
        private final boolean resizesForIme;

        EdgeToEdgeHostLayout(Context context) {
            super(context);
            this.resizesForIme = resolveResizesForIme(context);
        }

        private static boolean resolveResizesForIme(Context context) {
            if (Build.VERSION.SDK_INT >= 30) {
                return NvKeyboardReveal.readActivityMode(NvViewStyle.findActivity(context))
                        == NvKeyboardReveal.MODE_RESIZE;
            }
            final int softInput = NvWindowInsetsBridge.windowSoftInputMode(context);
            if ((softInput & WindowManager.LayoutParams.SOFT_INPUT_MASK_ADJUST) != 0) {
                return NvWindowInsetsBridge.detectOsAdjustsResize(softInput);
            }
            final int mode = NvKeyboardReveal.readActivityMode(NvViewStyle.findActivity(context));
            return NvWindowInsetsBridge.detectOsAdjustsResize(
                    NvKeyboardReveal.resolveSoftInputMode(mode, Build.VERSION.SDK_INT));
        }

        @Override public boolean resizesForIme() { return resizesForIme; }

        @Override
        public WindowInsets dispatchApplyWindowInsets(WindowInsets insets) {
            if (insets == null) return null;
            final WindowInsets childInsets = applyEdgeToEdgeInsets(this, insets, resizesForIme);
            for (int i = 0, n = getChildCount(); i < n; i++) {
                getChildAt(i).dispatchApplyWindowInsets(childInsets);
            }
            return childInsets;
        }

        void reapplyRootInsets() {
            final WindowInsets root = getRootWindowInsets();
            if (root != null && (NvWindowInsetsBridge.hasNonZeroSafeArea(root)
                    || (isLaidOut() && getWidth() > 0 && getHeight() > 0))) {
                dispatchApplyWindowInsets(root);
            }
            requestApplyInsets();
        }
    }

    /** Dark translucent nav scrim for API 24-25 where light-nav-bar dark icons are unavailable. */
    private static final int LEGACY_LIGHT_NAV_SCRIM = 0xB3000000;

    private int applied = UNSET;
    private int appliedBg = Color.TRANSPARENT;
    private boolean hasAppliedBg;
    private int lastColorScheme = NvRuntimeAbi.COLOR_SCHEME_NONE;
    private int lastRootBgArgb = Color.TRANSPARENT;
    private boolean hasState;
    private int[] bgQueue = new int[32];

    /**
     * Wraps {@code content} in a full-window edge-to-edge host container with transparent system
     * bars so app surfaces draw behind status bars, navigation bars, and display cutouts while
     * receiving live {@code SafeAreaInsets} through {@link NvWindowInsetsBridge}.
     */
    public static FrameLayout wrapEdgeToEdge(Context context, View content) {
        configureTransparentBars(context);
        final EdgeToEdgeHostLayout host = new EdgeToEdgeHostLayout(context);
        final int match = ViewGroup.LayoutParams.MATCH_PARENT;
        host.setLayoutParams(new ViewGroup.LayoutParams(match, match));
        content.setLayoutParams(new FrameLayout.LayoutParams(match, match));
        host.addView(content);
        return host;
    }

    /** Keeps Activity status and navigation bars transparent with no dark system contrast scrim. */
    @SuppressWarnings("deprecation")
    public static void configureTransparentBars(Context context) {
        final Activity activity = NvViewStyle.findActivity(context);
        final Window window = activity != null ? activity.getWindow() : null;
        if (window == null) return;
        window.addFlags(WindowManager.LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS);
        window.setStatusBarColor(Color.TRANSPARENT);
        // API 24-25 lack SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR (white icons only): keep dark scrim until dark theme applies.
        window.setNavigationBarColor(Build.VERSION.SDK_INT >= Build.VERSION_CODES.O ? Color.TRANSPARENT : LEGACY_LIGHT_NAV_SCRIM);
        if (Build.VERSION.SDK_INT >= 29) {
            window.setStatusBarContrastEnforced(false);
            window.setNavigationBarContrastEnforced(false);
        }
    }

    @SuppressWarnings("deprecation")
    private static WindowInsets applyEdgeToEdgeInsets(View host, WindowInsets insets, boolean resizeMode) {
        if (!resizeMode) {
            if (host.getPaddingLeft() != 0 || host.getPaddingTop() != 0
                    || host.getPaddingRight() != 0 || host.getPaddingBottom() != 0) {
                host.setPadding(0, 0, 0, 0);
            }
            return insets;
        }
        if (Build.VERSION.SDK_INT >= 30) {
            final int imeBottom = insets.isVisible(WindowInsets.Type.ime())
                    ? Math.max(0, insets.getInsets(WindowInsets.Type.ime()).bottom)
                    : 0;
            host.setPadding(0, 0, 0, imeBottom);
            if (imeBottom <= 0) return insets;
            final Insets nav = insets.getInsets(WindowInsets.Type.navigationBars());
            final Insets cutout = insets.getInsets(WindowInsets.Type.displayCutout());
            return new WindowInsets.Builder(insets)
                    .setInsets(WindowInsets.Type.navigationBars(),
                            Insets.of(nav.left, nav.top, nav.right, Math.max(0, nav.bottom - imeBottom)))
                    .setInsets(WindowInsets.Type.displayCutout(),
                            Insets.of(cutout.left, cutout.top, cutout.right, Math.max(0, cutout.bottom - imeBottom)))
                    .build();
        }
        final int sysBottom = insets.getSystemWindowInsetBottom();
        final int stableBottom = insets.getStableInsetBottom();
        final float rawD = host.getResources() != null ? host.getResources().getDisplayMetrics().density : 1f;
        final float d = Float.isFinite(rawD) && rawD > 0f ? rawD : 1f;
        final boolean imeOpen = sysBottom > stableBottom
                && (sysBottom - stableBottom) >= Math.round(LEGACY_IME_THRESHOLD_DP * d);
        if (!imeOpen) {
            host.setPadding(0, 0, 0, 0);
            return insets;
        }
        host.setPadding(0, 0, 0, sysBottom);
        return insets.replaceSystemWindowInsets(
                insets.getSystemWindowInsetLeft(),
                insets.getSystemWindowInsetTop(),
                insets.getSystemWindowInsetRight(),
                0);
    }

    /** Applies {@code colorScheme} to {@code view}'s window when it changed since last apply. */
    public void update(View view, int colorScheme) { update(view, colorScheme, Color.TRANSPARENT); }

    /** Applies {@code colorScheme} icon polarity and syncs the host container background color. */
    public void update(View view, int colorScheme, int rootBgArgb) {
        lastColorScheme = colorScheme;
        lastRootBgArgb = rootBgArgb;
        hasState = true;
        final boolean dark = lightIcons(view, colorScheme);
        final int lightIcons = dark ? 1 : 0;
        if (lightIcons != applied && apply(view, dark)) applied = lightIcons;
        final int hostBg = (rootBgArgb >>> 24) == 0xFF ? rootBgArgb : Color.TRANSPARENT;
        if ((!hasAppliedBg || hostBg != appliedBg) && view.getParent() instanceof EdgeToEdgeHostLayout) {
            ((EdgeToEdgeHostLayout) view.getParent()).setBackgroundColor(hostBg);
            appliedBg = hostBg;
            hasAppliedBg = true;
        }
    }

    public int resolveRootBackgroundArgb(SceneReader s, SceneSemantics.Tables tables, Map<Integer, NvViewNode> nodes) {
        return resolveRootBackgroundArgb(s, tables, nodes, null);
    }

    /**
     * Resolves the outermost opaque full-viewport background ARGB (walking through opaque-composited
     * transparent wrapper containers such as {@code ThemeProvider} or {@code SheetPresenter}), or
     * {@code 0} when the root surface is transparent or root viewport dimensions are unknown.
     * Steady-state allocates nothing.
     */
    public int resolveRootBackgroundArgb(
            SceneReader s, SceneSemantics.Tables tables, Map<Integer, NvViewNode> nodes,
            NvViewStyle.ViewState rootStyle) {
        if (tables.visual == null || s.nodeCapacity() <= 1 || !s.isLive(1)) return 0;
        final float rootX = SceneSemantics.finite(s.x(1), 0f);
        final float rootY = SceneSemantics.finite(s.y(1), 0f);
        final float rootW = SceneSemantics.finite(s.width(1), 0f);
        final float rootH = SceneSemantics.finite(s.height(1), 0f);
        if (rootW <= 0f || rootH <= 0f) return 0;
        final int rootVr = s.rowOf(tables.visual, 1);
        if (rootVr >= 0 && SceneSemantics.finite(tables.visual.f32(rootVr, NvTables.Visual.OPACITY), 1f) < 0.999f) {
            return 0;
        }
        final int rootBg = resolveNodeOpaqueBgArgb(s, tables, nodes, rootStyle, 1);
        if (rootBg != 0) return rootBg;
        final float rootRight = rootX + rootW;
        final float rootBottom = rootY + rootH;
        int head = 0, tail = 0;
        bgQueue[tail++] = 1;
        while (head < tail) {
            final int idx = bgQueue[head++];
            final int count = s.childCount(idx);
            for (int k = 0; k < count; k++) {
                final int ci = s.resolve(s.childId(idx, k));
                if (ci <= 0 || !s.isLive(ci) || s.isInline(ci) || SceneSemantics.isHoisted(s, ci)
                        || SceneSemantics.displayNone(s, ci)) continue;
                final boolean contents = SceneSemantics.displayContents(s, ci);
                if (!contents) {
                    if (SceneSemantics.effectiveVisibilityHidden(s, tables, ci)) continue;
                    final int vr = s.rowOf(tables.visual, ci);
                    if (vr >= 0 && SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.OPACITY), 1f) < 0.999f) {
                        continue;
                    }
                    final float cx = SceneSemantics.finite(s.x(ci), Float.NaN);
                    final float cy = SceneSemantics.finite(s.y(ci), Float.NaN);
                    final float cw = SceneSemantics.finite(s.width(ci), 0f);
                    final float ch = SceneSemantics.finite(s.height(ci), 0f);
                    if (!Float.isFinite(cx) || !Float.isFinite(cy)
                            || cx > rootX + 1f || cy > rootY + 1f
                            || (cx + cw) < rootRight - 1f || (cy + ch) < rootBottom - 1f) {
                        continue;
                    }
                    final int bg = resolveNodeOpaqueBgArgb(s, tables, nodes, null, ci);
                    if (bg != 0) return bg;
                }
                if (tail == bgQueue.length) bgQueue = Arrays.copyOf(bgQueue, bgQueue.length * 2);
                bgQueue[tail++] = ci;
            }
        }
        return 0;
    }

    private static int resolveNodeOpaqueBgArgb(
            SceneReader s, SceneSemantics.Tables tables, Map<Integer, NvViewNode> nodes,
            NvViewStyle.ViewState rootStyle, int idx) {
        final int r = s.rowOf(tables.visual, idx);
        if (r < 0) return 0;
        if (tables.visual.u32(r, NvTables.Visual.BACKGROUND_FILL) != 0) {
            final NvViewNode node = nodes != null ? nodes.get(s.nodeId(idx)) : null;
            final BackgroundFill fill = node != null ? node.style.bgFill : (rootStyle != null ? rootStyle.bgFill : null);
            if (fill != null && (fill.tag == BackgroundFill.TAG_SOLID || fill.tag == BackgroundFill.TAG_WIDE_SOLID)) {
                final int argb = fill.toSrgbArgb();
                if ((argb >>> 24) == 0xFF) return argb;
            }
        }
        final int bg = tables.visual.color(r, NvTables.Visual.BACKGROUND);
        return (bg >>> 24) == 0xFF ? Rgba.toArgb(bg) : 0;
    }

    /** Re-applies the latest state after window attach or OS night-mode configuration changes. */
    public void reapply(View view) {
        if (!hasState) return;
        applied = UNSET;
        hasAppliedBg = false;
        update(view, lastColorScheme, lastRootBgArgb);
    }

    /** Whether the bars need light icons: the app is dark, or declares nothing and the OS is dark. */
    public static boolean lightIcons(View view, int colorScheme) {
        if (colorScheme == NvRuntimeAbi.COLOR_SCHEME_DARK) return true;
        if (colorScheme == NvRuntimeAbi.COLOR_SCHEME_LIGHT) return false;
        return NvWindowAppearance.isDark(view.getResources().getConfiguration());
    }

    /** Writes the icon appearance to {@code view}'s window; {@code false} when it has none yet. */
    @SuppressWarnings("deprecation")
    public static boolean apply(View view, boolean lightIcons) {
        final Activity activity = NvViewStyle.findActivity(view.getContext());
        final Window window = activity != null ? activity.getWindow() : null;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            WindowInsetsController controller = view.getWindowInsetsController();
            if (controller == null && window != null) controller = window.getInsetsController();
            if (controller == null) return false;
            final int mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
            controller.setSystemBarsAppearance(lightIcons ? 0 : mask, mask);
            return true;
        }
        View decor = view.isAttachedToWindow() ? view.getRootView() : null;
        if (decor == null && window != null) decor = window.getDecorView();
        if (decor == null) return false;
        int mask = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            mask |= View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
        } else if (window != null) {
            // API 24-25 cannot render dark nav icons: keep dark scrim over light surfaces.
            window.setNavigationBarColor(lightIcons ? Color.TRANSPARENT : LEGACY_LIGHT_NAV_SCRIM);
        }
        final int flags = decor.getSystemUiVisibility();
        decor.setSystemUiVisibility(lightIcons ? flags & ~mask : flags | mask);
        return true;
    }
}
