package io.github.nativeview.android;

import android.content.Context;
import android.graphics.Matrix;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;

import io.github.nativeview.android.internal.NvBoxViews;
import io.github.nativeview.android.internal.NvViewA11y;
import io.github.nativeview.android.internal.NvViewNode;
import io.github.nativeview.android.internal.NvViewStyle;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.SceneSemantics.Kind;
import io.github.nativeview.host.SlotRegistry;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.WindowEvents;

/** Component-table reconciliation helpers extracted from {@link NvSceneRenderer}. */
final class NvComponentSync {
    private NvComponentSync() {}

    static boolean upsertComponent(NvSceneRenderer r, SceneReader s, FrameHost surface, int i, int id, int compSlot, boolean full) {
        final NvAndroidComponent comp = r.components().componentAtSlot(compSlot);
        NvViewNode n = r.node(id);
        final boolean created;
        final boolean isNative = comp instanceof NvAndroidNativeViewComponent;
        if (comp instanceof NvAndroidPaintComponent) {
            created = n == null || n.component != comp || !(n.view instanceof NvAndroidPaintView);
            if (created) {
                if (n != null) r.drop(id);
                final NvAndroidPaintView pv = new NvAndroidPaintView(r.context());
                n = r.install(id, new NvViewNode(id, Kind.CONTAINER, pv, pv, 0, compSlot, 0, comp));
            }
            ((NvAndroidPaintView) n.view).bind(id, (NvAndroidPaintComponent) comp, r.density());
        } else if (isNative) {
            final NvAndroidNativeViewComponent nv = (NvAndroidNativeViewComponent) comp;
            final TableReader tr = s.tableAtSlot(compSlot);
            final int subtag = nv.subtag(s, tr, i);
            created = n == null || n.component != comp || n.componentSubtag != subtag;
            if (created) {
                if (n != null) r.drop(id);
                final View v = nv.mount(r.context(), id, subtag, s, tr, surface, r.density());
                n = r.install(id, new NvViewNode(id, Kind.CONTAINER, v, nv.childContainer(v), 0, compSlot, subtag, comp));
            }
        } else {
            return false;
        }
        final NvAndroidNativeViewComponent nvComp = isNative ? (NvAndroidNativeViewComponent) comp : null;
        final boolean skipBgAlpha = nvComp != null && nvComp.ownsVisualStyle(n.componentSubtag);
        NvViewStyle.applyBox(n.view, n.style, r.tables(), s, i, r.density(), isNative, skipBgAlpha, surface, r.shadowMaskCache());
        final boolean ownsClick = nvComp != null && nvComp.ownsClickListener(n.componentSubtag);
        final boolean pressable = SceneSemantics.hasPressEvent(s, r.tables(), i) || (nvComp != null && nvComp.handlesPress());
        n.takesFocus = NvViewStyle.applyFocusFact(n.view, n.style, s.facts().focusableAt(i));
        final boolean focusable = !isNative && n.takesFocus;
        NvViewA11y.apply(n.view, n.style, r.tables(), s, i, id, surface, pressable, focusable, isNative);
        if (!ownsClick) r.bindPress(n, pressable && !SceneSemantics.disabled(s, r.tables(), i), surface);
        if (!isNative) r.bindFocus(n, focusable, SceneSemantics.keepFocusOnPress(s, r.tables(), i), surface);
        if (nvComp != null) {
            if (!created || skipBgAlpha || nvComp.handlesPress()) nvComp.sync(n.view, id, s, s.tableAtSlot(compSlot), surface, r.density(), full);
            NvViewStyle.resetStackingZ(n.view);
            n.boundPass = r.pass();
        }
        r.onNodeUpsertedForStacking(s, i, n);
        return created;
    }

    /** Returns {@code true} when {@code table} has dirty/detached rows or any dirty node carries it. */
    static boolean tableChanged(SceneReader s, TableReader table) {
        if (table == null) return false;
        if (table.dirtyCount() > 0 || table.detachedCount() > 0) return true;
        for (int d = 0, ts = table.slot(); d < s.dirtyCount(); d++) if (s.hasTable(s.dirtyIndex(d), ts)) return true;
        return false;
    }

    /** Re-syncs active component nodes whose table, watched typography, background, or colorScheme changed. */
    static void syncDirtyTableComponents(NvSceneRenderer r, SceneReader s, FrameHost surface, boolean colorSchemeChanged) {
        final NvAndroidComponentRegistry components = r.components();
        final int pass = r.pass();
        if (components.hasNativeChildWatcher()) {
            for (int d = 0; d < s.dirtyCount(); d++) resyncChildWatcherParent(r, s, surface, s.dirtyIndex(d), pass);
            for (int ts = 0; ts < s.tableCount(); ts++) {
                final TableReader wt = s.tableAtSlot(ts);
                if (wt == null || (wt.dirtyCount() == 0 && wt.detachedCount() == 0)) continue;
                for (int d = 0; d < wt.dirtyCount(); d++) resyncChildWatcherParent(r, s, surface, s.resolve(wt.dirtyOwner(d)), pass);
                for (int d = 0; d < wt.detachedCount(); d++) resyncChildWatcherParent(r, s, surface, s.resolve(wt.detachedOwner(d)), pass);
            }
        }
        final boolean typoOrBgChanged = components.hasNativeTypoWatcher()
                && (tableChanged(s, r.tables().typography)
                || tableChanged(s, r.tables().visual) || s.dirtyResourceCount() > 0);
        for (int k = 0; k < components.activeCount(); k++) {
            final int slot = components.activeSlot(k);
            final NvAndroidComponent comp = components.componentAtSlot(slot);
            final TableReader tr = s.tableAtSlot(slot);
            if (comp == null || tr == null) continue;
            final boolean isNative = comp instanceof NvAndroidNativeViewComponent;
            for (int d = 0; d < tr.dirtyCount(); d++) resyncIfNeeded(r, s, surface, comp, tr.dirtyOwner(d), isNative, pass);
            for (int d = 0; d < tr.detachedCount(); d++) {
                final int id = tr.detachedOwner(d), idx = s.resolve(id);
                final NvViewNode n = idx > SceneSemantics.ROOT_INDEX && !s.isInline(idx) ? r.node(id) : null;
                if (n != null && n.component == comp) r.resyncNode(s, surface, idx);
            }
            if (isNative && (colorSchemeChanged
                    || (typoOrBgChanged && ((NvAndroidNativeViewComponent) comp).watchesTypography()))) {
                for (int row = 0; row < tr.rowCount(); row++) {
                    final int id = tr.isSparse() ? tr.owner(row) : s.nodeId(row);
                    if (id != 0) resyncIfNeeded(r, s, surface, comp, id, true, pass);
                }
            }
        }
    }

    private static void resyncChildWatcherParent(NvSceneRenderer r, SceneReader s, FrameHost surface, int childIdx, int pass) {
        if (childIdx <= SceneSemantics.ROOT_INDEX) return;
        final int parentId = s.parent(childIdx);
        if (parentId == 0) return;
        final int parentIdx = s.resolve(parentId);
        if (parentIdx <= SceneSemantics.ROOT_INDEX || s.isInline(parentIdx)) return;
        final int slot = r.components().resolveSlot(s, parentIdx);
        if (slot < 0) return;
        final NvAndroidComponent comp = r.components().componentAtSlot(slot);
        if (comp instanceof NvAndroidNativeViewComponent && ((NvAndroidNativeViewComponent) comp).watchesChildren()) {
            resyncIfNeeded(r, s, surface, comp, parentId, true, pass);
        }
    }

    private static void resyncIfNeeded(NvSceneRenderer r, SceneReader s, FrameHost surface, NvAndroidComponent comp, int id, boolean isNative, int pass) {
        final int idx = s.resolve(id);
        if (idx <= SceneSemantics.ROOT_INDEX || s.isInline(idx)) return;
        final NvViewNode n = r.node(id);
        if (n == null || n.component != comp || (isNative && n.boundPass != pass)) r.resyncNode(s, surface, idx);
    }

    static void detach(NvViewNode n) {
        if (n.component instanceof NvAndroidNativeViewComponent) {
            ((NvAndroidNativeViewComponent) n.component).unmount(n.view, n.id);
        }
        if (n.ownText != null) { NvViewStyle.detach(n.ownText); n.ownText = null; }
        NvViewStyle.detach(n.view);
    }

    /** Binds {@code component}'s intrinsic leaf measurer onto {@code backend} if supported. */
    static void bindLeafMeasurer(
            NvAndroidComponent component,
            SurfaceBackend backend,
            Context context,
            NvSceneRenderer renderer,
            NativeRuntime.TextMeasurer textMeasurer,
            LeafMeasure.Input scratch) {
        if (component == null || !component.hasLeafMeasurer()) return;
        final Key64 key = component.tableKey();
        if (key == null) return;
        backend.setLeafMeasurer(key, (nodeId, flags, knownW, knownH, availW, availH, availWKind, availHKind,
                padX, padY, borderW, aspect, fontSize, fontWeight, rowWords, textSlab, outWh) -> {
            scratch.set(nodeId, flags, knownW, knownH, availW, availH, availWKind, availHKind,
                    padX, padY, borderW, aspect, fontSize, fontWeight, rowWords, textSlab);
            return component.measureLeaf(context, renderer.density(), renderer.fontScale(), textMeasurer, scratch, outWh);
        });
    }

    /**
     * Binds {@code registry} to {@code backend}: installs every component's leaf measurer and
     * reports the Android Views toolkit with every registered table key to {@code hostEvents} now
     * and whenever a new key is registered, until the returned subscription is closed.
     */
    static SlotRegistry.Subscription bindHost(
            NvAndroidComponentRegistry registry,
            SurfaceBackend backend,
            WindowEvents.Sink hostEvents,
            Context context,
            NvSceneRenderer renderer,
            NativeRuntime.TextMeasurer textMeasurer,
            LeafMeasure.Input scratch) {
        for (NvAndroidComponent comp : registry.allComponents()) {
            bindLeafMeasurer(comp, backend, context, renderer, textMeasurer, scratch);
        }
        return registry.reportHostEnvironment(hostEvents);
    }

    /**
     * Returns {@code true} when the deepest visible {@link View} at {@code (x, y)} (checking
     * hoisted overlays in {@code overlayRoot} before {@code contentRoot}) belongs to a realized
     * native component whose {@link NvAndroidNativeViewComponent#ownsNativePointer} returns
     * {@code true}.
     */
    static boolean ownsNativePointerAt(
            NvSceneRenderer r, ViewGroup overlayRoot, ViewGroup contentRoot, float x, float y) {
        if (r == null) return false;
        View hit = findDeepestChildAt(overlayRoot, x, y);
        if (hit == null) hit = findDeepestChildAt(contentRoot, x, y);
        for (View v = hit; v != null && v != overlayRoot && v != contentRoot; ) {
            final NvViewNode n = r.nodeOfView(v);
            if (n != null) {
                return n.component instanceof NvAndroidNativeViewComponent
                        && ((NvAndroidNativeViewComponent) n.component)
                                .ownsNativePointer(n.view, n.componentSubtag);
            }
            final ViewParent p = v.getParent();
            v = p instanceof View ? (View) p : null;
        }
        return false;
    }

    private static final Matrix HIT_TMP_MATRIX = new Matrix();
    private static final Matrix HIT_INV_MATRIX = new Matrix();
    private static final float[] HIT_FWD_VALUES = new float[9];
    private static final float[] HIT_PT = new float[2];

    private static View findDeepestChildAt(ViewGroup vg, float x, float y) {
        if (vg == null || vg.getVisibility() == View.GONE) return null;
        if (vg.getVisibility() != View.VISIBLE && !(vg instanceof NvBoxViews.BoxFrameLayout)) return null;
        final int count = vg.getChildCount();
        if (count == 0) return null;
        boolean customZ = false;
        for (int i = 0; i < count; i++) {
            if (vg.getChildAt(i).getZ() != 0f) { customZ = true; break; }
        }
        if (!customZ) {
            for (int i = count - 1; i >= 0; i--) {
                final View hit = hitTestChildAt(vg, vg.getChildAt(i), x, y);
                if (hit != null) return hit;
            }
            return null;
        }
        float ceilingZ = Float.POSITIVE_INFINITY;
        int ceilingIdx = count;
        for (int step = 0; step < count; step++) {
            float bestZ = Float.NEGATIVE_INFINITY;
            int bestIdx = -1;
            for (int i = count - 1; i >= 0; i--) {
                final float z = vg.getChildAt(i).getZ();
                if (z > ceilingZ || (z == ceilingZ && i >= ceilingIdx)) continue;
                if (z > bestZ) { bestZ = z; bestIdx = i; }
            }
            if (bestIdx < 0) break;
            ceilingZ = bestZ;
            ceilingIdx = bestIdx;
            final View hit = hitTestChildAt(vg, vg.getChildAt(bestIdx), x, y);
            if (hit != null) return hit;
        }
        return null;
    }

    private static View hitTestChildAt(ViewGroup vg, View child, float x, float y) {
        final int vis = child.getVisibility();
        if (vis == View.GONE || (vis != View.VISIBLE && !(child instanceof NvBoxViews.BoxFrameLayout))) return null;
        if (child instanceof NvBoxViews.BoxFrameLayout && ((NvBoxViews.BoxFrameLayout) child).isBackfaceCulled()) {
            return null;
        }
        if (!NvBoxViews.mapPointToChild(vg, child, x, y, HIT_TMP_MATRIX, HIT_INV_MATRIX, HIT_FWD_VALUES, HIT_PT)) {
            return null;
        }
        final float cx = HIT_PT[0];
        final float cy = HIT_PT[1];
        final boolean inChild = cx >= 0f && cy >= 0f && cx < child.getWidth() && cy < child.getHeight();
        final boolean unclipped = child instanceof NvBoxViews.BoxFrameLayout
                && !((NvBoxViews.BoxFrameLayout) child).clipsOverflow();
        if (!inChild && !unclipped) return null;
        if (child instanceof ViewGroup) {
            final View nested = findDeepestChildAt((ViewGroup) child, cx, cy);
            if (nested != null) return nested;
        }
        return inChild && vis == View.VISIBLE ? child : null;
    }
}
