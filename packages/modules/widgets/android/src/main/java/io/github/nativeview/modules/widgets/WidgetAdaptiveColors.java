package io.github.nativeview.modules.widgets;

import android.content.Context;
import android.content.res.Configuration;
import android.content.res.Resources;
import android.os.Build;
import android.widget.RemoteViews;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables;

/**
 * Resolves and applies NV adaptive colors onto Android {@link RemoteViews} with strict 3-tier
 * precedence:
 * <ol>
 *   <li>{@code SystemColor != NONE}: Material You {@code @android:color/system_*} dynamic Light/Dark
 *       pairs via {@code setColorInt} on API 31+, or Light/Dark resolved ints on API 24–30.
 *   <li>{@code dark_*} present on {@code nv.adaptive_paint}: custom Light/Dark pair via
 *       {@code setColorInt} on API 31+, or {@code uiMode} night-mask selection on API 24–30.
 *   <li>Fixed {@code Visual}/{@code Typography} RGBA color.
 * </ol>
 */
public final class WidgetAdaptiveColors {
    private WidgetAdaptiveColors() {}

    /** Resolution tier used for a resolved color slot. */
    public enum Mode {
        NONE,
        SYSTEM,
        DYNAMIC_PAIR,
        FIXED
    }

    /** Immutable resolved color descriptor for a single background, foreground, or border slot. */
    public static final class ResolvedColor {
        public static final ResolvedColor NONE = new ResolvedColor(Mode.NONE, NvAdaptivePaintTables.Values.SystemColor.NONE, 0, 0);

        public final Mode mode;
        public final int systemRole;
        public final int lightArgb;
        public final int darkArgb;

        public ResolvedColor(Mode mode, int systemRole, int lightArgb, int darkArgb) {
            this.mode = mode;
            this.systemRole = systemRole;
            this.lightArgb = lightArgb;
            this.darkArgb = darkArgb;
        }

        public boolean hasColor() {
            return mode != Mode.NONE;
        }

        /** Returns the single concrete ARGB color for {@code nightMode} (used on API 24–30 and canvas draws). */
        public int argbFor(boolean nightMode) {
            return nightMode ? darkArgb : lightArgb;
        }
    }

    /** {@code true} when {@code context} currently has night mode active. */
    public static boolean isNightMode(Context context) {
        if (context == null) return false;
        final Resources res = context.getResources();
        if (res == null || res.getConfiguration() == null) return false;
        return (res.getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    /** Resolves background color for {@code nodeIndex} under the strict 3-tier precedence. */
    public static ResolvedColor resolveBackground(
            Context context,
            SceneReader reader,
            TableReader visualTable,
            TableReader adaptiveTable,
            int nodeIndex) {
        final int vRow = reader.rowOf(visualTable, nodeIndex);
        final int fixedRgba = vRow >= 0 ? visualTable.color(vRow, NvTables.Visual.BACKGROUND) : 0;
        final int aRow = reader.rowOf(adaptiveTable, nodeIndex);
        final int sysRole = aRow >= 0 ? adaptiveTable.u32(aRow, NvAdaptivePaintTables.AdaptivePaint.BG_SYSTEM) : 0;
        final boolean hasDark = aRow >= 0 && adaptiveTable.isPresent(aRow, NvAdaptivePaintTables.AdaptivePaint.DARK_BG);
        final int darkRgba = hasDark ? adaptiveTable.color(aRow, NvAdaptivePaintTables.AdaptivePaint.DARK_BG) : 0;
        return resolveSlot(context, sysRole, hasDark, darkRgba, fixedRgba, false);
    }

    /** Resolves text/foreground color for {@code nodeIndex} under the strict 3-tier precedence. */
    public static ResolvedColor resolveForeground(
            Context context,
            SceneReader reader,
            TableReader typoTable,
            TableReader adaptiveTable,
            int nodeIndex) {
        final int tRow = reader.rowOf(typoTable, nodeIndex);
        final boolean hasFixed = tRow >= 0 && typoTable.isExplicit(tRow, NvTables.Typography.COLOR);
        final int fixedRgba = hasFixed ? typoTable.color(tRow, NvTables.Typography.COLOR) : 0;
        final int aRow = reader.rowOf(adaptiveTable, nodeIndex);
        final int sysRole = aRow >= 0 ? adaptiveTable.u32(aRow, NvAdaptivePaintTables.AdaptivePaint.FG_SYSTEM) : 0;
        final boolean hasDark = aRow >= 0 && adaptiveTable.isPresent(aRow, NvAdaptivePaintTables.AdaptivePaint.DARK_FG);
        final int darkRgba = hasDark ? adaptiveTable.color(aRow, NvAdaptivePaintTables.AdaptivePaint.DARK_FG) : 0;
        return resolveSlot(context, sysRole, hasDark, darkRgba, fixedRgba, true);
    }

    /** Resolves border color for {@code nodeIndex} under the strict 3-tier precedence. */
    public static ResolvedColor resolveBorder(
            Context context,
            SceneReader reader,
            TableReader visualTable,
            TableReader adaptiveTable,
            int nodeIndex) {
        final int vRow = reader.rowOf(visualTable, nodeIndex);
        final int fixedRgba = vRow >= 0 ? visualTable.color(vRow, NvTables.Visual.BORDER_COLOR) : 0;
        final int aRow = reader.rowOf(adaptiveTable, nodeIndex);
        final int sysRole = aRow >= 0 ? adaptiveTable.u32(aRow, NvAdaptivePaintTables.AdaptivePaint.BORDER_SYSTEM) : 0;
        final boolean hasDark = aRow >= 0 && adaptiveTable.isPresent(aRow, NvAdaptivePaintTables.AdaptivePaint.DARK_BORDER);
        final int darkRgba = hasDark ? adaptiveTable.color(aRow, NvAdaptivePaintTables.AdaptivePaint.DARK_BORDER) : 0;
        return resolveSlot(context, sysRole, hasDark, darkRgba, fixedRgba, false);
    }

    /** Core 3-tier color resolver (foreground-default overload): {@code SystemColor} -> {@code dark_*} pair -> fixed RGBA. */
    public static ResolvedColor resolveSlot(
            Context context, int systemRole, boolean hasDark, int darkRgba, int fixedRgba) {
        return resolveSlot(context, systemRole, hasDark, darkRgba, fixedRgba, true);
    }

    /**
     * Core 3-tier color resolver: {@code SystemColor} -> {@code dark_*} pair -> fixed RGBA.
     * For background/border slots ({@code isForeground == false}), unset Light color defaults to
     * transparent ({@code 0x00000000}) and fully transparent fixed RGBA ({@code alpha == 0}) without
     * a dark override resolves to {@link ResolvedColor#NONE}.
     */
    public static ResolvedColor resolveSlot(
            Context context, int systemRole, boolean hasDark, int darkRgba, int fixedRgba, boolean isForeground) {
        if (systemRole != NvAdaptivePaintTables.Values.SystemColor.NONE) {
            return resolveSystemRole(context, systemRole);
        }
        if (hasDark) {
            final int lightArgb = fixedRgba != 0
                    ? Rgba.toArgb(fixedRgba)
                    : (isForeground ? 0xFF000000 : 0x00000000);
            final int darkArgb = Rgba.toArgb(darkRgba);
            return new ResolvedColor(Mode.DYNAMIC_PAIR, NvAdaptivePaintTables.Values.SystemColor.NONE, lightArgb, darkArgb);
        }
        if (fixedRgba != 0 && (isForeground || Rgba.a(fixedRgba) != 0)) {
            final int argb = Rgba.toArgb(fixedRgba);
            return new ResolvedColor(Mode.FIXED, NvAdaptivePaintTables.Values.SystemColor.NONE, argb, argb);
        }
        return ResolvedColor.NONE;
    }

    /** Applies a resolved background color onto {@code viewId} of {@code rv}. */
    public static void applyBackground(Context context, RemoteViews rv, int viewId, ResolvedColor color) {
        if (!color.hasColor()) return;
        applyColorMethod(context, rv, viewId, "setBackgroundColor", color);
    }

    /** Applies a resolved text color onto {@code viewId} of {@code rv}. */
    public static void applyTextColor(Context context, RemoteViews rv, int viewId, ResolvedColor color) {
        if (!color.hasColor()) return;
        if (Build.VERSION.SDK_INT >= 31 && (color.mode == Mode.SYSTEM || color.mode == Mode.DYNAMIC_PAIR)) {
            rv.setColorInt(viewId, "setTextColor", color.lightArgb, color.darkArgb);
        } else {
            rv.setTextColor(viewId, color.argbFor(isNightMode(context)));
        }
    }

    /** Applies a resolved color via {@code setColorInt} on API 31+ or {@code setInt} on API 24–30. */
    public static void applyColorMethod(
            Context context, RemoteViews rv, int viewId, String methodName, ResolvedColor color) {
        if (!color.hasColor()) return;
        if (Build.VERSION.SDK_INT >= 31 && (color.mode == Mode.SYSTEM || color.mode == Mode.DYNAMIC_PAIR)) {
            rv.setColorInt(viewId, methodName, color.lightArgb, color.darkArgb);
        } else {
            rv.setInt(viewId, methodName, color.argbFor(isNightMode(context)));
        }
    }

    /**
     * Resolves one of the 17 {@link NvAdaptivePaintTables.Values.SystemColor} roles into its Light/Dark ARGB
     * pair, sourcing dynamic Material You {@code @android:color/system_*} tones on API 31+.
     */
    public static ResolvedColor resolveSystemRole(Context context, int role) {
        switch (role) {
            case NvAdaptivePaintTables.Values.SystemColor.SURFACE_CANVAS:
                return systemPair(context, role, android.R.color.system_neutral1_50, android.R.color.system_neutral1_900,
                        0xFFF1F5F9, 0xFF0F172A);
            case NvAdaptivePaintTables.Values.SystemColor.SURFACE_BASE:
                return systemPair(context, role, android.R.color.system_neutral1_10, android.R.color.system_neutral1_900,
                        0xFFFFFFFF, 0xFF1C1B1F);
            case NvAdaptivePaintTables.Values.SystemColor.SURFACE_ELEVATED:
                return systemPair(context, role, android.R.color.system_neutral1_0, android.R.color.system_neutral1_800,
                        0xFFFFFFFF, 0xFF2B2930);
            case NvAdaptivePaintTables.Values.SystemColor.SURFACE_SUBTLE:
                return systemPair(context, role, android.R.color.system_neutral2_50, android.R.color.system_neutral2_800,
                        0xFFF4F4F5, 0xFF27272A);
            case NvAdaptivePaintTables.Values.SystemColor.LABEL_PRIMARY:
                return systemPair(context, role, android.R.color.system_neutral1_900, android.R.color.system_neutral1_50,
                        0xFF0F172A, 0xFFF8FAFC);
            case NvAdaptivePaintTables.Values.SystemColor.LABEL_SECONDARY:
                return systemPair(context, role, android.R.color.system_neutral2_700, android.R.color.system_neutral2_200,
                        0xFF475569, 0xFFCBD5E1);
            case NvAdaptivePaintTables.Values.SystemColor.LABEL_TERTIARY:
                return systemPair(context, role, android.R.color.system_neutral2_500, android.R.color.system_neutral2_400,
                        0xFF64748B, 0xFF94A3B8);
            case NvAdaptivePaintTables.Values.SystemColor.BORDER_SUBTLE:
                return systemPair(context, role, android.R.color.system_neutral2_200, android.R.color.system_neutral2_700,
                        0xFFE2E8F0, 0xFF334155);
            case NvAdaptivePaintTables.Values.SystemColor.BORDER_STRONG:
                return systemPair(context, role, android.R.color.system_neutral2_400, android.R.color.system_neutral2_500,
                        0xFFCBD5E1, 0xFF475569);
            case NvAdaptivePaintTables.Values.SystemColor.ACCENT:
                return systemPair(context, role, android.R.color.system_accent1_600, android.R.color.system_accent1_200,
                        0xFF2563EB, 0xFF60A5FA);
            case NvAdaptivePaintTables.Values.SystemColor.ON_ACCENT:
                return systemPair(context, role, android.R.color.system_neutral1_0, android.R.color.system_accent1_900,
                        0xFFFFFFFF, 0xFF0F172A);
            case NvAdaptivePaintTables.Values.SystemColor.ACCENT_SUBTLE:
                return systemPair(context, role, android.R.color.system_accent1_100, android.R.color.system_accent1_800,
                        0xFFDBEAFE, 0xFF1E3A8A);
            case NvAdaptivePaintTables.Values.SystemColor.SUCCESS:
                return new ResolvedColor(Mode.SYSTEM, role, 0xFF16A34A, 0xFF4ADE80);
            case NvAdaptivePaintTables.Values.SystemColor.WARNING:
                return new ResolvedColor(Mode.SYSTEM, role, 0xFFD97706, 0xFFFBBF24);
            case NvAdaptivePaintTables.Values.SystemColor.DANGER:
                return new ResolvedColor(Mode.SYSTEM, role, 0xFFDC2626, 0xFFF87171);
            case NvAdaptivePaintTables.Values.SystemColor.INFO:
                return new ResolvedColor(Mode.SYSTEM, role, 0xFF0284C7, 0xFF38BDF8);
            default:
                return ResolvedColor.NONE;
        }
    }

    private static ResolvedColor systemPair(
            Context context,
            int role,
            int api31LightRes,
            int api31DarkRes,
            int fallbackLightArgb,
            int fallbackDarkArgb) {
        if (Build.VERSION.SDK_INT >= 31 && context != null) {
            final int light = getColorOrFallback(context, api31LightRes, fallbackLightArgb);
            final int dark = getColorOrFallback(context, api31DarkRes, fallbackDarkArgb);
            return new ResolvedColor(Mode.SYSTEM, role, light, dark);
        }
        return new ResolvedColor(Mode.SYSTEM, role, fallbackLightArgb, fallbackDarkArgb);
    }

    private static int getColorOrFallback(Context context, int resId, int fallbackArgb) {
        try {
            return context.getColor(resId);
        } catch (RuntimeException e) {
            return fallbackArgb;
        }
    }
}
