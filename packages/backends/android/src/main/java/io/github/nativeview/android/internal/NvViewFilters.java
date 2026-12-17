package io.github.nativeview.android.internal;

import android.graphics.ColorMatrixColorFilter;
import android.graphics.Paint;
import android.os.Build;
import android.view.View;

import io.github.nativeview.android.NvFilterEffects;
import io.github.nativeview.host.FieldSpec;
import io.github.nativeview.host.FilterStages;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;

/**
 * {@code Visual::filter} on Android Views from the lowered stage chain ({@link FilterStages}).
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
        FilterStages applied = FilterStages.NONE;
        float density;
        /** The `Visual::backdrop_filter` resource last read (box views only). */
        State backdrop;
    }

    /** Whether a filter or backdrop resource last applied changed in this frame. */
    static boolean isDirty(SceneReader s, State st) {
        return (st.lastRes != 0 && s.isResourceDirty(st.lastRes))
                || (st.backdrop != null && st.backdrop.lastRes != 0 && s.isResourceDirty(st.backdrop.lastRes));
    }

    /** The stages of the filter list in `Visual` column {@code col}, decoded only when it changed. */
    static FilterStages read(State st, TableReader v, int row, FieldSpec col, SceneReader s, FrameHost surface) {
        final int res = v.u32(row, col);
        FilterStages next = st.applied;
        if (res == 0) {
            next = FilterStages.NONE;
        } else if (surface != null && (res != st.lastRes || s.isResourceDirty(res))) {
            final java.nio.ByteBuffer bytes = surface.resource(res);
            final FilterStages decoded = bytes != null && FilterStages.KIND.equals(surface.resourceKind())
                    ? FilterStages.decode(bytes) : null;
            next = decoded != null ? decoded : FilterStages.NONE;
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
            final FilterStages next = read(st.backdrop, v, row, NvTables.Visual.BACKDROP_FILTER, s, surface);
            st.backdrop.applied = next;
            NvViewBackdrop.apply(view, ((NvBoxViews.BoxFrameLayout) view).backdrop, next, density, radiusPx);
        }
        final FilterStages next = read(st, v, row, NvTables.Visual.FILTER, s, surface);
        if (next.equals(st.applied) && st.density == density) return;
        st.applied = next;
        st.density = density;
        if (Build.VERSION.SDK_INT >= 31) {
            view.setRenderEffect(next.isEmpty() ? null : NvFilterEffects.renderEffect(next, density));
        } else {
            final float[] m = NvFilterEffects.composedMatrix(next);
            if (m == null) {
                if (view.getLayerType() == View.LAYER_TYPE_HARDWARE) view.setLayerType(View.LAYER_TYPE_NONE, null);
            } else {
                final Paint p = new Paint();
                p.setColorFilter(new ColorMatrixColorFilter(m));
                view.setLayerType(View.LAYER_TYPE_HARDWARE, p);
            }
        }
    }
}
