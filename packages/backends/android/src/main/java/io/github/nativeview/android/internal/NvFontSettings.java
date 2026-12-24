package io.github.nativeview.android.internal;

import io.github.nativeview.host.FontSettings;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TextRes;

import java.nio.ByteBuffer;
import java.util.Objects;

/**
 * OpenType settings resources ({@code nv.res.font_variations} / {@code nv.res.font_features}) as the
 * Android setting strings {@code setFontVariationSettings} / {@code setFontFeatureSettings} take.
 */
final class NvFontSettings {
    private NvFontSettings() {}

    /** Resource {@code resId} of {@code nv.res.text} as a String ({@code ""} when unset/invalid). */
    static String textRes(FrameHost surface, int resId) {
        if (resId == 0 || surface == null) return "";
        final ByteBuffer raw = surface.resource(resId);
        if (raw == null || !TextRes.KIND.equals(surface.resourceKind())) return "";
        final String decoded = TextRes.decode(raw);
        return decoded != null ? decoded : "";
    }

    /** Resource {@code resId} of the given kind as an Android setting string ({@code null} = normal). */
    static String settings(FrameHost surface, int resId, boolean features) {
        if (resId == 0 || surface == null) return null;
        final ByteBuffer raw = surface.resource(resId);
        final boolean kindOk = raw != null && (features ? FontSettings.FEATURES_KIND : FontSettings.VARIATIONS_KIND)
                .equals(surface.resourceKind());
        final FontSettings decoded = kindOk ? FontSettings.decode(raw, features) : null;
        return decoded != null ? decoded.toAndroidSettings() : null;
    }

    /** The setting resource last applied to one view, re-read only when it changes or republishes. */
    static final class Applied {
        int res;
        String settings;

        /** Next settings when {@code resId} differs from (or republished) the applied one, else {@code applied}. */
        boolean update(int resId, boolean features, boolean force, SceneReader s, FrameHost surface) {
            if (resId == 0) {
                if (res == 0 && settings == null) return false;
                res = 0;
                settings = null;
                return true;
            }
            if (surface == null) return false;
            if (!force && res == resId && (s == null || !s.isResourceDirty(resId))) return false;
            final String next = settings(surface, resId, features);
            res = resId;
            if (Objects.equals(settings, next)) return false;
            settings = next;
            return true;
        }

        void reset() {
            res = 0;
            settings = null;
        }
    }
}
