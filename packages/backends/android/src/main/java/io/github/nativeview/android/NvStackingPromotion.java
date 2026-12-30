package io.github.nativeview.android;

import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;

import io.github.nativeview.android.internal.NvViewNode;
import io.github.nativeview.android.internal.NvViewStyle;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.SceneStacking;
import io.github.nativeview.host.Transform2D;
import io.github.nativeview.host.generated.NvRuntimeAbi;

import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * Host-side CSS 2.1 Appendix E stacking promotion & child-order sorting for Android Views,
 * delegating classification and DFS tree ordering to {@link SceneStacking}.
 */
final class NvStackingPromotion {
    private final Set<Integer> promotedIds = new LinkedHashSet<>();
    private final Map<Integer, List<Integer>> promotedByHost = new HashMap<>();
    private final Set<Integer> stackingCandidateIds = new LinkedHashSet<>();
    private final List<Integer> candidateScratch = new ArrayList<>();
    private final Set<ViewGroup> restackScratch = new HashSet<>();
    private final Set<ViewGroup> pendingRestack = new HashSet<>();
    private final List<View> orderScratch = new ArrayList<>();
    private final SceneStacking.Info infoScratch = new SceneStacking.Info();
    private final Transform2D tfScratch = new Transform2D();
    private final int[] paScratch = new int[NvRuntimeAbi.MAX_TREE_DEPTH];
    private final int[] pbScratch = new int[NvRuntimeAbi.MAX_TREE_DEPTH];
    private boolean rootOrdered;
    private boolean rootOrderedKnown;
    private boolean anyStackingDirtyInSync;

    void beginFrame(SceneReader s, boolean fullSync) {
        final boolean hasStacking = !promotedIds.isEmpty() || !stackingCandidateIds.isEmpty();
        anyStackingDirtyInSync = hasStacking && (fullSync || s.movedCount() > 0 || s.removedCount() > 0);
        pendingRestack.clear();
    }

    void markStructuralChange() {
        if (!promotedIds.isEmpty() || !stackingCandidateIds.isEmpty()) anyStackingDirtyInSync = true;
    }

    private void setPromotedHost(NvViewNode n, int nextHost) {
        final int prevHost = n.stackingHostId;
        if (prevHost == nextHost) return;
        if (prevHost != 0) {
            final List<Integer> prev = promotedByHost.get(prevHost);
            if (prev != null) {
                prev.remove(Integer.valueOf(n.id));
                if (prev.isEmpty()) promotedByHost.remove(prevHost);
            }
        }
        n.stackingHostId = nextHost;
        if (nextHost != 0) {
            promotedIds.add(n.id);
            List<Integer> list = promotedByHost.get(nextHost);
            if (list == null) {
                list = new ArrayList<>(4);
                promotedByHost.put(nextHost, list);
            }
            if (!list.contains(n.id)) list.add(n.id);
        } else {
            promotedIds.remove(n.id);
        }
    }

    void syncRootOrderedContainer(NvSceneRenderer r, SceneReader s, int rootIdx) {
        final boolean nextOrdered = SceneStacking.isOrderedLayoutContainer(s, r.tables(), rootIdx);
        if (!rootOrderedKnown) {
            rootOrderedKnown = true;
            rootOrdered = nextOrdered;
            return;
        }
        if (rootOrdered == nextOrdered) return;
        rootOrdered = nextOrdered;
        anyStackingDirtyInSync = true;
        reclassifyBoxChildren(r, s, rootIdx, 0);
        pendingRestack.add(r.contentRoot());
    }

    void syncOrderedContainer(NvSceneRenderer r, SceneReader s, int parentIdx, NvViewNode parentNode) {
        final boolean nextOrdered = SceneStacking.isOrderedLayoutContainer(s, r.tables(), parentIdx);
        if (!parentNode.orderedContainerKnown) {
            parentNode.orderedContainerKnown = true;
            parentNode.orderedContainer = nextOrdered;
            return;
        }
        if (parentNode.orderedContainer == nextOrdered) return;
        parentNode.orderedContainer = nextOrdered;
        anyStackingDirtyInSync = true;
        reclassifyBoxChildren(r, s, parentIdx, 0);
        if (parentNode.content != null) pendingRestack.add(parentNode.content);
    }

    private void reclassifyBoxChildren(NvSceneRenderer r, SceneReader s, int parentIdx, int depth) {
        if (depth >= s.nodeCapacity()) return;
        final SceneSemantics.Tables t = r.tables();
        for (int k = 0, count = s.childCount(parentIdx); k < count; k++) {
            final int cid = s.childId(parentIdx, k);
            final int cIdx = s.resolve(cid);
            if (cIdx <= SceneSemantics.ROOT_INDEX || !s.isLive(cIdx) || SceneSemantics.isHoisted(s, cIdx)) continue;
            if (s.isInline(cIdx) || SceneSemantics.displayContents(s, cIdx)) {
                reclassifyBoxChildren(r, s, cIdx, depth + 1);
                continue;
            }
            final NvViewNode cn = r.node(cid);
            if (cn != null) noteNode(cn, s, t, cIdx);
        }
    }

    void noteNode(NvViewNode n, SceneReader s, SceneSemantics.Tables t, int idx) {
        SceneStacking.classify(s, t, idx, tfScratch, infoScratch);
        final long nextRank = infoScratch.paintRank();
        final int nextOrder = SceneStacking.layoutOrder(s, t, idx);
        final int nextBarrier = (infoScratch.createsSc ? 1 : 0)
                | (infoScratch.clipsOrScrolls ? 2 : 0)
                | (infoScratch.isPositioned ? 4 : 0)
                | (SceneSemantics.displayNone(s, idx) ? 8 : 0);
        final boolean rankChanged = n.paintRank != nextRank || n.layoutOrder != nextOrder;
        final boolean barrierChanged = n.stackingBarrierBits != nextBarrier;
        n.zIndex = infoScratch.effectiveZ;
        n.paintRank = nextRank;
        n.layoutOrder = nextOrder;
        n.stackingBarrierBits = nextBarrier;
        if (nextRank != 0L) {
            if (stackingCandidateIds.add(n.id) || rankChanged) anyStackingDirtyInSync = true;
        } else {
            stackingCandidateIds.remove(n.id);
            if (n.stackingHostId != 0) anyStackingDirtyInSync = true;
        }
        if (barrierChanged && (!stackingCandidateIds.isEmpty() || !promotedIds.isEmpty())) {
            anyStackingDirtyInSync = true;
        }
        if ((rankChanged || nextRank != 0L || nextOrder != 0) && n.view.getParent() instanceof ViewGroup) {
            pendingRestack.add((ViewGroup) n.view.getParent());
        }
    }

    void forget(NvViewNode n) {
        if (n == null) return;
        NvViewStyle.setLogicalParent(n.view, null);
        if (n.stackingHostId != 0) {
            setPromotedHost(n, 0);
            anyStackingDirtyInSync = true;
        } else {
            promotedIds.remove(n.id);
        }
        if (stackingCandidateIds.remove(n.id)) anyStackingDirtyInSync = true;
        markStructuralChange();
    }

    void clear() {
        promotedIds.clear();
        promotedByHost.clear();
        stackingCandidateIds.clear();
        pendingRestack.clear();
        rootOrdered = false;
        rootOrderedKnown = false;
        anyStackingDirtyInSync = false;
    }

    boolean hasPromoted() { return !promotedIds.isEmpty(); }

    void appendPromotedForHost(NvSceneRenderer r, int hostId, List<View> desired) {
        if (hostId == 0 || promotedByHost.isEmpty()) return;
        final List<Integer> list = promotedByHost.get(hostId);
        if (list == null || list.isEmpty()) return;
        for (int i = 0; i < list.size(); i++) {
            final NvViewNode pn = r.node(list.get(i));
            if (pn != null && !pn.hostedElsewhere && pn.stackingHostId == hostId) desired.add(pn.view);
        }
    }

    void sortDesiredChildren(NvSceneRenderer r, SceneReader s, List<View> desired) {
        if (desired.size() < 2) return;
        boolean needsSort = !promotedIds.isEmpty();
        if (!needsSort) {
            for (int i = 0; i < desired.size(); i++) {
                final NvViewNode n = r.nodeOfView(desired.get(i));
                if (n != null && (n.paintRank != 0L || n.layoutOrder != 0)) {
                    needsSort = true;
                    break;
                }
            }
        }
        if (!needsSort) return;
        Collections.sort(desired, (va, vb) -> compareManagedViews(r, s, va, vb));
    }

    void reconcile(NvSceneRenderer r, SceneReader s) {
        if (!anyStackingDirtyInSync && pendingRestack.isEmpty()) return;
        restackScratch.clear();
        restackScratch.addAll(pendingRestack);
        pendingRestack.clear();

        if (anyStackingDirtyInSync && (!promotedIds.isEmpty() || !stackingCandidateIds.isEmpty())) {
            final SceneSemantics.Tables tables = r.tables();
            final float density = r.density();
            candidateScratch.clear();
            candidateScratch.addAll(stackingCandidateIds);
            for (int pid : promotedIds) {
                if (!stackingCandidateIds.contains(pid)) candidateScratch.add(pid);
            }

            for (int k = 0; k < candidateScratch.size(); k++) {
                final int nid = candidateScratch.get(k);
                final NvViewNode n = r.node(nid);
                final int idx = s.resolve(nid);
                final boolean valid = n != null && !n.hostedElsewhere && idx > SceneSemantics.ROOT_INDEX
                        && s.isLive(idx) && !SceneSemantics.isHoisted(s, idx);
                if (!valid) {
                    if (n != null) {
                        NvViewStyle.setLogicalParent(n.view, null);
                        setPromotedHost(n, 0);
                    } else {
                        promotedIds.remove(nid);
                    }
                    stackingCandidateIds.remove(nid);
                    continue;
                }
                SceneStacking.classify(s, tables, idx, tfScratch, infoScratch);
                final long freshRank = infoScratch.paintRank();
                final int freshOrder = SceneStacking.layoutOrder(s, tables, idx);
                if (n.paintRank != freshRank || n.layoutOrder != freshOrder) {
                    n.zIndex = infoScratch.effectiveZ;
                    n.paintRank = freshRank;
                    n.layoutOrder = freshOrder;
                    if (n.view.getParent() instanceof ViewGroup) restackScratch.add((ViewGroup) n.view.getParent());
                }
                if (freshRank == 0L) stackingCandidateIds.remove(nid);

                final int targetHost = SceneStacking.resolveStackingHostParent(
                        s, tables, idx, ancIdx -> ancestorPolicy(r, s, ancIdx), tfScratch, infoScratch);
                final int prevHost = n.stackingHostId;
                final int parentIdx = SceneSemantics.boxParentIndex(s, idx);
                final int parentId = parentIdx > 0 ? s.nodeId(parentIdx) : 0;
                n.sceneParentId = parentId;

                if (targetHost != prevHost) {
                    if (n.view.getParent() instanceof ViewGroup) restackScratch.add((ViewGroup) n.view.getParent());
                    if (prevHost != 0) {
                        final int prevHostIdx = s.resolve(prevHost);
                        if (prevHostIdx > SceneSemantics.ROOT_INDEX) r.markEnclosingScrollLayoutDirty(s, prevHostIdx);
                    } else if (parentIdx > SceneSemantics.ROOT_INDEX) {
                        r.markEnclosingScrollLayoutDirty(s, parentIdx);
                    }
                    setPromotedHost(n, targetHost);
                    if (targetHost != 0) {
                        final ViewGroup dst = containerForHost(r, s, targetHost);
                        NvViewStyle.setLogicalParent(n.view, logicalParentView(r, s, parentIdx));
                        updatePromotedOrigin(r, s, n, idx, targetHost);
                        if (n.view.getParent() != dst) {
                            NvViewStyle.detach(n.view);
                            dst.addView(n.view);
                        }
                        applyMargins(n, n.promotedX, n.promotedY, density);
                        restackScratch.add(dst);
                        final int hostIdx = s.resolve(targetHost);
                        if (hostIdx > SceneSemantics.ROOT_INDEX) r.markEnclosingScrollLayoutDirty(s, hostIdx);
                    } else {
                        NvViewStyle.setLogicalParent(n.view, null);
                        final ViewGroup dst = containerForHost(r, s, parentId);
                        final boolean parentIsRoot = parentIdx <= 0 || parentIdx == SceneSemantics.ROOT_INDEX;
                        n.x = SceneSemantics.finite(s.x(idx) - (parentIsRoot ? 0f : s.x(parentIdx)), 0f);
                        n.y = SceneSemantics.finite(s.y(idx) - (parentIsRoot ? 0f : s.y(parentIdx)), 0f);
                        if (n.view.getParent() != dst) {
                            NvViewStyle.detach(n.view);
                            dst.addView(n.view);
                        }
                        final NvViewNode pn = parentId != 0 ? r.node(parentId) : null;
                        final float rtlShift = pn != null && pn.kind == SceneSemantics.Kind.SCROLL ? pn.rtlOriginShiftDp : 0f;
                        applyMargins(n, n.x + rtlShift, n.y, density);
                        restackScratch.add(dst);
                        if (parentIdx > SceneSemantics.ROOT_INDEX) r.markEnclosingScrollLayoutDirty(s, parentIdx);
                    }
                } else if (targetHost != 0) {
                    final ViewGroup dst = containerForHost(r, s, targetHost);
                    NvViewStyle.setLogicalParent(n.view, logicalParentView(r, s, parentIdx));
                    updatePromotedOrigin(r, s, n, idx, targetHost);
                    boolean changed = false;
                    if (n.view.getParent() != dst) {
                        NvViewStyle.detach(n.view);
                        dst.addView(n.view);
                        restackScratch.add(dst);
                        changed = true;
                    }
                    if (applyMargins(n, n.promotedX, n.promotedY, density)) changed = true;
                    if (changed) {
                        final int hostIdx = s.resolve(targetHost);
                        if (hostIdx > SceneSemantics.ROOT_INDEX) r.markEnclosingScrollLayoutDirty(s, hostIdx);
                    }
                }
            }
        }

        for (ViewGroup container : restackScratch) {
            if (restackContainer(r, s, container)) {
                final NvViewNode cn = r.nodeOfView(container);
                if (cn != null) {
                    final int cIdx = s.resolve(cn.id);
                    if (cIdx > SceneSemantics.ROOT_INDEX) r.markEnclosingScrollLayoutDirty(s, cIdx);
                } else if (container.getParent() instanceof View) {
                    final int nid = r.nodeIdOf((View) container.getParent());
                    final int cIdx = nid != 0 ? s.resolve(nid) : -1;
                    if (cIdx > SceneSemantics.ROOT_INDEX) r.markEnclosingScrollLayoutDirty(s, cIdx);
                }
            }
        }
        restackScratch.clear();
    }

    private static int ancestorPolicy(NvSceneRenderer r, SceneReader s, int ancIdx) {
        final NvViewNode an = r.node(s.nodeId(ancIdx));
        if (an == null || an.content == null || an.hostedElsewhere || SceneSemantics.displayNone(s, ancIdx)) {
            return SceneStacking.ANCESTOR_ABORT;
        }
        if (an.component instanceof NvAndroidNativeViewComponent) {
            // Native component with a hostable child container (e.g. `nv.glass`): host boundary.
            return SceneStacking.ANCESTOR_STOP_AT_HOST;
        }
        if (an.component instanceof NvAndroidPaintComponent) {
            return ((NvAndroidPaintComponent) an.component).paintLayer() == NvPaintLayer.FOREGROUND
                    ? SceneStacking.ANCESTOR_STOP_AT_HOST
                    : SceneStacking.ANCESTOR_PASS_THROUGH;
        }
        return an.kind == SceneSemantics.Kind.SCROLL
                ? SceneStacking.ANCESTOR_STOP_AT_HOST
                : SceneStacking.ANCESTOR_PASS_THROUGH;
    }

    private static View logicalParentView(NvSceneRenderer r, SceneReader s, int parentIdx) {
        if (parentIdx <= 0 || parentIdx == SceneSemantics.ROOT_INDEX) return r.contentRoot();
        final NvViewNode pn = r.node(s.nodeId(parentIdx));
        return pn != null ? pn.view : r.contentRoot();
    }

    private static ViewGroup containerForHost(NvSceneRenderer r, SceneReader s, int hostId) {
        if (hostId == 0 || hostId == s.nodeId(SceneSemantics.ROOT_INDEX)) return r.contentRoot();
        final NvViewNode hn = r.node(hostId);
        return hn != null && hn.content != null ? hn.content : r.contentRoot();
    }

    void updatePromotedOrigin(NvSceneRenderer r, SceneReader s, NvViewNode n, int idx, int hostId) {
        final int hostIdx = s.resolve(hostId);
        if (hostIdx <= 0) {
            n.promotedX = n.x;
            n.promotedY = n.y;
            return;
        }
        final boolean hostIsRoot = hostIdx == SceneSemantics.ROOT_INDEX;
        final float hx = hostIsRoot ? 0f : s.x(hostIdx);
        final float hy = hostIsRoot ? 0f : s.y(hostIdx);
        final NvViewNode hn = hostIsRoot ? null : r.node(hostId);
        final float rtlShift = hn != null && hn.kind == SceneSemantics.Kind.SCROLL ? hn.rtlOriginShiftDp : 0f;
        n.promotedX = SceneSemantics.finite(s.x(idx) - hx + rtlShift, 0f);
        n.promotedY = SceneSemantics.finite(s.y(idx) - hy, 0f);
    }

    private static boolean applyMargins(NvViewNode n, float xDp, float yDp, float density) {
        final int leftPx = NvViewStyle.px(xDp, density);
        final int topPx = NvViewStyle.px(yDp, density);
        final int wPx = NvViewStyle.px(Math.max(0f, n.w), density);
        final int hPx = NvViewStyle.px(Math.max(0f, n.h), density);
        final ViewGroup.LayoutParams cur = n.view.getLayoutParams();
        final FrameLayout.LayoutParams lp = cur instanceof FrameLayout.LayoutParams
                ? (FrameLayout.LayoutParams) cur : new FrameLayout.LayoutParams(wPx, hPx);
        if (lp.leftMargin == leftPx && lp.topMargin == topPx && lp.width == wPx && lp.height == hPx) return false;
        lp.leftMargin = leftPx;
        lp.topMargin = topPx;
        lp.width = wPx;
        lp.height = hPx;
        lp.gravity = Gravity.TOP | Gravity.START;
        n.view.setLayoutParams(lp);
        return true;
    }

    private boolean restackContainer(NvSceneRenderer r, SceneReader s, ViewGroup container) {
        final int count = container.getChildCount();
        if (count < 2) return false;
        orderScratch.clear();
        for (int i = 0; i < count; i++) orderScratch.add(container.getChildAt(i));
        Collections.sort(orderScratch, (va, vb) -> compareManagedViews(r, s, va, vb));
        return NvViewStyle.reorderChildrenNonDestructive(container, orderScratch);
    }

    private int compareManagedViews(NvSceneRenderer r, SceneReader s, View va, View vb) {
        final NvViewNode na = r.nodeOfView(va);
        final NvViewNode nb = r.nodeOfView(vb);
        // `ownText` (na == null) sits strictly after negative z-index children (`paintRank < 0`)
        // and before static/positive children (`paintRank >= 0`), so negative-z children paint
        // behind ownText while MATCH_PARENT selectable ownText never steals touches from static children.
        final long ra = na != null ? na.paintRank : 0L;
        final long rb = nb != null ? nb.paintRank : 0L;
        if (ra != rb) return Long.compare(ra, rb);
        final int ba = na != null ? 0 : -1;
        final int bb = nb != null ? 0 : -1;
        if (ba != bb) return Integer.compare(ba, bb);
        if (na == null) return 0;
        return SceneStacking.compareSceneTreeOrder(s, r.tables(), na.id, nb.id, paScratch, pbScratch);
    }
}
