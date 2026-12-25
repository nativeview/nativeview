package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.os.Build;
import android.view.View;

import java.util.Objects;
import java.util.function.Consumer;

import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvMaskImageView;
import io.github.nativeview.host.generated.NvTables;

/**
 * {@code Visual::mix_blend_mode} ({@link NvBlendModes}) and {@code Visual::mask_image}
 * ({@link NvMaskPainter}) on Android Views, whose hardware layer isolates the blend.
 */
public final class NvViewBlendMask {
    private NvViewBlendMask() {}

    /** Per-view blend/mask state reused across frames. */
    static final class State {
        int blendMode = NvTables.Values.BlendMode.NORMAL;
        int lastMaskRes;
        NvMaskImageView mask;
        Paint layerPaint;
        ColorFilter appliedColorFilter;
        int appliedLayerBlend = NvTables.Values.BlendMode.NORMAL;
    }

    /** Draws a view's body under its {@code Visual::mask_image}. */
    public static final class MaskHelper {
        private final NvMaskPainter painter = new NvMaskPainter();

        public void set(View view, NvMaskImageView next) {
            if (!painter.update(next)) return;
            if (next != null) view.setWillNotDraw(false);
            view.invalidate();
        }

        public void draw(View view, Canvas c, float scrollX, float scrollY, Consumer<Canvas> drawBody) {
            final float w = view.getWidth(), h = view.getHeight();
            if (!painter.isActive() || !(w > 0f) || !(h > 0f)) {
                drawBody.accept(c);
                return;
            }
            final int save = c.saveLayer(scrollX, scrollY, scrollX + w, scrollY + h, null);
            try {
                drawBody.accept(c);
                painter.paint(c, scrollX, scrollY, w, h);
            } finally {
                c.restoreToCount(save);
            }
        }
    }

    static boolean isDirty(SceneReader s, State st) {
        return st.lastMaskRes != 0 && s.isResourceDirty(st.lastMaskRes);
    }

    static void apply(
            View view, State st, NvViewFilters.State filters, TableReader v, int row, SceneReader s, FrameHost surface) {
        final int rawMode = row < 0 ? NvTables.Values.BlendMode.NORMAL : v.u32(row, NvTables.Visual.MIX_BLEND_MODE);
        final int mode = SceneSemantics.isValidBlendMode(rawMode) ? rawMode : NvTables.Values.BlendMode.NORMAL;
        st.blendMode = mode;
        syncLayerPaint(view, st, filters);
        final int maskRes = row < 0 ? 0 : v.u32(row, NvTables.Visual.MASK_IMAGE);
        NvMaskImageView nextMask = st.mask;
        if (maskRes == 0) {
            nextMask = null;
        } else if (surface != null && (maskRes != st.lastMaskRes || s.isResourceDirty(maskRes))) {
            // The shader is built when the view draws, after the frame; the view owns its values.
            nextMask = surface.resource(maskRes, NvMaskImageView.KIND, NvMaskImageView::decode);
        }
        st.lastMaskRes = maskRes;
        if (!Objects.equals(nextMask, st.mask)) {
            st.mask = nextMask;
            if (view instanceof NvBoxViews.MaskImageTarget) {
                ((NvBoxViews.MaskImageTarget) view).setMaskImage(nextMask);
            }
        }
    }

    /** Merges API < 31 filter {@link ColorFilter} and {@code mix-blend-mode} onto one shared layer {@link Paint}. */
    static void syncLayerPaint(View view, State st, NvViewFilters.State filters) {
        final ColorFilter cf = Build.VERSION.SDK_INT < 31 ? filters.colorFilter : null;
        final int mode = st.blendMode;
        if (cf == st.appliedColorFilter && mode == st.appliedLayerBlend) return;
        st.appliedColorFilter = cf;
        st.appliedLayerBlend = mode;
        if (st.layerPaint == null) st.layerPaint = new Paint();
        st.layerPaint.setColorFilter(cf);
        if (NvBlendModes.apply(st.layerPaint, mode) || cf != null) {
            view.setLayerType(View.LAYER_TYPE_HARDWARE, st.layerPaint);
        } else if (view.getLayerType() == View.LAYER_TYPE_HARDWARE) {
            view.setLayerType(View.LAYER_TYPE_NONE, null);
        }
    }
}
