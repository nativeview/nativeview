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
import android.widget.TextView;

import io.github.nativeview.android.internal.*;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.SceneActivation;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.RuntimeSurface;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.SceneSemantics.Kind;
import io.github.nativeview.host.Transform2D;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.function.IntConsumer;

/** Reconciles each runtime frame ({@link SceneReader}) into native Android Views (O(changed)). */
public final class NvSceneRenderer implements RuntimeSurface.FrameConsumer {
    private final Context context;
    private final FrameLayout root;
    private float density;
    private float fontScale = 1f;
    private boolean metricsDirty;
    private boolean appearanceDirty;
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
    private final NvScrollSync scrollSync = new NvScrollSync();
    private final NvStackingPromotion stackingPromotion = new NvStackingPromotion();
    private final NvSystemBars systemBars = new NvSystemBars();
    private final NvZoomTransition zoomTransition = new NvZoomTransition();
    private final NvShadowMaskCache shadowMaskCache = new NvShadowMaskCache();
    private final Transform2D scratchAncTransform = new Transform2D();
    private final Transform2D.BackfaceScratch backfaceScratch = new Transform2D.BackfaceScratch();
    private final float[] stagePerspScratch = new float[3];
    /** Node indexes whose child list must be reconciled this frame ({@code relinkPass}: by index). */
    private int[] relink = new int[16];
    private int relinkCount;
    private int[] relinkPass = new int[16];
    /** Counts applied frames: per-frame "done already" stamps compare against it. */
    private int pass;
    /** True while a frame is applied: listener callbacks are renderer-caused, not user input. */
    private boolean reconciling;
    private long lastFrameId;
    private int lastEpoch;
    private int lastColorScheme = NvRuntimeAbi.COLOR_SCHEME_NONE;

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
        applyTextStyle(view, style, NvRuntimeAbi.LAYOUT_DIR_LTR);
    }

    /** Applies resolved inherited {@code nv.typography} and {@code layoutDir} to any Android {@link TextView}. */
    public static void applyTextStyle(TextView view, SceneSemantics.TextStyle style, int layoutDir) {
        if (view != null && style != null) NvViewText.applyText(view, style, layoutDir, 1f);
    }

    /** Re-applies cached system bar appearance and gutter background after attach or OS night-mode change. */
    void reapplySystemBars() { systemBars.reapply(root); }
    void invalidateAppearance() { appearanceDirty = true; }
    @Override public boolean needsFrame() { return metricsDirty || appearanceDirty; }

    /** Requests native focus for realized node {@code nodeId}, delegating to native-view components when present. */
    public boolean focusNode(int nodeId) { return focusNode(nodeId, null); }
    boolean focusNode(int nodeId, FrameHost surface) {
        final NvViewNode n = nodes.get(nodeId);
        if (n == null) return surface != null && overlayLayer.focusVirtualNode(nodeId, surface, this);
        if (isSubtreeDisabled(n.view) || !NvViewStyle.isSubtreeVisible(n.view, root)) return false;
        overlayLayer.clearVirtualFocus(surface);
        if (n.component instanceof NvAndroidNativeViewComponent) return ((NvAndroidNativeViewComponent) n.component).focus(n.view);
        NvViewStyle.applyFocusable(n.view, n.style, true);
        // A keep-focus view is not focusable in touch mode: programmatic focus leaves touch mode.
        return n.view.requestFocus() || (n.style.keepFocusOnPress && n.view.requestFocusFromTouch());
    }
    int focusedNodeId(View focusView) { final int v = overlayLayer.virtualFocusedNodeId(); return v != 0 ? v : nodeIdOf(focusView); }
    boolean isInteractiveActivationNode(int nodeId) { final NvViewNode n = nodes.get(nodeId); return n != null && n.interactiveActivation; }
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
    void bindTextHandoff(NvViewNode n, int widthPx) { NvViewText.bindTextHandoff(n, textMeasurer, widthPx); }
    void invalidateTextLayouts() { for (NvViewNode n : nodes.values()) NvViewText.resetTextNode(n, false); }
    void invalidateTextMetrics() { metricsDirty = true; for (NvViewNode n : nodes.values()) NvViewText.resetTextNode(n, true); }
    void clearShadowMaskCache() { shadowMaskCache.clear(); }
    NvShadowMaskCache shadowMaskCache() { return shadowMaskCache; }
    void setFontScale(float nextFontScale) {
        if (!Float.isFinite(nextFontScale) || nextFontScale <= 0f || Math.abs(nextFontScale - fontScale) <= 1e-4f) return;
        fontScale = nextFontScale;
        metricsDirty = true;
        for (NvViewNode n : nodes.values()) NvViewText.resetTextNode(n, true);
    }
    public void setDensity(float nextDensity) {
        if (!Float.isFinite(nextDensity) || nextDensity <= 0f || Math.abs(nextDensity - density) <= 1e-4f) return;
        density = nextDensity;
        metricsDirty = true;
        shadowMaskCache.clear();
        invalidateTextLayouts();
    }

    FrameLayout contentRoot() { return overlayLayer.contentRoot(); }
    FrameLayout overlayRoot() { return overlayLayer.overlayRoot(); }
    /** The last frame's {@code close_target} scene fact: Back is consumed iff it is non-zero. */
    int topmostModal() { return overlayLayer.topmostModal(); }
    int closeTarget() { return overlayLayer.closeTarget(); }
    boolean hasBackHandler() { return overlayLayer.hasBackHandler(); }
    NvBackCloseRequest.PredictiveBackListener predictiveBackListener() { return zoomTransition; }
    void setReducedMotion(boolean reduced) {
        components.setReducedMotion(reduced);
        zoomTransition.setReducedMotion(reduced);
    }
    private boolean nativeScrollProbing;
    private boolean nativeScrollClaimed;

    int dispatchRawTouch(MotionEvent ev) { return overlayLayer.dispatchRawTouch(ev, this); }
    boolean canDeferRawMoveToNativeScroll() { return overlayLayer.canDeferRawMoveToNativeScroll(); }
    void beginNativeScrollProbe() { nativeScrollProbing = true; nativeScrollClaimed = false; }
    void markNativeScrollClaimed() { if (nativeScrollProbing) nativeScrollClaimed = true; }
    boolean consumeNativeScrollClaimed(MotionEvent ev) {
        nativeScrollProbing = false;
        if (!nativeScrollClaimed) return false;
        nativeScrollClaimed = false;
        overlayLayer.yieldRawTouchToNativeScroll(ev);
        return true;
    }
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
        if (relation == SceneReader.FRAME_SAME && !needsFrame()) return;
        final boolean forceFull = metricsDirty;
        final boolean schemeChanged = appearanceDirty || s.facts().colorScheme() != lastColorScheme;
        metricsDirty = appearanceDirty = false;
        if (++pass == 0) {  // wrapped: no stale stamp may equal the new pass
            pass = 1;
            Arrays.fill(relinkPass, 0);
            for (NvViewNode n : nodes.values()) n.boundPass = n.sizedPass = n.layoutPass = 0;
        }
        reconciling = true;
        prealloc.onFrameStart();
        int focusedBefore = focusedNodeId(root.findFocus());
        tables.bind(s);
        final boolean componentsRebound = components.bind(s);
        components.notifyReconcile(true);
        final boolean isGivenUp = overlayLayer.holdFocus(s, focusedBefore, nodes.get(focusedBefore), s.sceneEpoch() != lastEpoch);
        final boolean fullSync = !(relation == SceneReader.FRAME_NEXT && !forceFull && !componentsRebound);
        stackingPromotion.beginFrame(s, fullSync);
        try {
            if (!fullSync) {
                applyDelta(s, surface, schemeChanged);
            } else {
                if (s.sceneEpoch() != lastEpoch) {
                    clear();
                    focusedBefore = 0;
                }
                applyAll(s, surface, forceFull);
            }
            if (prealloc.isClosed()) return;
            scrollSync.sizeScrollContents(this, s, tables, density, pass);
            stackingPromotion.reconcile(this, s);
            scrollSync.layoutUpdatedScrollContents(this);
            overlayLayer.reconcile(s, nodes, surface, density, focusedBefore, this, forceFull);
            systemBars.update(root, s.facts().colorScheme(), systemBars.resolveRootBackgroundArgb(s, tables, nodes, rootStyle));
            scrollSync.applyScrollOffsets(this, s, surface);
            zoomTransition.sync(s, tables.sharedTransition, this::viewOf, density);
            lastFrameId = s.frameId();
            lastEpoch = s.sceneEpoch();
            lastColorScheme = s.facts().colorScheme();
        } finally {
            scrollSync.clearPendingFrameQueues();
            components.notifyReconcile(reconciling = false);
            prealloc.onFrameEnd();
            prealloc.scheduleIfNeeded();
        }
        overlayLayer.settleFocus(s, surface, focusedBefore, isGivenUp, this);  // now, so that the app hears of the focus and blur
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
    }

    /** Only what changed since the previous frame. */
    private void applyDelta(SceneReader s, FrameHost surface, boolean schemeChanged) {
        for (int k = 0; k < s.removedCount() && !prealloc.isClosed(); k++) drop(s.removedId(k));
        if (schemeChanged) NvBoxViews.recolorPressRipples(nodes.values());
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
        if (components.hasActiveComponents()) {
            NvComponentSync.syncDirtyTableComponents(this, s, surface, schemeChanged);
        }
        if (prealloc.isClosed()) return;
        components.preparePaintBatches(s, surface, density, false, invalidateNode);
        for (int k = 0; k < relinkCount; k++) reconcileChildren(s, relink[k]);
        for (int d = 0; d < s.dirtyCount(); d++) place(s, s.dirtyIndex(d), false);
        for (int m = 0; m < s.movedCount(); m++) place(s, s.movedIndex(m), false);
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

    /** Queues node {@code index}'s child list for this frame (once; leaves have none to link). */
    private void relink(SceneReader s, int index) {
        if (SceneSemantics.displayContents(s, index) || s.isInline(index)) index = SceneSemantics.boxParentIndex(s, index);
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
            NvViewStyle.setLogicalParent(n.view, null);
            if (n.kind == Kind.SCROLL) {
                scrollSync.disarmPendingScroll(n);
                NvBoxViews.endUserScroll(n.view);
            }
            NvComponentSync.detach(n);
        }
        nodes.clear();
        byView.clear();
        stackingPromotion.clear();
        overlayLayer.clear();
        overlayLayer.contentRoot().setEnabled(true);
        components.clearComponents();
        scrollSync.clear();
        zoomTransition.clear();
        shadowMaskCache.clear();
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
        if (reconciling) { change.run(); return; }
        components.notifyReconcile(reconciling = true);
        try { change.run(); } finally { components.notifyReconcile(reconciling = false); }
    }

    public View viewOf(int nodeId) { final NvViewNode n = nodes.get(nodeId); return n == null ? null : n.view; }

    /** Hands {@code nodeId}'s view to a component's own window ({@code false}: takes it back). */
    void setHostedElsewhere(int nodeId, boolean hosted) {
        final NvViewNode n = nodes.get(nodeId);
        if (n == null || n.hostedElsewhere == hosted) return;
        n.hostedElsewhere = hosted;
        // Placed again whatever its last rect was.
        n.x = Float.NaN;
    }

    void drop(int nodeId) {
        final NvViewNode n = nodes.remove(nodeId);
        if (n == null) return;
        byView.remove(n.view);
        stackingPromotion.forget(n);
        scrollSync.remove(n);
        if (n.kind == Kind.SCROLL) NvBoxViews.endUserScroll(n.view);
        if (n.style.focusBound) { n.view.setOnFocusChangeListener(null); n.style.focusBound = false; }
        NvViewStyle.clearBoxOutline(n.view, n.style);
        NvComponentSync.detach(n);
    }

    /** Creates or restyles node {@code i}; {@code true} when its view was (re-)created. */
    private boolean upsert(SceneReader s, FrameHost surface, int i, boolean full) {
        if (!s.isLive(i) || s.isInline(i) || SceneSemantics.displayContents(s, i)) return false;
        if (i == SceneSemantics.ROOT_INDEX) {
            NvViewStyle.applyBox(root, rootStyle, tables, s, i, density, false, false, surface, shadowMaskCache);
            overlayLayer.contentRoot().setEnabled(!SceneSemantics.ownDisabled(s, tables, i));
            stackingPromotion.syncRootOrderedContainer(this, s, i);
            return false;
        }
        final int id = s.nodeId(i);
        final int compSlot = components.resolveSlot(s, i);
        if (compSlot >= 0) return NvComponentSync.upsertComponent(this, s, surface, i, id, compSlot, full);
        final Kind rawKind = SceneSemantics.kindOf(s, tables, i);
        // Paragraph roots containing inline widget boxes (`Display::InlineBlock | InlineFlex`) host
        // their paragraph text in `ownText` and mount the embedded widgets as child views.
        final Kind kind = (rawKind == Kind.TEXT && SceneSemantics.hasBoxChildren(s, i)) ? Kind.CONTAINER : rawKind;
        final int axes = kind == Kind.SCROLL ? tables.scroll.u32(s.rowOf(tables.scroll, i), NvTables.Scroll.AXES) : 0;
        NvViewNode n = nodes.get(id);
        final boolean created = n == null || n.component != null || n.kind != kind || n.axes != axes;
        if (created) {
            if (n != null) drop(id);
            n = install(id, create(kind, axes, id, surface));
        }
        NvViewStyle.applyBox(n.view, n.style, tables, s, i, density, false, false, surface, shadowMaskCache);
        final boolean pressable = SceneSemantics.hasPressEvent(s, tables, i);
        final boolean focusable = n.takesFocus = NvViewStyle.applyFocusFact(n.view, n.style, s.facts().focusableAt(i));
        NvViewA11y.apply(n.view, n.style, tables, s, i, id, surface, pressable, focusable, false);
        if (kind == Kind.TEXT) {
            final TextView tv = (TextView) n.view;
            NvViewText.applyText(tv, textStyle.resolve(s, tables, i), s.facts().layoutDirectionAt(i), fontScale, s, surface);
            NvViewText.applyTextSelectable(tv, n.style, textStyle.userSelect);
        } else if (kind == Kind.SCROLL) {
            NvViewStyle.applyScrollOverscroll(n, s, tables, i, axes, density);
        }
        bindPress(n, pressable && !SceneSemantics.disabled(s, tables, i), surface);
        bindFocus(n, focusable, SceneSemantics.keepFocusOnPress(s, tables, i), surface);
        if (kind == Kind.TEXT) {
            NvViewText.syncLeafText((TextView) n.view, s, tables, i, density, fontScale, surface);
        } else {
            NvViewText.syncOwnText(context, prealloc, n, s, tables, i, textStyle, pressable, density, fontScale, surface);
        }
        onNodeUpsertedForStacking(s, i, n);
        return created;
    }

    void markStackingStructuralChange() { stackingPromotion.markStructuralChange(); }

    void onNodeUpsertedForStacking(SceneReader s, int i, NvViewNode n) {
        final int parentIdx = SceneSemantics.boxParentIndex(s, i);
        n.sceneParentId = parentIdx > 0 ? s.nodeId(parentIdx) : 0;
        n.interactiveActivation = SceneActivation.isInteractiveActivationIndex(s, tables, i);
        stackingPromotion.noteNode(n, s, tables, i);
        stackingPromotion.syncOrderedContainer(this, s, i, n);
    }

    NvViewNode install(int id, NvViewNode next) { nodes.put(id, next); byView.put(next.view, next); return next; }

    private NvViewNode create(Kind kind, int axes, int id, FrameHost surface) {
        switch (kind) {
            case TEXT: return new NvViewNode(id, kind, prealloc.acquireText(context), null, 0);
            case SCROLL: return scrollSync.createScroll(this, id, axes, surface);
            default: {
                final NvBoxViews.BoxFrameLayout frame = prealloc.acquireBox(context);
                return new NvViewNode(id, kind, frame, frame, 0);
            }
        }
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

    void bindFocus(NvViewNode n, boolean focusable, boolean keepFocusOnPress, FrameHost surface) {
        if (n.component instanceof NvAndroidNativeViewComponent) return;
        n.style.keepFocusOnPress = keepFocusOnPress;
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

    boolean isSubtreeDisabled(View view) { return NvViewStyle.isSubtreeDisabled(view, root); }

    private void reconcileChildren(SceneReader s, int i) {
        final NvViewNode parent = i == SceneSemantics.ROOT_INDEX ? null : nodes.get(s.nodeId(i));
        final ViewGroup host = i == SceneSemantics.ROOT_INDEX ? overlayLayer.contentRoot() : (parent == null ? null : parent.content);
        if (host == null) return;
        desired.clear();
        if (parent != null && parent.ownText != null) desired.add(parent.ownText);
        collectChildViews(s, i, 0);
        if (stackingPromotion.hasPromoted()) {
            stackingPromotion.appendPromotedForHost(this, s.nodeId(i), desired);
        }
        stackingPromotion.sortDesiredChildren(this, s, desired);
        if (!NvViewStyle.reorderChildrenNonDestructive(host, desired)) return;
        stackingPromotion.markStructuralChange();
        markEnclosingScrollLayoutDirty(s, i);
    }

    void markEnclosingScrollLayoutDirty(SceneReader s, int startIndex) {
        for (int cur = startIndex, depth = 0; cur > SceneSemantics.ROOT_INDEX && depth < s.nodeCapacity(); depth++) {
            final NvViewNode node = nodes.get(s.nodeId(cur));
            if (node != null && node.kind == Kind.SCROLL) {
                scrollSync.markLayoutDirty(node, pass);
                return;
            }
            if (SceneSemantics.isHoisted(s, cur)) return;
            cur = SceneSemantics.boxParentIndex(s, cur);
        }
    }

    private void collectChildViews(SceneReader s, int i, int depth) {
        if (depth >= s.nodeCapacity()) return;
        for (int k = 0; k < s.childCount(i); k++) {
            final int cid = s.childId(i, k);
            final int cIdx = s.resolve(cid);
            if (cIdx < 0 || SceneSemantics.isHoisted(s, cIdx)) continue;
            if (s.isInline(cIdx) || SceneSemantics.displayContents(s, cIdx)) {
                collectChildViews(s, cIdx, depth + 1);
                continue;
            }
            final NvViewNode child = nodes.get(cid);
            if (child != null && !child.hostedElsewhere && child.stackingHostId == 0) desired.add(child.view);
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
        if (n == null || n.hostedElsewhere) return;
        final int parentIndex = SceneSemantics.boxParentIndex(s, i);
        final boolean nested = parentIndex > 0 && parentIndex != SceneSemantics.ROOT_INDEX;
        final float x = SceneSemantics.finite(s.x(i) - (nested ? s.x(parentIndex) : 0f), 0f);
        final float y = SceneSemantics.finite(s.y(i) - (nested ? s.y(parentIndex) : 0f), 0f);
        final float w = Math.max(0f, SceneSemantics.finite(s.width(i), 0f));
        final float h = Math.max(0f, SceneSemantics.finite(s.height(i), 0f));
        if (n.kind == Kind.SCROLL) scrollSync.sizeScrollOnce(n, pass);
        float parentRtlShift = 0f;
        if (nested) {
            final NvViewNode parent = nodes.get(s.nodeId(parentIndex));
            if (parent != null && parent.kind == Kind.SCROLL) {
                scrollSync.sizeScrollOnce(parent, pass);
                parentRtlShift = parent.rtlOriginShiftDp;
            }
        }
        final int wPx = NvViewStyle.px(w, density);
        final int hPx = NvViewStyle.px(h, density);
        n.sceneParentId = parentIndex > 0 ? s.nodeId(parentIndex) : 0;
        stackingPromotion.noteNode(n, s, tables, i);
        final boolean promoted = n.stackingHostId != 0;
        if (promoted) stackingPromotion.updatePromotedOrigin(this, s, n, i, n.stackingHostId);
        final int leftPx = NvViewStyle.px(promoted ? n.promotedX : x + parentRtlShift, density);
        final int topPx = NvViewStyle.px(promoted ? n.promotedY : y, density);
        NvViewText.bindTextHandoff(n, textMeasurer, wPx);
        applyNodeTransformAndDescendants(s, i, n, wPx, hPx);
        final ViewGroup.LayoutParams current = n.view.getLayoutParams();
        final boolean marginMatches = current instanceof FrameLayout.LayoutParams
                && ((FrameLayout.LayoutParams) current).leftMargin == leftPx
                && ((FrameLayout.LayoutParams) current).topMargin == topPx;
        if (!forcePlace && x == n.x && y == n.y && w == n.w && h == n.h && marginMatches) {
            if (nested && n.view.isLayoutRequested()) markEnclosingScrollLayoutDirty(s, parentIndex);
            return;
        }
        if ((x != n.x || y != n.y) && stackingPromotion.hasPromoted()) stackingPromotion.markStructuralChange();
        n.x = x; n.y = y; n.w = w; n.h = h;
        final FrameLayout.LayoutParams lp = current instanceof FrameLayout.LayoutParams
                ? (FrameLayout.LayoutParams) current : new FrameLayout.LayoutParams(0, 0);
        lp.width = wPx; lp.height = hPx;
        lp.leftMargin = leftPx; lp.topMargin = topPx;
        lp.gravity = Gravity.TOP | Gravity.START; n.view.setLayoutParams(lp);
        if (nested) markEnclosingScrollLayoutDirty(s, parentIndex);
    }

    private void applyNodeTransformAndDescendants(SceneReader s, int i, NvViewNode n, int wPx, int hPx) {
        final boolean was3D = n.had3DContext;
        applySingleNodeTransform(s, i, n, wPx, hPx);
        final boolean is3D = n.transform.isPreserve3D() || n.transform.hasPerspective();
        n.had3DContext = is3D;
        if (was3D || is3D) refresh3DDescendants(s, i, 0);
    }

    private void applySingleNodeTransform(SceneReader s, int i, NvViewNode n, int wPx, int hPx) {
        n.transform.read(s, tables.transform, i);
        final boolean hasStage = n.transform.stagePerspectiveOrigin(s, tables.transform, i, scratchAncTransform, stagePerspScratch);
        final boolean culled = n.transform.isBackfaceCulled(s, tables.transform, i, backfaceScratch) && !n.transform.isPreserve3D();
        NvViewTransform.apply(n.view, n.transform, wPx, hPx, density,
                stagePerspScratch[0], hasStage, stagePerspScratch[1], stagePerspScratch[2], culled, n);
    }

    /** Refreshes descendants through {@code display: contents} and nested {@code preserve-3d} chains. */
    private void refresh3DDescendants(SceneReader s, int idx, int depth) {
        if (depth >= 16) return;
        for (int k = 0, n = s.childCount(idx); k < n; k++) {
            final int cid = s.childId(idx, k);
            final int ci = s.resolve(cid);
            if (ci <= 0 || !s.isLive(ci) || s.isInline(ci) || SceneSemantics.isHoisted(s, ci)) continue;
            if (SceneSemantics.displayContents(s, ci)) { refresh3DDescendants(s, ci, depth + 1); continue; }
            final NvViewNode cn = nodes.get(cid);
            if (cn == null) continue;
            final boolean childWas3D = cn.had3DContext;
            applySingleNodeTransform(s, ci, cn,
                    NvViewStyle.px(Math.max(0f, SceneSemantics.finite(s.width(ci), 0f)), density),
                    NvViewStyle.px(Math.max(0f, SceneSemantics.finite(s.height(ci), 0f)), density));
            final boolean childIs3D = cn.transform.isPreserve3D() || cn.transform.hasPerspective();
            cn.had3DContext = childIs3D;
            if (childWas3D || childIs3D) refresh3DDescendants(s, ci, depth + 1);
        }
    }

    static long now() { return System.nanoTime() / 1000L; }
}
