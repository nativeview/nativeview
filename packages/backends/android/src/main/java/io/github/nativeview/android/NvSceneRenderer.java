package io.github.nativeview.android;

import android.content.Context;
import android.os.Handler;
import android.os.Looper;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.ScrollView;
import android.widget.TextView;

import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.RuntimeSurface;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.SceneSemantics.Kind;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.function.IntConsumer;

/**
 * Reconciles each runtime frame ({@link SceneReader}) into native Android Views: one View
 * per live node, kinds realized by {@link SceneSemantics}, styles from `nv.visual` /
 * `nv.typography` / `nv.accessibility`, parent-relative positions, and user input sent back as
 * `EventRing` events.
 *
 * <p>O(changed): a frame that directly follows the last applied one ({@link
 * SceneReader#FRAME_NEXT}) touches only its removed ids, content-dirty nodes (the runtime
 * includes text inheriting a changed typography), parents whose children changed or whose child
 * view was re-created, moved nodes (geometry only), and the views bound to its dirty resource ids
 * (indexed by resource id). A redelivered frame is a no-op. A new scene epoch drops every view
 * first (ids and resources of another epoch are unrelated), and any other gap reconciles all live
 * nodes. Per-frame work is deduplicated with O(1) {@link #pass} stamps: a parent's children are
 * relinked, a scroll parent's content is sized, and a resource's bytes are decoded at most once
 * per frame. Listener callbacks that fire while a frame is applied (focus, scroll, text changes
 * caused by the renderer itself) are not user input and never reach the app.
 */
public final class NvSceneRenderer implements RuntimeSurface.FrameConsumer {
    private final Context context;
    private final FrameLayout root;
    private float density;
    private float fontScale = 1f;
    private boolean densityDirty;
    private boolean textScaleDirty;
    private NvTextMeasurer textMeasurer;
    private final NvOverlayLayer overlayLayer;
    private final NvViewPreallocPool prealloc;
    private final NvViewStyle.ViewState rootStyle = new NvViewStyle.ViewState();
    private final Map<Integer, NvViewNode> nodes = new HashMap<>();
    private final Map<View, NvViewNode> byView = new IdentityHashMap<>();
    private final NvAndroidComponentRegistry components;
    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private final IntConsumer invalidateNode = this::invalidateNodeById;
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private final SceneSemantics.TextStyle textStyle = new SceneSemantics.TextStyle();
    private final List<View> desired = new ArrayList<>();
    /** Scroll nodes whose applied runtime offset is non-zero (reset when they leave `scroll_offsets`). */
    private final List<NvViewNode> scrolled = new ArrayList<>();
    /** Node indexes whose child list must be reconciled this frame ({@code relinkPass}: by index). */
    private int[] relink = new int[16];
    private int relinkCount;
    private int[] relinkPass = new int[16];
    /** Scroll nodes whose content box must be re-sized this frame (once each, after placing). */
    private final List<NvViewNode> sizeScrolls = new ArrayList<>();
    /** Counts applied frames: per-frame "done already" stamps compare against it. */
    private int pass;
    /** True while a frame is applied: listener callbacks are renderer-caused, not user input. */
    private boolean reconciling;
    private long lastFrameId;
    private int lastEpoch;

    public NvSceneRenderer(Context context, FrameLayout root, float density) {
        this(context, root, density, new NvAndroidComponentRegistry());
    }

    public NvSceneRenderer(Context context, FrameLayout root, float density, NvAndroidComponentRegistry components) {
        this.context = context;
        this.root = root;
        this.density = Float.isFinite(density) && density > 0f ? density : 1f;
        this.overlayLayer = new NvOverlayLayer(context, root);
        this.prealloc = new NvViewPreallocPool(context);
        this.components = components != null ? components : new NvAndroidComponentRegistry();
    }

    public void registerComponent(NvAndroidComponent component) { components.register(component); }
    public NvAndroidComponentRegistry components() { return components; }
    NvViewPreallocPool prealloc() { return prealloc; }

    /** Applies resolved inherited {@code nv.typography} to any Android {@link TextView} (shared with module leaves). */
    public static void applyTextStyle(TextView view, SceneSemantics.TextStyle style) {
        if (view != null && style != null) NvViewStyle.applyText(view, style, NvRuntimeAbi.LAYOUT_DIR_LTR, 1f);
    }

    /** Requests native focus for realized node {@code nodeId}, delegating to native-view components when present. */
    public boolean focusNode(int nodeId) { return focusNode(nodeId, null); }
    boolean focusNode(int nodeId, FrameHost surface) {
        final NvViewNode n = nodes.get(nodeId);
        if (n == null) return surface != null && overlayLayer.focusVirtualNode(nodeId, surface, this);
        if (isSubtreeDisabled(n.view) || !NvViewStyle.isSubtreeVisible(n.view, root)) return false;
        overlayLayer.clearVirtualFocus(surface);
        if (n.component instanceof NvAndroidNativeViewComponent) return ((NvAndroidNativeViewComponent) n.component).focus(n.view);
        NvViewStyle.applyFocusable(n.view, n.style, true);
        return n.view.requestFocus();
    }
    int focusedNodeId(View focusView) { final int v = overlayLayer.virtualFocusedNodeId(); return v != 0 ? v : nodeIdOf(focusView); }
    void clearVirtualFocus(FrameHost surface) { overlayLayer.clearVirtualFocus(surface); }

    /** Clears native focus from realized node {@code nodeId}, delegating to native-view components when present. */
    public boolean blurNode(int nodeId) {
        final NvViewNode n = nodes.get(nodeId);
        if (n == null) return false;
        if (n.component instanceof NvAndroidNativeViewComponent) return ((NvAndroidNativeViewComponent) n.component).blur(n.view);
        n.view.clearFocus();
        return true;
    }

    private void invalidateNodeById(int nodeId) {
        if (Looper.myLooper() != Looper.getMainLooper()) {
            mainHandler.post(() -> invalidateNodeById(nodeId));
            return;
        }
        final NvViewNode n = nodes.get(nodeId);
        if (n != null) n.view.invalidate();
    }

    void setTextMeasurer(NvTextMeasurer measurer) { this.textMeasurer = measurer; }
    void bindTextHandoff(NvViewNode n, int widthPx) { NvViewStyle.bindTextHandoff(n, textMeasurer, widthPx); }
    void invalidateTextLayouts() { for (NvViewNode n : nodes.values()) NvViewStyle.resetTextNode(n, false); }
    void setFontScale(float nextFontScale) {
        if (!Float.isFinite(nextFontScale) || nextFontScale <= 0f || Math.abs(nextFontScale - fontScale) <= 1e-4f) return;
        fontScale = nextFontScale;
        textScaleDirty = true;
        for (NvViewNode n : nodes.values()) NvViewStyle.resetTextNode(n, true);
    }
    public void setDensity(float nextDensity) {
        if (!Float.isFinite(nextDensity) || nextDensity <= 0f || Math.abs(nextDensity - density) <= 1e-4f) return;
        density = nextDensity;
        densityDirty = true;
        invalidateTextLayouts();
    }

    FrameLayout contentRoot() { return overlayLayer.contentRoot(); }
    FrameLayout overlayRoot() { return overlayLayer.overlayRoot(); }
    /** The last frame's {@code close_target} scene fact: Back is consumed iff it is non-zero. */
    int closeTarget() { return overlayLayer.closeTarget(); }
    boolean hasBackHandler() { return overlayLayer.hasBackHandler(); }
    int dispatchRawTouch(MotionEvent ev) { return overlayLayer.dispatchRawTouch(ev, this); }
    void finishRawTouchDispatch(boolean attachedToWindow) { overlayLayer.finishRawTouchDispatch(attachedToWindow); }
    void clearRawPointerRelease() { overlayLayer.clearRawPointerRelease(); }
    void dispatchRawGenericMotion(MotionEvent ev) { overlayLayer.dispatchRawGenericMotion(ev); }

    @Override public void onFrame(SceneReader s, RuntimeSurface surface) { apply(s, surface); }
    @Override public void afterFrame(RuntimeSurface surface) { afterFrame((FrameHost) surface); }
    public void afterFrame(FrameHost surface) { overlayLayer.afterFrame(surface, this); }

    /** Applies frame {@code s}; {@code surface} serves its resources and receives the input. */
    public void apply(SceneReader s, FrameHost surface) {
        if (prealloc.isClosed()) return;
        final int relation = s.relationTo(lastFrameId, lastEpoch);
        final boolean forceFull = densityDirty || textScaleDirty;
        if (relation == SceneReader.FRAME_SAME && !forceFull) return;
        densityDirty = false;
        textScaleDirty = false;
        if (++pass == 0) {  // wrapped: no stale stamp may equal the new pass
            pass = 1;
            Arrays.fill(relinkPass, 0);
            for (NvViewNode n : nodes.values()) n.boundPass = n.sizedPass = 0;
        }
        reconciling = true;
        prealloc.onFrameStart();
        int focusedBefore = focusedNodeId(root.findFocus());
        tables.bind(s);
        final boolean componentsRebound = components.bind(s);
        components.notifyReconcile(true);
        try {
            if (relation == SceneReader.FRAME_NEXT && !forceFull && !componentsRebound) {
                applyDelta(s, surface);
            } else {
                if (s.sceneEpoch() != lastEpoch) {
                    clear();
                    focusedBefore = 0;
                }
                applyAll(s, surface, forceFull);
            }
            if (prealloc.isClosed()) return;
            overlayLayer.reconcile(s, nodes, surface, density, focusedBefore, this, forceFull);
            applyScrollOffsets(s);
            lastFrameId = s.frameId();
            lastEpoch = s.sceneEpoch();
        } finally {
            components.notifyReconcile(false);
            reconciling = false;
            prealloc.onFrameEnd();
            prealloc.scheduleIfNeeded();
        }
    }

    /** Every live non-inline node: removes views of dead / inline ids, upserts, links, and places all. */
    private void applyAll(SceneReader s, FrameHost surface, boolean forcePlace) {
        final List<Integer> dead = new ArrayList<>();
        for (NvViewNode n : nodes.values()) {
            final int idx = s.resolve(n.id);
            if (idx < 0 || s.isInline(idx) || SceneSemantics.displayContents(s, idx)) dead.add(n.id);
        }
        for (int id : dead) drop(id);
        for (int i = 1; i < s.nodeCapacity() && !prealloc.isClosed(); i++) upsert(s, surface, i, true);
        if (prealloc.isClosed()) return;
        components.preparePaintBatches(s, surface, density, true, invalidateNode);
        for (int i = 1; i < s.nodeCapacity() && !prealloc.isClosed(); i++) {
            if (s.isLive(i) && !s.isInline(i) && !SceneSemantics.displayContents(s, i)) reconcileChildren(s, i);
        }
        for (int i = 1; i < s.nodeCapacity() && !prealloc.isClosed(); i++) {
            if (s.isLive(i) && !s.isInline(i) && !SceneSemantics.displayContents(s, i)) place(s, i, forcePlace);
        }
        if (!prealloc.isClosed()) sizeScrollContents(s);
    }

    /** Only what changed since the previous frame. */
    private void applyDelta(SceneReader s, FrameHost surface) {
        for (int k = 0; k < s.removedCount() && !prealloc.isClosed(); k++) drop(s.removedId(k));
        relinkCount = 0;
        for (int d = 0; d < s.dirtyCount() && !prealloc.isClosed(); d++) {
            final int i = s.dirtyIndex(d);
            if (s.isInline(i) || SceneSemantics.displayContents(s, i)) {
                final boolean hadView = nodes.containsKey(s.nodeId(i));
                drop(s.nodeId(i));
                relink(s, SceneSemantics.boxParentIndex(s, i));
                if (hadView) placeFlattenedChildren(s, i, 0);
                continue;
            }
            if (upsert(s, surface, i, false)) {
                relink(s, SceneSemantics.boxParentIndex(s, i));  // a re-created view moves into its box parent
                placeFlattenedChildren(s, i, 0);
            }
            relink(s, i);
        }
        if (prealloc.isClosed()) return;
        if (components.hasActiveComponents()) NvComponentSync.syncDirtyTableComponents(this, s, surface);
        if (prealloc.isClosed()) return;
        components.preparePaintBatches(s, surface, density, false, invalidateNode);
        for (int k = 0; k < relinkCount; k++) reconcileChildren(s, relink[k]);
        for (int d = 0; d < s.dirtyCount(); d++) place(s, s.dirtyIndex(d), false);
        for (int m = 0; m < s.movedCount(); m++) place(s, s.movedIndex(m), false);
        sizeScrollContents(s);
        if (s.dirtyResourceCount() > 0) {
            NvViewStyle.syncDirtyCoreResources(s, surface, root, rootStyle, nodes, tables, textStyle, density, fontScale);
            if (components.hasActiveComponents()) components.notifyDirtyResources(s, surface, density);
        }
    }

    void resyncNode(SceneReader s, FrameHost surface, int idx) {
        if (upsert(s, surface, idx, false)) relink(s, SceneSemantics.boxParentIndex(s, idx));
        relink(s, idx);
        place(s, idx, false);
    }

    /**
     * Runtime / app scroll positions (`scroll_offsets`, O(scrolled containers)): scroll-to and
     * restore reach the views; a user scroll already synced through `scrollBy` is a no-op here.
     */
    private void applyScrollOffsets(SceneReader s) {
        for (int k = scrolled.size() - 1; k >= 0; k--) {
            final NvViewNode n = scrolled.get(k);
            if (s.scrollIndexOf(n.id) < 0) scrollTo(n, 0f, 0f);
        }
        scrolled.clear();
        for (int k = 0; k < s.scrollCount(); k++) {
            final NvViewNode n = nodes.get(s.scrollNodeId(k));
            if (n == null || n.kind != Kind.SCROLL) continue;
            scrollTo(n, s.scrollX(n.id), s.scrollY(n.id));
            if (n.scrollX != 0f || n.scrollY != 0f) scrolled.add(n);
        }
    }

    /**
     * Shows runtime offset {@code (x, y)}. A view not laid out yet (new, or its content box just
     * re-sized) would clamp it against stale bounds, so it is applied after the next layout
     * instead; either way the scroll it causes is not user input.
     */
    private void scrollTo(NvViewNode n, float x, float y) {
        final boolean changed = NvViewStyle.scrollPositionDiffers(n, x, y, density);
        n.scrollX = x;
        n.scrollY = y;
        if (changed) NvBoxViews.cancelScrollSettle(n.view);
        final View outer = n.view;
        if (outer.isLaidOut() && !outer.isLayoutRequested()) {
            showScroll(n);
            return;
        }
        if (n.scrollPending) return;  // the pending layout applies the latest offset
        n.scrollPending = true;
        outer.addOnLayoutChangeListener(new View.OnLayoutChangeListener() {
            @Override
            public void onLayoutChange(View v, int l, int t, int r, int b, int ol, int ot, int or, int ob) {
                v.removeOnLayoutChangeListener(this);
                n.scrollPending = false;
                if (nodes.get(n.id) != n) return;  // dropped meanwhile
                quietly(() -> showScroll(n));
            }
        });
    }

    /**
     * Every axis setting scrolls programmatically: `NONE` is a clipping frame ({@code overflow:
     * hidden}), which a plain {@link View#scrollTo} shifts like a scroll-to on the web.
     */
    private void showScroll(NvViewNode n) {
        final View outer = n.view;
        if (n.axes == NvTables.Values.ScrollAxes.BOTH) {
            outer.scrollTo(0, NvViewStyle.px(n.scrollY, density));
            ((ViewGroup) outer).getChildAt(0).scrollTo(NvViewStyle.px(n.scrollX, density), 0);
        } else {
            outer.scrollTo(NvViewStyle.px(n.scrollX, density), NvViewStyle.px(n.scrollY, density));
        }
    }

    /** Queues node {@code index}'s child list for this frame (once; leaves have none to link). */
    private void relink(SceneReader s, int index) {
        if (SceneSemantics.displayContents(s, index)) index = SceneSemantics.boxParentIndex(s, index);
        if (index <= 0) return;
        if (index != SceneSemantics.ROOT_INDEX) {
            final NvViewNode n = nodes.get(s.nodeId(index));
            if (n == null || n.content == null) return;
        }
        if (index >= relinkPass.length) relinkPass = Arrays.copyOf(relinkPass, Math.max(index + 1, relinkPass.length * 2));
        if (relinkPass[index] == pass) return;
        relinkPass[index] = pass;
        if (relinkCount == relink.length) relink = Arrays.copyOf(relink, relinkCount * 2);
        relink[relinkCount++] = index;
    }

    /** Drops every view and binding (a new scene epoch, or the activity going away). */
    public void clear() {
        for (NvViewNode n : nodes.values()) {
            if (n.kind == Kind.SCROLL) NvBoxViews.cancelScrollSettle(n.view);
            NvComponentSync.unmountIfNative(n);
            if (n.ownText != null) { NvViewStyle.detach(n.ownText); n.ownText = null; }
            NvViewStyle.detach(n.view);
        }
        nodes.clear();
        byView.clear();
        overlayLayer.clear();
        overlayLayer.contentRoot().setEnabled(true);
        components.clearComponents();
        scrolled.clear();
        lastFrameId = 0L;
    }

    /** Raw {@code NodeId} realized by {@code view} or its nearest realized ancestor ({@code 0} = none). */
    int nodeIdOf(View view) {
        for (View v = view; v != null; ) {
            final NvViewNode n = byView.get(v);
            if (n != null) return n.id;
            final ViewParent p = v.getParent();
            v = p instanceof View ? (View) p : null;
        }
        return 0;
    }

    Context context() { return context; }
    float density() { return density; }
    float fontScale() { return fontScale; }
    int pass() { return pass; }
    SceneSemantics.Tables tables() { return tables; }
    NvViewNode node(int nodeId) { return nodes.get(nodeId); }
    NvViewNode nodeOfView(View view) { return byView.get(view); }
    boolean reconciling() { return reconciling; }

    /** Runs {@code change} as renderer-caused: the listener callbacks it fires are not user input. */
    void quietly(Runnable change) {
        final boolean was = reconciling;
        reconciling = true;
        try { change.run(); } finally { reconciling = was; }
    }

    public View viewOf(int nodeId) { final NvViewNode n = nodes.get(nodeId); return n == null ? null : n.view; }

    void drop(int nodeId) {
        final NvViewNode n = nodes.remove(nodeId);
        if (n == null) return;
        byView.remove(n.view);
        scrolled.remove(n);
        if (n.kind == Kind.SCROLL) NvBoxViews.cancelScrollSettle(n.view);
        if (n.style.focusBound) { n.view.setOnFocusChangeListener(null); n.style.focusBound = false; }
        NvViewStyle.clearBoxOutline(n.view, n.style);
        NvComponentSync.unmountIfNative(n);
        if (n.ownText != null) { NvViewStyle.detach(n.ownText); n.ownText = null; }
        NvViewStyle.detach(n.view);
    }

    /** Creates or restyles node {@code i}; {@code true} when its view was (re-)created. */
    private boolean upsert(SceneReader s, FrameHost surface, int i, boolean full) {
        if (!s.isLive(i) || s.isInline(i) || SceneSemantics.displayContents(s, i)) return false;
        if (i == SceneSemantics.ROOT_INDEX) {
            NvViewStyle.applyBox(root, rootStyle, tables, s, i, density, false, false, surface);
            overlayLayer.contentRoot().setEnabled(!SceneSemantics.ownDisabled(s, tables, i));
            return false;
        }
        final int id = s.nodeId(i);
        final int compSlot = components.resolveSlot(s, i);
        if (compSlot >= 0) return NvComponentSync.upsertComponent(this, s, surface, i, id, compSlot, full);
        final Kind kind = SceneSemantics.kindOf(s, tables, i);
        final int axes = kind == Kind.SCROLL ? tables.scroll.u32(s.rowOf(tables.scroll, i), NvTables.Scroll.AXES) : 0;
        NvViewNode n = nodes.get(id);
        final boolean created = n == null || n.component != null || n.kind != kind || n.axes != axes;
        if (created) {
            if (n != null) drop(id);
            n = install(id, create(kind, axes, id, surface));
        }
        NvViewStyle.applyBox(n.view, n.style, tables, s, i, density, false, false, surface);
        final boolean pressable = SceneSemantics.hasPressEvent(s, tables, i);
        final boolean focusable = s.facts().focusableAt(i) != 0;
        NvViewA11y.apply(n.view, n.style, tables, s, i, id, surface, pressable, focusable, false);
        if (kind == Kind.TEXT) {
            final TextView tv = (TextView) n.view;
            NvViewStyle.applyText(tv, textStyle.resolve(s, tables, i), s.facts().layoutDirectionAt(i), fontScale, s, surface);
            NvViewStyle.applyTextSelectable(tv, n.style, textStyle.userSelect);
        } else if (kind == Kind.SCROLL) {
            NvViewStyle.applyScrollOverscroll(n, s, tables, i, axes, density);
        }
        bindPress(n, pressable && !SceneSemantics.disabled(s, tables, i), surface);
        bindFocus(n, focusable, surface);
        if (kind == Kind.TEXT) {
            NvViewStyle.syncLeafText((TextView) n.view, s, tables, i, density, fontScale, surface);
        } else {
            NvViewStyle.syncOwnText(context, prealloc, n, s, tables, i, textStyle, pressable, fontScale, surface);
        }
        return created;
    }

    NvViewNode install(int id, NvViewNode next) { nodes.put(id, next); byView.put(next.view, next); return next; }

    private NvViewNode create(Kind kind, int axes, int id, FrameHost surface) {
        switch (kind) {
            case TEXT: return new NvViewNode(id, kind, prealloc.acquireText(context), null, 0);
            case SCROLL: return scroll(id, axes, surface);
            default: {
                final NvBoxViews.BoxFrameLayout frame = prealloc.acquireBox(context);
                return new NvViewNode(id, kind, frame, frame, 0);
            }
        }
    }

    /** Scroll container for `nv.scroll.axes` (`VERTICAL`, `HORIZONTAL`, `BOTH`, or clipping `NONE`). */
    private NvViewNode scroll(int id, int axes, FrameHost surface) {
        final FrameLayout content = prealloc.acquireBox(context);
        final ViewGroup[] views = NvBoxViews.buildScrollViews(context, prealloc, axes, content);
        final ViewGroup outer = views[0], across = views[1], down = views[2];
        final NvViewNode node = new NvViewNode(id, Kind.SCROLL, outer, content, axes);
        if (down != null) listen(down, node, content, across, down, surface);
        if (across != null && across != down) listen(across, node, content, across, down, surface);
        return node;
    }

    private void listen(View scroller, NvViewNode node, FrameLayout content, View across, View down, FrameHost surface) {
        scroller.setOnScrollChangeListener((v, x, y, oldX, oldY) -> {
            if (reconciling || (x == oldX && y == oldY)) return;  // content resizes clamp scroll too
            if (scroller instanceof NvBoxViews.ScrollSettleTarget) ((NvBoxViews.ScrollSettleTarget) scroller).notifyUserScrollChanged();
            surface.scrollBy(node.id, (x - oldX) / density, (y - oldY) / density);
            surface.send(r -> r.scroll(node.id, now(), across.getScrollX() / density, down.getScrollY() / density,
                    content.getWidth() / density, content.getHeight() / density));
        });
        if (scroller instanceof NvBoxViews.ScrollSettleTarget) {
            ((NvBoxViews.ScrollSettleTarget) scroller).setOnUserScrollSettled(() -> onUserScrollSettled(node, across, down, surface));
        }
    }

    private void onUserScrollSettled(NvViewNode n, View across, View down, FrameHost surface) {
        if (reconciling || nodes.get(n.id) != n || !n.scrollPaging || isSubtreeDisabled(n.view)) return;
        final float vpW = across != null && across.getWidth() > 0 ? across.getWidth() / density : n.w;
        final float vpH = down != null && down.getHeight() > 0 ? down.getHeight() / density : n.h;
        final float cw = Math.max(vpW, n.content.getWidth() / density), ch = Math.max(vpH, n.content.getHeight() / density);
        final float cx = across != null ? across.getScrollX() / density : 0f, cy = down != null ? down.getScrollY() / density : 0f;
        final float sx = (n.axes == NvTables.Values.ScrollAxes.HORIZONTAL || n.axes == NvTables.Values.ScrollAxes.BOTH) ? SceneSemantics.pagingSnapAxis(cx, vpW, cw) : cx;
        final float sy = (n.axes == NvTables.Values.ScrollAxes.VERTICAL || n.axes == NvTables.Values.ScrollAxes.BOTH) ? SceneSemantics.pagingSnapAxis(cy, vpH, ch) : cy;
        if (Math.abs(sx - cx) > 0.5f || Math.abs(sy - cy) > 0.5f) {
            quietly(() -> { n.scrollX = sx; n.scrollY = sy; showScroll(n); });
            surface.scrollBy(n.id, sx - cx, sy - cy);
            surface.send(r -> r.scroll(n.id, now(), sx, sy, cw, ch));
        }
        if (n.scrollPaging && n.wantsScrollSnap && nodes.get(n.id) == n && !isSubtreeDisabled(n.view))
            surface.send(r -> r.scrollSnap(n.id, now(), sx, sy, cw, ch));
    }

    void bindPress(NvViewNode n, boolean pressable, FrameHost surface) {
        if (n.kind == Kind.SCROLL || n.view instanceof android.widget.AdapterView) return;
        if (n.component instanceof NvAndroidNativeViewComponent && !pressable) return;
        if (!pressable) {
            NvBoxViews.clearPressRipple(n.view, n.style);
            n.view.setOnClickListener(null);
            if (!n.style.textSelectable) n.view.setClickable(false);
            return;
        }
        if (!(n.component instanceof NvAndroidNativeViewComponent)) {
            NvBoxViews.syncPressRipple(n.view, n.style, Float.intBitsToFloat(n.style.lastRadiusBits));
        }
        n.view.setOnClickListener(v -> {
            if (!overlayLayer.consumeRawPointerRelease(v) && !isSubtreeDisabled(v))
                surface.send(r -> r.press(n.id, now(), n.w * 0.5f, n.h * 0.5f));
        });
    }

    void bindFocus(NvViewNode n, boolean focusable, FrameHost surface) {
        if (n.component instanceof NvAndroidNativeViewComponent) return;
        if (!focusable) {
            if (n.style.focusBound) {
                if (n.view.hasFocus()) { n.view.clearFocus(); if (reconciling) surface.send(r -> r.blur(n.id, now())); }
                n.view.setOnFocusChangeListener(null);
                n.style.focusBound = false;
            }
            NvViewStyle.applyFocusable(n.view, n.style, false);
            return;
        }
        NvViewStyle.applyFocusable(n.view, n.style, true);
        if (n.style.focusBound) return;
        n.style.focusBound = true;
        n.view.setOnFocusChangeListener((v, hasFocus) -> {
            if (reconciling) return;
            if (hasFocus && !isSubtreeDisabled(v)) {
                overlayLayer.clearVirtualFocus(surface);
                surface.send(r -> r.focus(n.id, now()));
            } else if (!hasFocus) surface.send(r -> r.blur(n.id, now()));
        });
    }

    private boolean isSubtreeDisabled(View view) { return NvViewStyle.isSubtreeDisabled(view, root); }

    private void reconcileChildren(SceneReader s, int i) {
        final NvViewNode parent = i == SceneSemantics.ROOT_INDEX ? null : nodes.get(s.nodeId(i));
        final ViewGroup host = i == SceneSemantics.ROOT_INDEX ? overlayLayer.contentRoot() : (parent == null ? null : parent.content);
        if (host == null) return;
        desired.clear();
        if (parent != null && parent.ownText != null) desired.add(parent.ownText);
        if (s.paragraphSlot(i) < 0) collectChildViews(s, i, 0);
        boolean same = host.getChildCount() == desired.size();
        for (int k = 0; same && k < desired.size(); k++) same = host.getChildAt(k) == desired.get(k);
        if (same) return;
        for (int k = 0; k < desired.size(); k++) {
            final View v = desired.get(k);
            if (k < host.getChildCount() && host.getChildAt(k) == v) continue;
            NvViewStyle.detach(v);
            host.addView(v, Math.min(k, host.getChildCount()));
        }
        while (host.getChildCount() > desired.size()) host.removeViewAt(host.getChildCount() - 1);
    }

    private void collectChildViews(SceneReader s, int i, int depth) {
        if (depth >= s.nodeCapacity()) return;
        for (int k = 0; k < s.childCount(i); k++) {
            final int cid = s.childId(i, k);
            final int cIdx = s.resolve(cid);
            if (cIdx < 0 || s.isInline(cIdx) || SceneSemantics.isHoisted(s, cIdx)) continue;
            if (SceneSemantics.displayContents(s, cIdx)) {
                if (s.paragraphSlot(cIdx) < 0) collectChildViews(s, cIdx, depth + 1);
                continue;
            }
            final NvViewNode child = nodes.get(cid);
            if (child != null) desired.add(child.view);
        }
    }

    private void placeFlattenedChildren(SceneReader s, int i, int depth) {
        if (depth >= s.nodeCapacity()) return;
        for (int k = 0; k < s.childCount(i); k++) {
            final int cIdx = s.resolve(s.childId(i, k));
            if (cIdx <= 0 || s.isInline(cIdx)) continue;
            if (SceneSemantics.displayContents(s, cIdx)) placeFlattenedChildren(s, cIdx, depth + 1);
            else place(s, cIdx, true);
        }
    }

    /**
     * Absolute rects → position relative to the parent's content (scroll content is unscrolled);
     * a scroll node and a scroll parent get their content box re-sized ({@link #sizeScrollContents}).
     */
    private void place(SceneReader s, int i, boolean forcePlace) {
        if (i == SceneSemantics.ROOT_INDEX || !s.isLive(i) || s.isInline(i) || SceneSemantics.displayContents(s, i)) return;
        final int nodeId = s.nodeId(i);
        // Hoisted roots: NvOverlayLayer places them at their viewport bounds. A closed (or
        // un-hoisted) one stays realized, nested in its parent and GONE, so reopening shows the
        // same views and state.
        if (SceneSemantics.isHoisted(s, i)) return;
        final NvViewNode n = nodes.get(nodeId);
        if (n == null) return;
        final int parentIndex = SceneSemantics.boxParentIndex(s, i);
        final boolean nested = parentIndex > 0 && parentIndex != SceneSemantics.ROOT_INDEX;
        final float x = SceneSemantics.finite(s.x(i) - (nested ? s.x(parentIndex) : 0f), 0f);
        final float y = SceneSemantics.finite(s.y(i) - (nested ? s.y(parentIndex) : 0f), 0f);
        final float w = Math.max(0f, SceneSemantics.finite(s.width(i), 0f));
        final float h = Math.max(0f, SceneSemantics.finite(s.height(i), 0f));
        if (n.kind == Kind.SCROLL) sizeScrollOnce(n);
        if (nested) {
            final NvViewNode parent = nodes.get(s.nodeId(parentIndex));
            if (parent != null && parent.kind == Kind.SCROLL) sizeScrollOnce(parent);
        }
        final int wPx = NvViewStyle.px(w, density);
        NvViewStyle.bindTextHandoff(n, textMeasurer, wPx);
        if (!forcePlace && x == n.x && y == n.y && w == n.w && h == n.h) return;
        final int hPx = NvViewStyle.px(h, density);
        n.x = x; n.y = y; n.w = w; n.h = h;
        final ViewGroup.LayoutParams current = n.view.getLayoutParams();
        final FrameLayout.LayoutParams lp = current instanceof FrameLayout.LayoutParams
                ? (FrameLayout.LayoutParams) current : new FrameLayout.LayoutParams(0, 0);
        lp.width = wPx; lp.height = hPx;
        lp.leftMargin = NvViewStyle.px(x, density); lp.topMargin = NvViewStyle.px(y, density);
        lp.gravity = Gravity.TOP | Gravity.START; n.view.setLayoutParams(lp);
    }

    private void sizeScrollOnce(NvViewNode n) { if (n.sizedPass != pass) { n.sizedPass = pass; sizeScrolls.add(n); } }

    /** Sizes each queued scroll content box once: O(children) per container, not per moved child. */
    private void sizeScrollContents(SceneReader s) {
        for (int k = 0; k < sizeScrolls.size(); k++) {
            final NvViewNode n = sizeScrolls.get(k);
            final int i = s.resolve(n.id);
            if (i > 0) sizeScrollContent(s, i, n);
        }
        sizeScrolls.clear();
    }

    /** A scroll content box spans the container and every child (relative to the container). */
    private void sizeScrollContent(SceneReader s, int i, NvViewNode n) {
        float right = Math.max(0f, SceneSemantics.finite(s.width(i), 0f));
        float bottom = Math.max(0f, SceneSemantics.finite(s.height(i), 0f));
        for (int k = 0; k < s.childCount(i); k++) {
            final int c = s.resolve(s.childId(i, k));
            if (c < 0 || s.isInline(c)) continue;
            right = Math.max(right, SceneSemantics.finite(s.x(c) - s.x(i) + s.width(c), 0f));
            bottom = Math.max(bottom, SceneSemantics.finite(s.y(c) - s.y(i) + s.height(c), 0f));
        }
        final ViewGroup.LayoutParams lp = n.content.getLayoutParams();
        final int rw = NvViewStyle.px(right, density), bh = NvViewStyle.px(bottom, density);
        if (lp == null || (lp.width == rw && lp.height == bh)) return;
        lp.width = rw; lp.height = bh; n.content.setLayoutParams(lp);
    }
    static long now() { return System.nanoTime() / 1000L; }
}
