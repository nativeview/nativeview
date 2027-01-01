package io.github.nativeview.android;

import android.util.SparseArray;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;

import io.github.nativeview.android.internal.NvViewNode;
import io.github.nativeview.android.internal.NvViewStyle;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.StickyPosition;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;

/**
 * Scroll-clamped {@code Position::Sticky} synchronization for Android Views, delegating all
 * clamping math to the single-source {@link StickyPosition} solver.
 *
 * <p>Keeps O(1) lookup via {@link SparseArray} and pre-sorts bindings by {@code (scrollerId,
 * stickyDepth)} on scene sync so live scroll updates evaluate each affected sticky node once
 * outermost-first in O(K) with zero allocations. Stacking order for sticky nodes is owned by
 * {@link NvStackingPromotion} child order at {@code getZ() == 0f}. Reads both axes of 2D
 * {@code ScrollAxes.BOTH} containers from their inner horizontal + outer vertical scroll views.
 */
final class NvStickyOffset {
    /**
     * Holds the view of a sticky node at its shift. A layout of its parent, which any view around it may ask for, puts the
     * view back to its margins, so the shift is applied again in that same layout.
     */
    static final class Binding implements View.OnLayoutChangeListener {
        final int nodeId;
        StickyPosition.Constraint constraint; // null for all-auto sticky (no scroll clamp)
        float cumDxDp;
        float cumDyDp;
        private NvViewNode node;
        private View held;
        private float dxDp;
        private float dyDp;
        private float density;

        Binding(int nodeId, StickyPosition.Constraint constraint) {
            this.nodeId = nodeId;
            this.constraint = constraint;
        }

        void hold(NvViewNode node, float dxDp, float dyDp, float density) {
            if (held != node.view) {
                release();
                held = node.view;
                held.addOnLayoutChangeListener(this);
            }
            this.node = node;
            this.dxDp = dxDp;
            this.dyDp = dyDp;
            this.density = density;
            place(node, dxDp, dyDp, density);
        }

        void release() {
            if (held != null) held.removeOnLayoutChangeListener(this);
            held = null;
            node = null;
        }

        @Override
        public void onLayoutChange(View v, int l, int t, int r, int b, int oldL, int oldT, int oldR, int oldB) {
            if (held == v) place(node, dxDp, dyDp, density);
        }
    }

    private static final Comparator<Binding> ORDER = (a, b) -> {
        final int sa = a.constraint != null ? a.constraint.scrollerId : 0;
        final int sb = b.constraint != null ? b.constraint.scrollerId : 0;
        if (sa != sb) return Integer.compare(sa, sb);
        final int da = a.constraint != null ? a.constraint.stickyDepth : 0;
        final int db = b.constraint != null ? b.constraint.stickyDepth : 0;
        return Integer.compare(da, db);
    };

    private final List<Binding> bindings = new ArrayList<>();
    private final SparseArray<Binding> byId = new SparseArray<>();
    private final float[] scratchXY = new float[2];
    private final StickyPosition.DfsScratch dfsScratch = new StickyPosition.DfsScratch();

    void clear() {
        for (int i = 0; i < bindings.size(); i++) bindings.get(i).release();
        bindings.clear();
        byId.clear();
    }

    boolean isEmpty() { return bindings.isEmpty(); }

    void addBindingForTest(Binding b) {
        if (byId.get(b.nodeId) == null) bindings.add(b);
        byId.put(b.nodeId, b);
    }

    void remove(NvViewNode n, float density) {
        if (n == null) return;
        final Binding b = byId.get(n.id);
        if (b == null) return;
        applyStackingOnly(n, b, density);
        byId.remove(n.id);
        bindings.remove(b);
    }

    void remove(NvViewNode n) {
        if (n == null) return;
        remove(n, n.view != null && n.view.getResources() != null
                ? n.view.getResources().getDisplayMetrics().density : 1f);
    }

    /** Re-resolves sticky bindings for the current scene and applies offsets outermost-first. */
    void sync(NvSceneRenderer r, SceneReader s) {
        final TableReader layout = s.findTable(NvTables.Layout.KEY);
        if (layout == null) {
            clearAll(r);
            return;
        }
        final TableReader visual = s.findTable(NvTables.Visual.KEY);
        final TableReader scroll = s.findTable(NvTables.Scroll.KEY);
        final float density = r.density();

        for (int i = bindings.size() - 1; i >= 0; i--) {
            final Binding b = bindings.get(i);
            final int idx = s.resolve(b.nodeId);
            if (idx <= 0 || !StickyPosition.isSticky(s, layout, idx)) {
                final NvViewNode n = r.node(b.nodeId);
                if (n != null) applyStackingOnly(n, b, density); else b.release();
                byId.remove(b.nodeId);
                bindings.remove(i);
            } else {
                b.constraint = StickyPosition.resolve(s, layout, visual, scroll, idx, dfsScratch);
            }
        }

        final int cap = s.nodeCapacity();
        for (int idx = 1; idx < cap; idx++) {
            if (!StickyPosition.isSticky(s, layout, idx)) continue;
            final int nid = s.nodeId(idx);
            if (byId.get(nid) != null) continue;
            final Binding b = new Binding(nid, StickyPosition.resolve(s, layout, visual, scroll, idx, dfsScratch));
            bindings.add(b);
            byId.put(nid, b);
        }

        Collections.sort(bindings, ORDER);
        for (int i = 0; i < bindings.size(); i++) {
            final Binding b = bindings.get(i);
            final NvViewNode node = r.node(b.nodeId);
            if (node == null) continue;
            if (b.constraint == null) {
                applyStackingOnly(node, b, density);
                continue;
            }
            final NvViewNode sc = r.node(b.constraint.scrollerId);
            final float sx = sc != null ? liveScrollX(sc, density) : s.scrollX(b.constraint.scrollerId);
            final float sy = sc != null ? liveScrollY(sc, density) : s.scrollY(b.constraint.scrollerId);
            final Binding parent = b.constraint.parentStickyId != 0 ? byId.get(b.constraint.parentStickyId) : null;
            applyBinding(node, b, sx, sy,
                    parent != null ? parent.cumDxDp : 0f, parent != null ? parent.cumDyDp : 0f, density);
        }
    }

    /** Synchronous zero-allocation O(log N + K) outermost-first sticky update on native scroll. */
    void onScroll(NvSceneRenderer r, int scrollerId, float scrollXDp, float scrollYDp) {
        final int n = bindings.size();
        if (n == 0) return;
        int lo = 0, hi = n;
        while (lo < hi) {
            final int mid = (lo + hi) >>> 1;
            final StickyPosition.Constraint mc = bindings.get(mid).constraint;
            final int midSc = mc != null ? mc.scrollerId : 0;
            if (midSc < scrollerId) lo = mid + 1; else hi = mid;
        }
        final float density = r.density();
        for (int i = lo; i < n; i++) {
            final Binding b = bindings.get(i);
            if (b.constraint == null || b.constraint.scrollerId != scrollerId) break;
            final NvViewNode node = r.node(b.nodeId);
            if (node == null) continue;
            final Binding parent = b.constraint.parentStickyId != 0 ? byId.get(b.constraint.parentStickyId) : null;
            applyBinding(node, b, scrollXDp, scrollYDp,
                    parent != null ? parent.cumDxDp : 0f, parent != null ? parent.cumDyDp : 0f, density);
        }
    }

    static float liveScrollX(NvViewNode sc, float density) {
        if (sc.view == null || density <= 0f || !sc.view.isLaidOut()) return sc.scrollX;
        final View across = NvViewStyle.horizontalScrollView(sc);
        return across != null ? NvViewStyle.nativeToCoreXDp(sc, across, across.getScrollX(), density) : sc.scrollX;
    }

    static float liveScrollY(NvViewNode sc, float density) {
        if (sc.view == null || density <= 0f || !sc.view.isLaidOut()) return sc.scrollY;
        return sc.view.getScrollY() / density;
    }

    private void clearAll(NvSceneRenderer r) {
        final float density = r.density();
        for (int i = 0; i < bindings.size(); i++) {
            final Binding b = bindings.get(i);
            final NvViewNode n = r.node(b.nodeId);
            if (n != null) applyStackingOnly(n, b, density);
        }
        clear();
    }

    private static int baseLeftPx(NvViewNode node, View v, float density) {
        final ViewGroup.LayoutParams lp = v.getLayoutParams();
        final float baseX = node.stackingHostId != 0 ? node.promotedX : node.x;
        return lp instanceof FrameLayout.LayoutParams
                ? ((FrameLayout.LayoutParams) lp).leftMargin
                : Math.round(baseX * density);
    }

    /** Moves the view of {@code node} to its place in the scene, and from there by the shift. */
    private static void place(NvViewNode node, float dxDp, float dyDp, float density) {
        final View v = node.view;
        final float baseY = node.stackingHostId != 0 ? node.promotedY : node.y;
        final int deltaX = baseLeftPx(node, v, density) + Math.round(dxDp * density) - v.getLeft();
        final int deltaY = Math.round((baseY + dyDp) * density) - v.getTop();
        if (deltaX != 0) v.offsetLeftAndRight(deltaX);
        if (deltaY != 0) v.offsetTopAndBottom(deltaY);
    }

    void applyStackingOnly(NvViewNode node, Binding b, float density) {
        b.release();
        b.cumDxDp = 0f;
        b.cumDyDp = 0f;
        if (node.view != null) place(node, 0f, 0f, density);
    }

    void applyBinding(NvViewNode node, Binding b, float scrollXDp, float scrollYDp, float density) {
        applyBinding(node, b, scrollXDp, scrollYDp, 0f, 0f, density);
    }

    void applyBinding(NvViewNode node, Binding b, float scrollXDp, float scrollYDp,
                      float ancDxDp, float ancDyDp, float density) {
        if (node.view == null) return;
        if (b.constraint == null) { applyStackingOnly(node, b, density); return; }
        StickyPosition.computeOffset(b.constraint, scrollXDp, scrollYDp, ancDxDp, ancDyDp, scratchXY);
        b.cumDxDp = ancDxDp + scratchXY[0];
        b.cumDyDp = ancDyDp + scratchXY[1];
        b.hold(node, scratchXY[0], scratchXY[1], density);
    }
}
