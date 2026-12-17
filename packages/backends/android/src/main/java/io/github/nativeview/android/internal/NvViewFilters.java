package io.github.nativeview.android.internal;

import android.graphics.ColorMatrixColorFilter;
import android.graphics.Paint;
import android.os.Build;
import android.view.View;

import io.github.nativeview.android.NvFilterEffects;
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
 * available there. {@code Visual::backdrop_filter} has no Android View equivalent (a view cannot
 * sample what is drawn behind it) and is not rendered.
 */
final class NvViewFilters {
    private NvViewFilters() {}

    /** Per-view filter state reused across frames. */
    static final class State {
        int lastRes;
        FilterStages applied = FilterStages.NONE;
        float density;
    }

    /** Reads the node's `Visual::filter` resource and applies it when it changed. */
    static void apply(View view, State st, TableReader v, int row, SceneReader s, FrameHost surface, float density) {
        final int res = v.u32(row, NvTables.Visual.FILTER);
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
