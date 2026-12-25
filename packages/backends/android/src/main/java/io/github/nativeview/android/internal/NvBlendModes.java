package io.github.nativeview.android.internal;

import android.annotation.TargetApi;
import android.graphics.BlendMode;
import android.graphics.Paint;
import android.graphics.PorterDuff;
import android.graphics.PorterDuffXfermode;
import android.os.Build;

import io.github.nativeview.host.generated.NvTables;

/** {@code Visual::mix_blend_mode} on an Android {@link Paint}, for Views and Compose. */
public final class NvBlendModes {
    private NvBlendModes() {}

    /**
     * Makes {@code paint} blend with {@code mode}; {@code false} when it draws normally. Below API 29
     * Android knows only some modes; the others draw normally there.
     */
    public static boolean apply(Paint paint, int mode) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            final BlendMode blend = blendMode(mode);
            paint.setBlendMode(blend);
            return blend != null;
        }
        final PorterDuff.Mode porterDuff = porterDuff(mode);
        paint.setXfermode(porterDuff == null ? null : new PorterDuffXfermode(porterDuff));
        return porterDuff != null;
    }

    @TargetApi(29)
    static BlendMode blendMode(int mode) {
        switch (mode) {
            case NvTables.Values.BlendMode.MULTIPLY: return BlendMode.MULTIPLY;
            case NvTables.Values.BlendMode.SCREEN: return BlendMode.SCREEN;
            case NvTables.Values.BlendMode.OVERLAY: return BlendMode.OVERLAY;
            case NvTables.Values.BlendMode.DARKEN: return BlendMode.DARKEN;
            case NvTables.Values.BlendMode.LIGHTEN: return BlendMode.LIGHTEN;
            case NvTables.Values.BlendMode.COLOR_DODGE: return BlendMode.COLOR_DODGE;
            case NvTables.Values.BlendMode.COLOR_BURN: return BlendMode.COLOR_BURN;
            case NvTables.Values.BlendMode.HARD_LIGHT: return BlendMode.HARD_LIGHT;
            case NvTables.Values.BlendMode.SOFT_LIGHT: return BlendMode.SOFT_LIGHT;
            case NvTables.Values.BlendMode.DIFFERENCE: return BlendMode.DIFFERENCE;
            case NvTables.Values.BlendMode.EXCLUSION: return BlendMode.EXCLUSION;
            case NvTables.Values.BlendMode.HUE: return BlendMode.HUE;
            case NvTables.Values.BlendMode.SATURATION: return BlendMode.SATURATION;
            case NvTables.Values.BlendMode.COLOR: return BlendMode.COLOR;
            case NvTables.Values.BlendMode.LUMINOSITY: return BlendMode.LUMINOSITY;
            case NvTables.Values.BlendMode.PLUS_LIGHTER: return BlendMode.PLUS;
            default: return null;
        }
    }

    static PorterDuff.Mode porterDuff(int mode) {
        switch (mode) {
            case NvTables.Values.BlendMode.MULTIPLY: return PorterDuff.Mode.MULTIPLY;
            case NvTables.Values.BlendMode.SCREEN: return PorterDuff.Mode.SCREEN;
            case NvTables.Values.BlendMode.OVERLAY: return PorterDuff.Mode.OVERLAY;
            case NvTables.Values.BlendMode.DARKEN: return PorterDuff.Mode.DARKEN;
            case NvTables.Values.BlendMode.LIGHTEN: return PorterDuff.Mode.LIGHTEN;
            case NvTables.Values.BlendMode.PLUS_LIGHTER: return PorterDuff.Mode.ADD;
            default: return null;
        }
    }
}
