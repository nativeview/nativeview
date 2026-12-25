package io.github.nativeview.android.internal;

import android.graphics.ColorMatrixColorFilter;
import android.graphics.Paint;
import android.os.Build;
import android.view.View;

import io.github.nativeview.android.NvFilterEffects;
import io.github.nativeview.host.FieldSpec;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvFilterListView;
import io.github.nativeview.host.generated.NvTables;

import java.util.Objects;

/**
 * {@code Visual::filter} on Android Views from the lowered stage chain ({@link NvFilterListView}).
 *
 * <p>API 31+: a {@link RenderEffect} chain on the view (blur, {@link ColorMatrixColorFilter},
 * and drop shadows as an offset, blurred, tinted silhouette blended under the input). Below 31:
 * the color matrices, composed, on a hardware layer {@link Paint}; blur and shadows are not
 * available there. {@code Visual::backdrop_filter} is drawn by {@link NvViewBackdrop} on box
 * views.
 */
final class NvViewFilters {
    private NvViewFilters() {}

    /** Per-view filter state reused across frames. */
    static final class State {
        int lastRes;
        /** {@code null} without a filter. */
        NvFilterListView applied;
        float density;
        /** Composed API < 31 color-matrix filter applied by {@link NvViewBlendMask#syncLayerPaint}. */
        ColorMatrixColorFilter colorFilter;
        /** The `Visual::backdrop_filter` resource last read (box views only). */
        State backdrop;
    }

    /** Whether a filter or backdrop resource last applied changed in this frame. */
    static boolean isDirty(SceneReader s, State st) {
        return (st.lastRes != 0 && s.isResourceDirty(st.lastRes))
                || (st.backdrop != null && st.backdrop.lastRes != 0 && s.isResourceDirty(st.backdrop.lastRes));
    }

    /** The filter list in `Visual` column {@code col} ({@code null}: no row or no stages), decoded only when it changed. */
    static NvFilterListView read(State st, TableReader v, int row, FieldSpec col, SceneReader s, FrameHost surface) {
        final int res = row < 0 ? 0 : v.u32(row, col);
        NvFilterListView next = st.applied;
        if (res == 0) {
            next = null;
        } else if (surface != null && (res != st.lastRes || s.isResourceDirty(res))) {
            next = surface.resource(res, NvFilterListView.KIND, NvFilterListView::decode);
            if (next != null && next.stageCount == 0) next = null;
        }
        st.lastRes = res;
        return next;
    }

    /**
     * Applies the node's `Visual::filter` when it changed, and its `Visual::backdrop_filter`
     * (clipped to {@code radiusPx} corners) on box views.
     */
    static void apply(View view, State st, TableReader v, int row, SceneReader s, FrameHost surface, float density, float radiusPx) {
        if (view instanceof NvBoxViews.BoxFrameLayout) {
            if (st.backdrop == null) st.backdrop = new State();
            final NvFilterListView next = read(st.backdrop, v, row, NvTables.Visual.BACKDROP_FILTER, s, surface);
            st.backdrop.applied = next;
            NvViewBackdrop.apply(view, ((NvBoxViews.BoxFrameLayout) view).backdrop, next, density, radiusPx);
        }
        final NvFilterListView next = read(st, v, row, NvTables.Visual.FILTER, s, surface);
        if (Objects.equals(next, st.applied) && (next == null || st.density == density)) return;
        st.applied = next;
        st.density = density;
        if (Build.VERSION.SDK_INT >= 31) {
            st.colorFilter = null;
            view.setRenderEffect(next == null ? null : NvFilterEffects.renderEffect(next, density));
        } else {
            final float[] m = next == null ? null : NvFilterEffects.composedMatrix(next);
            st.colorFilter = m == null ? null : new ColorMatrixColorFilter(m);
        }
    }
}
