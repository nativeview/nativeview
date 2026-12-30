package io.github.nativeview.android;

import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.widget.FrameLayout;
import android.widget.OverScroller;

import io.github.nativeview.android.internal.NvBoxViews;
import io.github.nativeview.android.internal.NvViewNode;
import io.github.nativeview.android.internal.NvViewStyle;
import io.github.nativeview.android.internal.NvWindowInsetsBridge;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.SceneSemantics.Kind;
import io.github.nativeview.host.SceneSemantics.Tables;
import io.github.nativeview.host.ScrollSnap;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.util.ArrayList;
import java.util.List;

/**
 * Scroll container creation, runtime scroll-offset sync, user-scroll / paging-snap dispatch,
 * and scroll-content sizing extracted from {@link NvSceneRenderer}.
 */
final class NvScrollSync {
    /** Scroll nodes whose applied runtime offset is non-zero (reset when they leave `scroll_offsets`). */
    private final List<NvViewNode> scrolled = new ArrayList<>();
    /** Scroll nodes whose content box must be re-sized this frame (once each, after placing). */
    private final List<NvViewNode> sizeScrolls = new ArrayList<>();
    /** Scroll nodes whose content subtree changed this frame and needs immediate layout if laid out. */
    private final List<NvViewNode> layoutScrolls = new ArrayList<>();
    /** RTL (or direction-flipped) scrollers whose physical scroll origin must be reconciled after sizing. */
    private final List<NvViewNode> rtlReconcile = new ArrayList<>();
    private final float[] prepareRect = new float[4];
    private final NvStickyOffset sticky = new NvStickyOffset();

    void clear() {
        scrolled.clear();
        sizeScrolls.clear();
        layoutScrolls.clear();
        rtlReconcile.clear();
        sticky.clear();
    }

    void clearPendingFrameQueues() {
        sizeScrolls.clear();
        layoutScrolls.clear();
        rtlReconcile.clear();
    }

    void remove(NvViewNode n) {
        disarmPendingScroll(n);
        sticky.remove(n);
        scrolled.remove(n);
        sizeScrolls.remove(n);
        layoutScrolls.remove(n);
        rtlReconcile.remove(n);
    }

    void disarmPendingScroll(NvViewNode n) {
        if (n.pendingScrollListener != null) {
            final View target = n.pendingScrollView != null ? n.pendingScrollView : n.view;
            target.removeOnLayoutChangeListener(n.pendingScrollListener);
            n.pendingScrollListener = null;
            n.pendingScrollView = null;
        }
    }

    /** Scroll container for `nv.scroll.axes` (`VERTICAL`, `HORIZONTAL`, `BOTH`, or clipping `NONE`). */
    NvViewNode createScroll(NvSceneRenderer r, int id, int axes, FrameHost surface) {
        final FrameLayout content = r.prealloc().acquireBox(r.context());
        final ViewGroup[] views = NvBoxViews.buildScrollViews(r.context(), r.prealloc(), axes, content);
        final ViewGroup outer = views[0], across = views[1], down = views[2];
        final NvViewNode node = new NvViewNode(id, Kind.SCROLL, outer, content, axes);
        if (down != null) listen(r, down, node, content, across, down, surface, axes != NvTables.Values.ScrollAxes.HORIZONTAL);
        if (across != null && across != down) listen(r, across, node, content, across, down, surface, false);
        return node;
    }

    /**
     * Runtime / app scroll positions (`scroll_offsets`, O(scrolled containers)): scroll-to and
     * restore reach the views; a user scroll already synced through `scrollBy` is a no-op here.
     */
    void applyScrollOffsets(NvSceneRenderer r, SceneReader s) {
        for (int k = scrolled.size() - 1; k >= 0; k--) {
            final NvViewNode n = scrolled.get(k);
            if (s.scrollIndexOf(n.id) < 0) scrollTo(r, n, 0f, 0f);
        }
        scrolled.clear();
        for (int k = 0; k < s.scrollCount(); k++) {
            final NvViewNode n = r.node(s.scrollNodeId(k));
            if (n == null || n.kind != Kind.SCROLL) continue;
            final int idx = s.resolve(n.id);
            if (idx > 0) n.isRtl = s.facts().layoutDirectionAt(idx) == NvRuntimeAbi.LAYOUT_DIR_RTL;
            scrollTo(r, n, s.scrollX(n.id), s.scrollY(n.id));
            if (n.scrollX != 0f || n.scrollY != 0f) scrolled.add(n);
        }
        for (int k = 0; k < rtlReconcile.size(); k++) {
            final NvViewNode n = rtlReconcile.get(k);
            if (r.node(n.id) != n || n.kind != Kind.SCROLL) continue;
            final float lx = s.scrollIndexOf(n.id) >= 0 ? s.scrollX(n.id) : n.scrollX;
            final float ly = s.scrollIndexOf(n.id) >= 0 ? s.scrollY(n.id) : n.scrollY;
            scrollTo(r, n, lx, ly);
        }
        rtlReconcile.clear();
        sticky.sync(r, s);
    }

    /**
     * Shows runtime offset {@code (x, y)}. A view not laid out yet (new, or its content box just
     * re-sized) would clamp it against stale bounds, so it is applied after the next layout
     * instead; either way the scroll it causes is not user input.
     */
    private void scrollTo(NvSceneRenderer r, NvViewNode n, float x, float y) {
        final float density = r.density();
        final boolean changed = NvViewStyle.scrollPositionDiffers(n, x, y, density);
        if (changed && NvBoxViews.isUserScrollActive(n.view) && n.hasUserScrollRange) {
            // Rust echoes our own in-flight `surface.scrollBy` deltas asynchronously; never let a
            // stale echo inside the active gesture range cancel `NvScrollSettleHelper` or abort an
            // in-flight `smoothScrollTo` / `OverScroller` animation.
            final float eps = 2.0f;
            if (x >= n.userScrollMinX - eps && x <= n.userScrollMaxX + eps
                    && y >= n.userScrollMinY - eps && y <= n.userScrollMaxY + eps) {
                n.scrollX = x;
                n.scrollY = y;
                return;
            }
        }
        n.scrollX = x;
        n.scrollY = y;
        if (!changed) {
            disarmPendingScroll(n);
            return;
        }
        n.hasUserScrollRange = false;
        n.flingSnapped = false;
        NvBoxViews.cancelScrollSettle(n.view);
        final View outer = n.view;
        final View across = NvViewStyle.horizontalScrollView(n);
        final boolean outerReady = outer.isLaidOut() && outerSizeMatches(outer);
        final boolean acrossReady = across == null || across == outer
                || (across.isLaidOut() && !across.isLayoutRequested() && acrossSizeMatches(n, across));
        final boolean contentReady = n.content == null || (n.content.isLaidOut() && !n.content.isLayoutRequested() && contentSizeMatches(n));
        final boolean contentLaidOutThisPass =
                n.layoutPass == r.pass() && n.content != null && !n.content.isLayoutRequested() && outerReady;
        if (outerReady && acrossReady && (contentReady || contentLaidOutThisPass) && (!outer.isLayoutRequested() || contentLaidOutThisPass)) {
            disarmPendingScroll(n);
            showScroll(r, n);
            return;
        }
        final View target = !outerReady ? outer : (!acrossReady && across != null ? across : (n.content != null ? n.content : outer));
        if (n.pendingScrollListener != null && n.pendingScrollView == target) return;
        disarmPendingScroll(n);
        final View.OnLayoutChangeListener listener = new View.OnLayoutChangeListener() {
            @Override
            public void onLayoutChange(View v, int l, int t, int bRight, int b, int ol, int ot, int or, int ob) {
                v.removeOnLayoutChangeListener(this);
                if (n.pendingScrollListener == this) {
                    n.pendingScrollListener = null;
                    n.pendingScrollView = null;
                }
                if (r.node(n.id) != n) return;  // dropped meanwhile
                r.quietly(() -> showScroll(r, n));
            }
        };
        n.pendingScrollListener = listener;
        n.pendingScrollView = target;
        target.addOnLayoutChangeListener(listener);
    }

    /**
     * Every axis setting scrolls programmatically: `NONE` is a clipping frame ({@code overflow:
     * hidden}), which a plain {@link View#scrollTo} shifts like a scroll-to on the web.
     */
    private void showScroll(NvSceneRenderer r, NvViewNode n) {
        final float density = r.density();
        final View outer = n.view;
        if (n.axes == NvTables.Values.ScrollAxes.BOTH) {
            outer.scrollTo(0, NvViewStyle.px(n.scrollY, density));
            final View inner = NvViewStyle.horizontalScrollView(n);
            if (inner != null) inner.scrollTo(NvViewStyle.coreToNativeXPx(n, inner, n.scrollX, density), 0);
        } else {
            outer.scrollTo(NvViewStyle.coreToNativeXPx(n, outer, n.scrollX, density), NvViewStyle.px(n.scrollY, density));
        }
        sticky.onScroll(r, n.id, n.scrollX, n.scrollY);
    }

    private void listen(
            NvSceneRenderer r, View scroller, NvViewNode node, FrameLayout content,
            View across, View down, FrameHost surface, boolean vertical) {
        // While a scroll view animates, Android tells every step twice: `computeScroll` does it after
        // `onOverScrolled`. Counted twice, the runtime runs ahead and takes the view along.
        final int[] told = new int[4];
        scroller.setOnScrollChangeListener((v, x, y, oldX, oldY) -> {
            final boolean isNew = x != told[0] || y != told[1] || oldX != told[2] || oldY != told[3];
            told[0] = x;
            told[1] = y;
            told[2] = oldX;
            told[3] = oldY;
            if (!isNew || r.reconciling() || (x == oldX && y == oldY)) return;  // content resizes clamp scroll too
            r.markNativeScrollClaimed();
            if (scroller instanceof NvBoxViews.ScrollSettleTarget) ((NvBoxViews.ScrollSettleTarget) scroller).notifyUserScrollChanged();
            final float density = r.density();
            final float cx = across != null ? NvViewStyle.nativeToCoreXDp(node, across, across.getScrollX(), density) : 0f;
            final float cy = down != null ? down.getScrollY() / density : 0f;
            sticky.onScroll(r, node.id, cx, cy);
            final float prevX = cx - (x - oldX) / density, prevY = cy - (y - oldY) / density;
            if (!node.hasUserScrollRange) {
                node.hasUserScrollRange = true;
                node.userScrollMinX = Math.min(prevX, cx);
                node.userScrollMaxX = Math.max(prevX, cx);
                node.userScrollMinY = Math.min(prevY, cy);
                node.userScrollMaxY = Math.max(prevY, cy);
            } else {
                node.userScrollMinX = Math.min(node.userScrollMinX, Math.min(prevX, cx));
                node.userScrollMaxX = Math.max(node.userScrollMaxX, Math.max(prevX, cx));
                node.userScrollMinY = Math.min(node.userScrollMinY, Math.min(prevY, cy));
                node.userScrollMaxY = Math.max(node.userScrollMaxY, Math.max(prevY, cy));
            }
            surface.scrollBy(node.id, (x - oldX) / density, (y - oldY) / density);
            surface.send(ev -> ev.scroll(node.id, NvSceneRenderer.now(), cx, cy,
                    content.getWidth() / density, content.getHeight() / density));
        });
        if (scroller instanceof NvBoxViews.ScrollSettleTarget) {
            final NvBoxViews.ScrollSettleTarget target = (NvBoxViews.ScrollSettleTarget) scroller;
            target.setOnUserScrollSettled(() -> onUserScrollSettled(r, node, across, down, surface));
            target.setOnFling(vel -> onUserFling(r, node, across, down, surface, vertical, vel));
            target.setFlingSnapTarget(vel -> resolveFlingSnapPx(r, node, scroller, across, down, surface, vertical, vel));
            target.setOnNativeScrollIntercepted(r::markNativeScrollClaimed);
            final NvWindowInsetsBridge.InteractiveImeDrag imeDrag = new NvWindowInsetsBridge.InteractiveImeDrag(scroller);
            target.setDragCallbacks(new NvBoxViews.DragCallbacks() {
                @Override public void onDragBegin() {
                    if (r.reconciling() || r.node(node.id) != node || r.isSubtreeDisabled(node.view)) return;
                    final float d = r.density();
                    node.dragStartScrollX = across != null ? NvViewStyle.nativeToCoreXDp(node, across, across.getScrollX(), d) : 0f;
                    node.dragStartScrollY = down != null ? down.getScrollY() / d : 0f;
                    if (node.keyboardDismissMode == NvTables.Values.KeyboardDismissMode.ON_DRAG) {
                        NvWindowInsetsBridge.hideSoftInput(scroller);
                    } else if (node.keyboardDismissMode == NvTables.Values.KeyboardDismissMode.INTERACTIVE) {
                        imeDrag.begin();
                    }
                }
                @Override public void onDragMove(float dyPx) {
                    if (node.keyboardDismissMode == NvTables.Values.KeyboardDismissMode.INTERACTIVE) {
                        imeDrag.onDragMove(dyPx);
                    }
                }
                @Override public void onDragEnd() {
                    imeDrag.end();
                }
            });
        }
    }

    private void onUserFling(
            NvSceneRenderer r, NvViewNode n, View across, View down, FrameHost surface, boolean vertical, int velocityPx) {
        if (velocityPx == 0 || r.reconciling() || r.node(n.id) != n || !n.wantsScrollPrepare || r.isSubtreeDisabled(n.view)) return;
        final float density = r.density();
        final float vpW = across != null && across.getWidth() > 0 ? across.getWidth() / density : n.w;
        final float vpH = down != null && down.getHeight() > 0 ? down.getHeight() / density : n.h;
        final float cw = Math.max(vpW, n.content.getWidth() / density);
        final float ch = Math.max(vpH, n.content.getHeight() / density);
        final float ox = across != null ? NvViewStyle.nativeToCoreXDp(n, across, across.getScrollX(), density) : 0f;
        final float oy = down != null ? down.getScrollY() / density : 0f;
        final float velDp = velocityPx / density;
        if (SceneSemantics.scrollPrepareRect(ox, oy, vpW, vpH, cw, ch, vertical ? 0f : velDp, vertical ? velDp : 0f, prepareRect)) {
            final float rx = prepareRect[0], ry = prepareRect[1], rw = prepareRect[2], rh = prepareRect[3];
            surface.send(ev -> ev.scrollPrepare(n.id, NvSceneRenderer.now(), rx, ry, rw, rh));
        }
    }

    /** What {@code n} snaps to now, or {@code null} without a snap axis. */
    private static ScrollSnap.Config snapConfig(NvViewNode n, FrameHost surface) {
        if (n.scrollSnapAxis == NvTables.Values.ScrollSnapAxis.NONE) return null;
        return surface.readScene(s -> ScrollSnap.of(s, n.id));
    }

    private int resolveFlingSnapPx(
            NvSceneRenderer r, NvViewNode n, View scroller, View across, View down, FrameHost surface, boolean vertical,
            int velocityPx) {
        if (r.reconciling() || r.node(n.id) != n || r.isSubtreeDisabled(n.view)) return -1;
        final ScrollSnap.Config cfg = snapConfig(n, surface);
        if (cfg == null || (vertical ? !cfg.snapsY() : !cfg.snapsX())) return -1;
        final float density = r.density();
        final float vpW = across != null && across.getWidth() > 0 ? across.getWidth() / density : n.w;
        final float vpH = down != null && down.getHeight() > 0 ? down.getHeight() / density : n.h;
        final float cw = Math.max(vpW, n.content.getWidth() / density);
        final float ch = Math.max(vpH, n.content.getHeight() / density);
        final float vp = vertical ? vpH : vpW;
        final float maxDp = Math.max(0f, (vertical ? ch : cw) - vp);
        if (vp <= 0f || maxDp <= 0.5f) return -1;
        final int curPx = vertical ? (down != null ? down.getScrollY() : 0) : (across != null ? across.getScrollX() : 0);
        final int maxPx = Math.max(0, Math.round(maxDp * density));
        final OverScroller probe = new OverScroller(scroller.getContext());
        if (vertical) {
            probe.fling(0, curPx, 0, velocityPx, 0, 0, 0, maxPx);
        } else {
            probe.fling(curPx, 0, velocityPx, 0, 0, maxPx, 0, 0);
        }
        final int projectedPx = vertical ? probe.getFinalY() : probe.getFinalX();
        probe.abortAnimation();
        final boolean rtlX = !vertical && n.isRtl;
        final float curDp = rtlX ? (curPx - maxPx) / density : curPx / density;
        final float projDp = rtlX ? (projectedPx - maxPx) / density : projectedPx / density;
        final float minOff = rtlX ? -maxDp : 0f;
        final float maxOff = rtlX ? 0f : maxDp;
        final ScrollSnap.AxisResult res = ScrollSnap.resolveAxis(
                cfg, !vertical, curDp, projDp, velocityPx / density, vp, minOff, maxOff, false);
        if (res == null) {
            n.flingSnapped = false;
            return -1;
        }
        n.flingSnapped = true;
        final int targetPx = rtlX ? maxPx + Math.round(res.offset * density) : Math.round(res.offset * density);
        return Math.max(0, Math.min(maxPx, targetPx));
    }

    private void onUserScrollSettled(NvSceneRenderer r, NvViewNode n, View across, View down, FrameHost surface) {
        final boolean wasFlingSnapped = n.flingSnapped;
        n.flingSnapped = false;
        n.hasUserScrollRange = false;
        if (r.reconciling() || r.node(n.id) != n || !n.hasScrollSnap() || r.isSubtreeDisabled(n.view)) return;
        final float density = r.density();
        final float vpW = across != null && across.getWidth() > 0 ? across.getWidth() / density : n.w;
        final float vpH = down != null && down.getHeight() > 0 ? down.getHeight() / density : n.h;
        final float cw = Math.max(vpW, n.content.getWidth() / density), ch = Math.max(vpH, n.content.getHeight() / density);
        final float cx = across != null ? NvViewStyle.nativeToCoreXDp(n, across, across.getScrollX(), density) : 0f, cy = down != null ? down.getScrollY() / density : 0f;
        final ScrollSnap.Config cfg = snapConfig(n, surface);
        final ScrollSnap.Result snap = ScrollSnap.resolve2D(
                cfg, n.axes, n.scrollPaging,
                cx, cy, cx, cy, 0f, 0f,
                vpW, vpH, cw, ch, wasFlingSnapped, n.isRtl);
        final float sx = snap.x, sy = snap.y;
        if (Math.abs(sx - cx) > 0.5f || Math.abs(sy - cy) > 0.5f) {
            r.quietly(() -> { n.scrollX = sx; n.scrollY = sy; showScroll(r, n); });
            surface.scrollBy(n.id, sx - cx, sy - cy);
            surface.send(ev -> ev.scroll(n.id, NvSceneRenderer.now(), sx, sy, cw, ch));
        }
        final boolean activeSnap = n.scrollPaging || (cfg != null && snap.snapped());
        if (activeSnap && n.wantsScrollSnap && r.node(n.id) == n && !r.isSubtreeDisabled(n.view))
            surface.send(ev -> ev.scrollSnap(n.id, NvSceneRenderer.now(), sx, sy, cw, ch, snap.itemIndexPlusOne));
    }

    void sizeScrollOnce(NvViewNode n, int pass) {
        if (n.sizedPass != pass) {
            n.sizedPass = pass;
            sizeScrolls.add(n);
        }
    }

    void markLayoutDirty(NvViewNode n, int pass) {
        if (n.layoutPass != pass) {
            n.layoutPass = pass;
            layoutScrolls.add(n);
        }
    }

    /** Sizes each queued scroll content box once: O(children) per container, not per moved child. */
    void sizeScrollContents(NvSceneRenderer r, SceneReader s, Tables t, float density, int pass) {
        try {
            for (int k = 0; k < sizeScrolls.size(); k++) {
                final NvViewNode n = sizeScrolls.get(k);
                final int i = s.resolve(n.id);
                if (i > 0) {
                    final boolean wasRtl = n.isRtl;
                    final int vpW = NvViewStyle.px(Math.max(0f, SceneSemantics.finite(s.width(i), 0f)), density);
                    final boolean vpChanged = n.lastScrollViewportWidthPx != vpW;
                    n.lastScrollViewportWidthPx = vpW;
                    final boolean resized = sizeScrollContent(r, s, i, n, density);
                    if (resized) markLayoutDirty(n, pass);
                    if ((n.isRtl && (resized || vpChanged || !wasRtl)) || (wasRtl && !n.isRtl)) {
                        rtlReconcile.add(n);
                    }
                }
            }
        } finally {
            sizeScrolls.clear();
        }
    }

    /**
     * Synchronously measures and lays out updated scroll content subtrees whose outer view is
     * already laid out. Prevents 1-frame blanking when {@code ScrollView.computeScroll()} fires
     * inside {@code ViewGroup.drawChild()} and mounts or repositions virtualized rows mid-draw.
     */
    void layoutUpdatedScrollContents(NvSceneRenderer r) {
        if (layoutScrolls.isEmpty()) return;
        try {
            final int pass = r.pass();
            for (int k = 0; k < layoutScrolls.size(); k++) {
                final NvViewNode n = layoutScrolls.get(k);
                if (r.node(n.id) != n || n.kind != Kind.SCROLL || n.content == null) continue;
                if (hasDirtyAncestorScroll(r, n, pass)) continue;
                final View outer = n.view;
                if (!outer.isLaidOut() || outer.getWidth() <= 0 || outer.getHeight() <= 0 || !outerSizeMatches(outer)) {
                    continue;
                }
                final int outerW = outer.getWidth() - outer.getPaddingLeft() - outer.getPaddingRight();
                final int outerH = outer.getHeight() - outer.getPaddingTop() - outer.getPaddingBottom();
                if (outerW <= 0 || outerH <= 0) continue;
                final ViewGroup.LayoutParams clp = n.content.getLayoutParams();
                final int cw = clp != null && clp.width >= 0 ? clp.width : Math.max(outerW, n.content.getWidth());
                final int ch = clp != null && clp.height >= 0 ? clp.height : Math.max(outerH, n.content.getHeight());
                if (cw <= 0 || ch <= 0) continue;
                if (n.axes == NvTables.Values.ScrollAxes.BOTH && outer instanceof ViewGroup && ((ViewGroup) outer).getChildCount() > 0) {
                    final View inner = ((ViewGroup) outer).getChildAt(0);
                    inner.forceLayout();
                    inner.measure(
                            View.MeasureSpec.makeMeasureSpec(outerW, View.MeasureSpec.EXACTLY),
                            View.MeasureSpec.makeMeasureSpec(ch, View.MeasureSpec.EXACTLY));
                    final int il = outer.getPaddingLeft(), it = outer.getPaddingTop();
                    inner.layout(il, it, il + outerW, it + ch);
                    if (n.content.getWidth() != cw || n.content.getHeight() != ch || n.content.isLayoutRequested()) {
                        layoutContentBox(n.content, 0, 0, cw, ch);
                    }
                } else {
                    layoutContentBox(n.content, outer.getPaddingLeft(), outer.getPaddingTop(), cw, ch);
                }
            }
        } finally {
            layoutScrolls.clear();
        }
    }

    private static void layoutContentBox(View content, int left, int top, int width, int height) {
        content.forceLayout();
        content.measure(
                View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY));
        content.layout(left, top, left + width, top + height);
    }

    private static boolean outerSizeMatches(View outer) {
        final ViewGroup.LayoutParams lp = outer.getLayoutParams();
        if (lp == null) return true;
        return (lp.width < 0 || lp.width == outer.getWidth())
                && (lp.height < 0 || lp.height == outer.getHeight());
    }

    private static boolean acrossSizeMatches(NvViewNode n, View across) {
        final ViewGroup.LayoutParams olp = n.view != null ? n.view.getLayoutParams() : null;
        if (olp == null || olp.width < 0) return true;
        final int expectedW = Math.max(0, olp.width - n.view.getPaddingLeft() - n.view.getPaddingRight());
        return across.getWidth() == expectedW;
    }

    private static boolean contentSizeMatches(NvViewNode n) {
        if (n.content == null) return true;
        final ViewGroup.LayoutParams clp = n.content.getLayoutParams();
        if (clp == null) return true;
        return (clp.width < 0 || clp.width == n.content.getWidth())
                && (clp.height < 0 || clp.height == n.content.getHeight());
    }

    private static boolean hasDirtyAncestorScroll(NvSceneRenderer r, NvViewNode n, int pass) {
        for (ViewParent p = n.view.getParent(); p instanceof View; p = p.getParent()) {
            final NvViewNode anc = r.nodeOfView((View) p);
            if (anc != null && anc.kind == Kind.SCROLL && anc.layoutPass == pass) return true;
        }
        return false;
    }

    /** A scroll content box spans the container and every child (relative to the container). */
    private static boolean sizeScrollContent(NvSceneRenderer r, SceneReader s, int i, NvViewNode n, float density) {
        n.isRtl = s.facts().layoutDirectionAt(i) == NvRuntimeAbi.LAYOUT_DIR_RTL;
        float minX = 0f;
        float right = Math.max(0f, SceneSemantics.finite(s.width(i), 0f));
        float bottom = Math.max(0f, SceneSemantics.finite(s.height(i), 0f));
        for (int k = 0; k < s.childCount(i); k++) {
            final int c = s.resolve(s.childId(i, k));
            if (c < 0 || s.isInline(c)) continue;
            final float cx = SceneSemantics.finite(s.x(c) - s.x(i), 0f);
            if (n.isRtl) minX = Math.min(minX, cx);
            right = Math.max(right, cx + Math.max(0f, SceneSemantics.finite(s.width(c), 0f)));
            bottom = Math.max(bottom, SceneSemantics.finite(s.y(c) - s.y(i) + s.height(c), 0f));
        }
        final float oldShift = n.rtlOriginShiftDp;
        final float newShift = n.isRtl ? Math.max(0f, -minX) : 0f;
        n.rtlOriginShiftDp = newShift;
        final int shiftDeltaPx = NvViewStyle.px(newShift, density) - NvViewStyle.px(oldShift, density);
        boolean shifted = false;
        if (shiftDeltaPx != 0) {
            final float shiftDeltaDp = newShift - oldShift;
            for (int c = 0; c < n.content.getChildCount(); c++) {
                final View cv = n.content.getChildAt(c);
                if (cv == n.ownText) continue;
                final NvViewNode cn = r.nodeOfView(cv);
                if (cn != null && cn.stackingHostId != 0) cn.promotedX += shiftDeltaDp;
                final ViewGroup.LayoutParams clp = cv.getLayoutParams();
                if (clp instanceof FrameLayout.LayoutParams) {
                    final FrameLayout.LayoutParams flp = (FrameLayout.LayoutParams) clp;
                    flp.leftMargin += shiftDeltaPx;
                    cv.setLayoutParams(flp);
                    shifted = true;
                }
            }
            if (shifted) r.markStackingStructuralChange();
        }
        final ViewGroup.LayoutParams lp = n.content.getLayoutParams();
        final int rw = NvViewStyle.px(right + newShift, density), bh = NvViewStyle.px(bottom, density);
        if (lp == null || (lp.width == rw && lp.height == bh)) return shifted;
        lp.width = rw; lp.height = bh; n.content.setLayoutParams(lp);
        return true;
    }
}
