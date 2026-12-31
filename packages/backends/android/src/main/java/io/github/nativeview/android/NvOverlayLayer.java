package io.github.nativeview.android;

import android.content.Context;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;

import io.github.nativeview.android.internal.NvBoxViews;
import io.github.nativeview.android.internal.NvViewNode;
import io.github.nativeview.android.internal.NvViewStyle;
import io.github.nativeview.android.internal.NvViewTransform;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.OverlayFocusRestore;
import io.github.nativeview.host.OverlaySlab;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.Transform2D;
import io.github.nativeview.host.generated.NvRuntimeAbi;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Manages the persistent bottom {@code contentRoot} and top {@code overlayRoot} layers inside the
 * embedder-owned {@code root} {@link FrameLayout} so open top-layer overlays escape ancestor
 * clipping/transforms, stack scrims + portals in exact z-order, and isolate background Views from
 * focus, IME, touch, scroll, and TalkBack accessibility while a modal is open.
 *
 * <p>Which overlay is modal and which one a close request reaches are runtime scene facts
 * ({@code topmost_modal}, {@code close_target}); this layer never derives them from overlay flags.
 * A primary pointer DOWN resolves once, in {@link PressLayer}, through the shared
 * {@link OverlaySlab#pressOutcome}. Scrims only paint the overlay item's own {@code backdrop_color}.
 */
final class NvOverlayLayer {
    /** The touch hit no node of the core: the views decide, and if none takes it, what is behind the surface. */
    static final int RAW_PASS = 0;
    /** Only the core gets this touch. */
    static final int RAW_SWALLOW = 1;
    /** From here on only the core gets it, and the views hear that it was cancelled. */
    static final int RAW_CANCEL_CHILDREN = 2;
    /** The views get it too, and the surface keeps the gesture also if none takes it: the core waits for its end. */
    static final int RAW_KEEP = 3;

    private final Context context;
    private final FrameLayout root;
    private final FrameLayout contentRoot;
    private final NvOverlayPressLayer overlayRoot;
    private final NvFocusHolderView focusHolder;
    private final List<View> scrimPool = new ArrayList<>();
    private final List<View> desired = new ArrayList<>();
    private int modal;
    private int closeTarget;
    private boolean hasBackHandler;
    private int virtualFocusedNodeId;
    private final Map<Integer, Integer> inlineFocusOwners = new HashMap<>();
    /** Shared top-layer focus bookkeeping (nested modals, popovers inside modals, removed openers). */
    private final OverlayFocusRestore overlayFocus = new OverlayFocusRestore();
    /** Reusable zero-alloc focus host adapter bound for each {@link #reconcile}/{@link #afterFrame}. */
    private final FocusHostAdapter focusHost = new FocusHostAdapter();
    private int framesSettled;
    private final Transform2D.BackfaceScratch backfaceScratch = new Transform2D.BackfaceScratch();

    NvOverlayLayer(Context context, FrameLayout root) {
        this.context = context;
        this.root = root;
        this.contentRoot = NvBoxViews.newBoxView(context);
        this.overlayRoot = new NvOverlayPressLayer(context, focusHost);
        this.focusHolder = new NvFocusHolderView(context);
        ensureMounted();
    }

    FrameLayout contentRoot() { ensureMounted(); return contentRoot; }
    FrameLayout overlayRoot() { ensureMounted(); return overlayRoot; }
    /** The topmost open modal overlay node id, or {@code 0} when no modal is open. */
    int topmostModal() { return modal; }
    /** The {@code close_target} fact: non-zero iff a forwarded {@code Escape} / {@code GoBack} closes it. */
    int closeTarget() { return closeTarget; }
    /** Whether the runtime's {@code back_handler} fact is non-zero (KeyDown default action / listener). */
    boolean hasBackHandler() { return hasBackHandler; }
    /** Consumes whether the immediately preceding raw touch release already targeted a node in core. */
    boolean consumeRawPointerRelease(View target) { return overlayRoot.consumeRawPointerRelease(target); }
    /** Clears or queues per-target raw touch release suppression once `dispatchTouchEvent` unwinds. */
    void finishRawTouchDispatch(boolean attachedToWindow) { overlayRoot.finishRawTouchDispatch(attachedToWindow, root); }
    /** Immediately clears any pending raw touch release suppression. */
    void clearRawPointerRelease() { overlayRoot.clearRawPointerRelease(); }

    int virtualFocusedNodeId() { return virtualFocusedNodeId; }

    void clearVirtualFocus(FrameHost surface) {
        final int prev = virtualFocusedNodeId;
        if (prev == 0) return;
        virtualFocusedNodeId = 0;
        if (surface != null) surface.send(r -> r.blur(prev, NvSceneRenderer.now()));
    }

    boolean focusVirtualNode(int nodeId, FrameHost surface, NvSceneRenderer renderer) {
        if (nodeId == 0) { clearVirtualFocus(surface); return false; }
        final int prevVirtual = virtualFocusedNodeId;
        final View curFocus = root.findFocus();
        final int prevReal = prevVirtual == 0 ? renderer.nodeIdOf(curFocus) : 0;
        final Integer ownerId = inlineFocusOwners.get(nodeId);
        final View hostView = ownerId != null && renderer.viewOf(ownerId) != null ? renderer.viewOf(ownerId) : root;
        if (hostView != curFocus) {
            renderer.quietly(() -> {
                if (!hostView.isFocusable()) hostView.setFocusable(true);
                if (!hostView.isFocusableInTouchMode()) hostView.setFocusableInTouchMode(true);
                hostView.requestFocus();
            });
        }
        virtualFocusedNodeId = nodeId;
        if (surface != null && nodeId != prevVirtual) {
            surface.send(r -> {
                final long ts = NvSceneRenderer.now();
                final int prev = prevVirtual != 0 ? prevVirtual : prevReal;
                if (prev != 0 && prev != nodeId) r.blur(prev, ts);
                r.focus(nodeId, ts);
            });
        }
        return true;
    }

    private void syncInlineFocusOwners(SceneReader s, FrameHost surface) {
        inlineFocusOwners.clear();
        for (int i = 1, cap = s.nodeCapacity(); i < cap; i++) {
            if (!s.isLive(i) || !s.isInline(i) || s.facts().focusableAt(i) == 0) continue;
            int p = s.parent(i), hops = 0;
            while (p != 0 && hops++ < cap) {
                final int pIdx = s.resolve(p);
                if (pIdx <= 0) { p = 0; break; }
                if (!s.isInline(pIdx)) break;
                p = s.parent(pIdx);
            }
            inlineFocusOwners.put(s.nodeId(i), p);
        }
        if (virtualFocusedNodeId != 0) {
            final int vIdx = s.resolve(virtualFocusedNodeId);
            if (vIdx < 0 || s.facts().focusableAt(vIdx) == 0) clearVirtualFocus(surface);
        }
    }

    /** Forwards a surface-level touch event to core before any child View sees it. */
    int dispatchRawTouch(MotionEvent ev, NvSceneRenderer renderer) {
        return overlayRoot.dispatchRawTouch(ev, root, contentRoot, renderer);
    }

    /** True when an in-flight move may probe native ScrollViews before core's ScrollDrag arena. */
    boolean canDeferRawMoveToNativeScroll() {
        return overlayRoot.canDeferRawMoveToNativeScroll();
    }

    /** Cancels core's active raw pointer stream after a native Android ScrollView claimed the drag. */
    void yieldRawTouchToNativeScroll(MotionEvent ev) {
        overlayRoot.yieldRawTouchToNativeScroll(ev);
    }

    /** Forwards surface-level mouse/stylus hover events to core. */
    void dispatchRawGenericMotion(MotionEvent ev) { overlayRoot.dispatchRawGenericMotion(ev); }

    void ensureMounted() {
        final FrameLayout.LayoutParams match =
                new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT);
        if (contentRoot.getParent() != root) {
            NvViewStyle.detach(contentRoot);
            root.addView(contentRoot, 0, match);
        }
        if (focusHolder.getParent() != root) {
            NvViewStyle.detach(focusHolder);
            // It has a size, because a view without one takes no focus, and lies where the arrow keys find everything from.
            root.addView(focusHolder, 1, new FrameLayout.LayoutParams(1, 1));
        }
        if (overlayRoot.getParent() != root) {
            NvViewStyle.detach(overlayRoot);
            root.addView(overlayRoot, match);
        } else if (root.getChildCount() > 0 && root.getChildAt(root.getChildCount() - 1) != overlayRoot) {
            overlayRoot.bringToFront();
        }
    }

    void reconcile(
            SceneReader s,
            Map<Integer, NvViewNode> nodes,
            FrameHost surface,
            float density,
            int focusedBefore,
            NvSceneRenderer renderer,
            boolean forcePlace) {
        ensureMounted();
        desired.clear();
        int scrimIdx = 0;
        final int nextModal = s.facts().topmostModal();
        closeTarget = s.facts().closeTarget();
        hasBackHandler = s.facts().backHandler() != 0;
        final OverlaySlab ov = s.overlays();
        overlayRoot.bind(ov, surface, density);
        // Overlays below the topmost modal are inert like the content beneath them.
        boolean belowModal = nextModal != 0;

        for (int k = 0; k < ov.count(); k++) {
            final int ovId = ov.nodeId(k);
            if (ovId == nextModal) belowModal = false;
            final NvViewNode node = nodes.get(ovId);
            if (node == null) continue;
            if (ov.hasBackdropScrim(k)) {
                final View scrim;
                if (scrimIdx < scrimPool.size()) {
                    scrim = scrimPool.get(scrimIdx);
                } else {
                    scrim = new View(context);
                    scrim.setFocusable(false);
                    scrim.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
                    scrim.setLayoutParams(new FrameLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
                    scrimPool.add(scrim);
                }
                scrimIdx++;
                scrim.setBackgroundColor(ov.backdropArgb(k));
                desired.add(scrim);
            }
            setInert(node.view, belowModal);

            final float x = ov.x(k);
            final float y = ov.y(k);
            final float w = Math.max(0f, ov.width(k));
            final float h = Math.max(0f, ov.height(k));
            final int wPx = NvViewStyle.px(w, density);
            renderer.bindTextHandoff(node, wPx);
            final int ovIdx = s.resolve(ovId);
            node.transform.read(s, renderer.tables().transform, ovIdx);
            final boolean culled = node.transform.isBackfaceCulled(s, renderer.tables().transform, ovIdx, backfaceScratch)
                    && !node.transform.isPreserve3D();
            // Hoisted top-layer roots break ancestor perspective stages (own perspective still applies).
            NvViewTransform.apply(node.view, node.transform, wPx, NvViewStyle.px(h, density), density,
                    0f, false, 0f, 0f, culled, node);
            if (forcePlace || x != node.x || y != node.y || w != node.w || h != node.h || node.view.getParent() != overlayRoot) {
                node.x = x;
                node.y = y;
                node.w = w;
                node.h = h;
                final ViewGroup.LayoutParams current = node.view.getLayoutParams();
                final FrameLayout.LayoutParams lp = current instanceof FrameLayout.LayoutParams
                        ? (FrameLayout.LayoutParams) current : new FrameLayout.LayoutParams(0, 0);
                lp.width = wPx;
                lp.height = NvViewStyle.px(h, density);
                lp.leftMargin = NvViewStyle.px(x, density);
                lp.topMargin = NvViewStyle.px(y, density);
                lp.gravity = Gravity.TOP | Gravity.START;
                node.view.setLayoutParams(lp);
            }
            desired.add(node.view);
        }

        boolean same = overlayRoot.getChildCount() == desired.size();
        for (int i = 0; same && i < desired.size(); i++) same = overlayRoot.getChildAt(i) == desired.get(i);
        if (!same) {
            for (int i = 0; i < desired.size(); i++) {
                final View v = desired.get(i);
                if (i < overlayRoot.getChildCount() && overlayRoot.getChildAt(i) == v) continue;
                NvViewStyle.detach(v);
                overlayRoot.addView(v, Math.min(i, overlayRoot.getChildCount()));
            }
            while (overlayRoot.getChildCount() > desired.size()) {
                overlayRoot.removeViewAt(overlayRoot.getChildCount() - 1);
            }
        }

        setInert(contentRoot, nextModal != 0);
        modal = nextModal;
        syncInlineFocusOwners(s, surface);
    }

    /**
     * Takes the native focus from element {@code focused} ({@code node}, unless it has no view of its own) before frame
     * {@code s} takes its view away or disables it. Returns whether the element gives it up.
     */
    boolean holdFocus(SceneReader s, int focused, NvViewNode node, boolean isNewScene) {
        if (focused == 0 || (!isNewScene && OverlayFocusRestore.takesFocus(s, focused))) return false;
        // The engine does not know everything that has a focus (a page in a web view).
        if (!isNewScene && node != null && !node.takesFocus && s.resolve(focused) > 0) return false;
        focusHolder.take();
        return true;
    }

    /**
     * Hands the focus on after a frame: into an opened modal, back to an opener, or where the engine moved it. An element that
     * {@code isGivenUp} does not keep it, also if there is no other one for it.
     */
    void settleFocus(SceneReader s, FrameHost surface, int focusedBefore, boolean isGivenUp, NvSceneRenderer renderer) {
        final int frame = ++framesSettled;
        focusHost.bind(surface, renderer);
        overlayFocus.settleHost(s, focusedBefore, focusHost);
        // A frame inside of this one had the last word.
        if (isGivenUp && frame == framesSettled && focusedBefore != 0 && focusHost.focusedNode() == focusedBefore) focusHost.clearFocus();
    }

    /** Completes a deferred modal focus trap once {@code RuntimeSurface.inFrame} has cleared. */
    void afterFrame(FrameHost surface, NvSceneRenderer renderer) {
        focusHost.bind(surface, renderer);
        overlayFocus.completePendingTrap(focusHost);
    }

    private final class FocusHostAdapter implements OverlayFocusRestore.FocusHost {
        private FrameHost surface;
        private NvSceneRenderer renderer;

        /** It stays bound: a focus callback can bring another frame, or close the surface, while the outer one still needs this. */
        void bind(FrameHost surface, NvSceneRenderer renderer) { this.surface = surface; this.renderer = renderer; }

        @Override public int focusedNode() { return renderer.focusedNodeId(root.findFocus()); }
        /** What takes the focus from keys only gets none in touch mode: asking for it would end that mode of the window. */
        @Override public boolean focusNode(int nodeId) {
            final View view = renderer.viewOf(nodeId);
            if (view != null && view.isInTouchMode() && view.isFocusable() && !view.isFocusableInTouchMode()) return false;
            return renderer.focusNode(nodeId, surface);
        }
        @Override public void clearFocus() {
            clearVirtualFocus(surface);
            if (focusHolder.take()) return;
            final View focused = root.findFocus();
            if (focused != null) focused.clearFocus();
            contentRoot.clearFocus();
        }
        @Override public int focusTraverseFirst(int[] t, int[] f) {
            return surface.focusTraverse(0, NvRuntimeAbi.FOCUS_DIR_FIRST, NvRuntimeAbi.FOCUS_TRAVERSE_SCROLL_INTO_VIEW, t, f);
        }
    }

    void clear() {
        overlayRoot.clearRawPointerRelease();
        overlayRoot.removeAllViews();
        contentRoot.removeAllViews();
        scrimPool.clear();
        overlayRoot.bind(null, null, 1f);
        modal = 0;
        closeTarget = 0;
        hasBackHandler = false;
        virtualFocusedNodeId = 0;
        inlineFocusOwners.clear();
        overlayFocus.clear();
        setInert(contentRoot, false);
    }

    /** TalkBack hides and focus skips an inert subtree; {@link NvOverlayPressLayer} blocks its touches. */
    private static void setInert(View v, boolean inert) {
        v.setImportantForAccessibility(inert
                ? View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS : View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
        if (v instanceof ViewGroup) {
            ((ViewGroup) v).setDescendantFocusability(inert
                    ? ViewGroup.FOCUS_BLOCK_DESCENDANTS : ViewGroup.FOCUS_AFTER_DESCENDANTS);
        }
    }
}
