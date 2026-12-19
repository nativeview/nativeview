package io.github.nativeview.android;

import android.content.Context;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.widget.FrameLayout;

import io.github.nativeview.android.internal.NvBoxViews;
import io.github.nativeview.android.internal.NvViewNode;
import io.github.nativeview.android.internal.NvViewStyle;
import io.github.nativeview.android.internal.NvViewTransform;
import io.github.nativeview.host.CloseBatch;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.OverlayFocusRestore;
import io.github.nativeview.host.OverlaySlab;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;

import java.lang.ref.WeakReference;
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
    static final int RAW_PASS = 0;
    static final int RAW_SWALLOW = 1;
    static final int RAW_CANCEL_CHILDREN = 2;

    private final Context context;
    private final FrameLayout root;
    private final FrameLayout contentRoot;
    private final PressLayer overlayRoot;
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

    NvOverlayLayer(Context context, FrameLayout root) {
        this.context = context;
        this.root = root;
        this.contentRoot = NvBoxViews.newBoxView(context);
        this.overlayRoot = new PressLayer(context);
        ensureMounted();
    }

    FrameLayout contentRoot() { ensureMounted(); return contentRoot; }
    FrameLayout overlayRoot() { ensureMounted(); return overlayRoot; }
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
            NvViewTransform.apply(node.view, node.transform.read(s, renderer.tables().transform, s.resolve(ovId)),
                    wPx, NvViewStyle.px(h, density), density);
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
        focusHost.bind(surface, renderer);
        try {
            overlayFocus.settleHost(s, focusedBefore, focusHost);
        } finally {
            focusHost.unbind();
        }
    }

    /** Completes a deferred modal focus trap once {@code RuntimeSurface.inFrame} has cleared. */
    void afterFrame(FrameHost surface, NvSceneRenderer renderer) {
        focusHost.bind(surface, renderer);
        try {
            overlayFocus.completePendingTrap(focusHost);
        } finally {
            focusHost.unbind();
        }
    }

    private final class FocusHostAdapter implements OverlayFocusRestore.FocusHost {
        private FrameHost surface;
        private NvSceneRenderer renderer;

        void bind(FrameHost surface, NvSceneRenderer renderer) { this.surface = surface; this.renderer = renderer; }
        void unbind() { this.surface = null; this.renderer = null; }

        @Override public int focusedNode() { return renderer.focusedNodeId(root.findFocus()); }
        @Override public boolean focusNode(int nodeId) { return renderer.focusNode(nodeId, surface); }
        @Override public void clearFocus() {
            clearVirtualFocus(surface);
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
        focusHost.unbind();
        setInert(contentRoot, false);
    }

    /** TalkBack hides and focus skips an inert subtree; {@link PressLayer} blocks its touches. */
    private static void setInert(View v, boolean inert) {
        v.setImportantForAccessibility(inert
                ? View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS : View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
        if (v instanceof ViewGroup) {
            ((ViewGroup) v).setDescendantFocusability(inert
                    ? ViewGroup.FOCUS_BLOCK_DESCENDANTS : ViewGroup.FOCUS_AFTER_DESCENDANTS);
        }
    }

    /**
     * The overlay root: it resolves every gesture's first DOWN once against the open overlays
     * ({@link OverlaySlab#pressOutcome} on the runtime's press hit (the deepest painted node), the shared "hide popovers
     * until" rule) before any child sees it:
     * <ul>
     *   <li>light dismiss: a primary press ({@link #isPrimaryPress}) sends {@code close} to every
     *       dismissed overlay in one batch; behind a modal barrier the gesture is swallowed either
     *       way, otherwise it reaches what lies beneath;</li>
     *   <li>blocked by a modal: the whole gesture is swallowed (nothing beneath scrolls);</li>
     *   <li>inside an overlay: its views get the gesture, which never falls through to the content
     *       beneath;</li>
     *   <li>none: ordinary dispatch.</li>
     * </ul>
     */
    private static final class PressLayer extends NvBoxViews.BoxFrameLayout {
        private OverlaySlab overlays;
        private FrameHost surface;
        private float density = 1f;
        /** The current gesture is swallowed whole. */
        private boolean blocking;
        /** The current gesture started inside an overlay: consumed even when no view handles it. */
        private boolean inside;
        /** Overlays the current press light-dismisses, front to back (reused: no per-press allocation). */
        private final CloseBatch closes = new CloseBatch();
        private final int[] dispOut = new int[2];
        private final float[] extScratch = new float[7];
        private static final int MAX_PENDING_RELEASES = 16;

        private static final class PendingRawRelease {
            final WeakReference<View> target;
            final Runnable expire;
            PendingRawRelease(View v, Runnable expire) {
                this.target = new WeakReference<>(v);
                this.expire = expire;
            }
        }

        private final ArrayList<PendingRawRelease> pendingReleases = new ArrayList<>(4);
        private boolean rawHandledRelease;
        private boolean inRawTouchUp;
        private boolean rawClaimed;
        private boolean rawForwardedToChildren;
        private boolean rawYielded;
        private int prevButtons;

        PressLayer(Context context) { super(context); }
        void bind(OverlaySlab overlays, FrameHost surface, float density) { this.overlays = overlays; this.surface = surface; this.density = density; }

        boolean consumeRawPointerRelease(View target) {
            if (inRawTouchUp && rawHandledRelease) {
                rawHandledRelease = false;
                return true;
            }
            if (target == null || pendingReleases.isEmpty()) return false;
            for (int i = 0; i < pendingReleases.size(); ) {
                final PendingRawRelease entry = pendingReleases.get(i);
                final View v = entry.target.get();
                if (v == null) {
                    removeCallbacks(entry.expire);
                    pendingReleases.remove(i);
                    continue;
                }
                if (v == target) {
                    removeCallbacks(entry.expire);
                    pendingReleases.remove(i);
                    return true;
                }
                i++;
            }
            return false;
        }

        void finishRawTouchDispatch(boolean attachedToWindow, View surfaceRoot) {
            final boolean hadRelease = rawHandledRelease;
            rawHandledRelease = false;
            inRawTouchUp = false;
            if (!attachedToWindow) {
                clearPendingReleases();
                return;
            }
            if (!hadRelease) return;
            final View pressed = findPressedClickable(surfaceRoot);
            if (pressed == null) return;
            if (pendingReleases.size() >= MAX_PENDING_RELEASES) {
                final PendingRawRelease oldest = pendingReleases.remove(0);
                removeCallbacks(oldest.expire);
            }
            final PendingRawRelease[] holder = new PendingRawRelease[1];
            final Runnable expire = () -> pendingReleases.remove(holder[0]);
            holder[0] = new PendingRawRelease(pressed, expire);
            if (post(expire)) pendingReleases.add(holder[0]);
        }

        void clearRawPointerRelease() {
            inRawTouchUp = false;
            rawHandledRelease = false;
            rawYielded = false;
            clearPendingReleases();
        }

        private void clearPendingReleases() {
            for (int i = 0; i < pendingReleases.size(); i++) {
                removeCallbacks(pendingReleases.get(i).expire);
            }
            pendingReleases.clear();
        }

        private static View findPressedClickable(View v) {
            if (v == null || v.getVisibility() != View.VISIBLE) return null;
            if (v instanceof ViewGroup) {
                final ViewGroup vg = (ViewGroup) v;
                for (int i = vg.getChildCount() - 1; i >= 0; i--) {
                    final View hit = findPressedClickable(vg.getChildAt(i));
                    if (hit != null) return hit;
                }
            }
            return v.isPressed() && v.isClickable() ? v : null;
        }

        @Override
        protected void onDetachedFromWindow() {
            clearRawPointerRelease();
            super.onDetachedFromWindow();
        }

        private static int pointerTypeOf(MotionEvent ev, int idx) {
            final int tool = ev.getToolType(idx);
            if (tool == MotionEvent.TOOL_TYPE_STYLUS || tool == MotionEvent.TOOL_TYPE_ERASER) {
                return NvAbi.POINTER_TYPE_PEN;
            }
            if (tool == MotionEvent.TOOL_TYPE_MOUSE) return NvAbi.POINTER_TYPE_MOUSE;
            return NvAbi.POINTER_TYPE_TOUCH;
        }

        private static int buttonsOf(MotionEvent ev, int kind) {
            int b = 0;
            final int bs = ev.getButtonState();
            if ((bs & MotionEvent.BUTTON_PRIMARY) != 0) b |= 1;
            if ((bs & MotionEvent.BUTTON_SECONDARY) != 0) b |= 2;
            if ((bs & MotionEvent.BUTTON_TERTIARY) != 0) b |= 4;
            if (b == 0 && (kind == NvAbi.INTERACTION_EVENT_POINTER_DOWN || kind == NvAbi.INTERACTION_EVENT_POINTER_MOVE)) {
                b = 1;
            }
            return b;
        }

        private int buttonCodeOf(MotionEvent ev, int buttons) {
            final int ab = ev.getActionButton();
            if (ab == MotionEvent.BUTTON_SECONDARY) return 2;
            if (ab == MotionEvent.BUTTON_TERTIARY) return 1;
            if (ab == MotionEvent.BUTTON_PRIMARY) return 0;
            final int changed = buttons ^ prevButtons;
            if ((changed & 2) != 0) return 2;
            if ((changed & 4) != 0) return 1;
            if ((changed & 1) != 0) return 0;
            if ((buttons & 2) != 0) return 2;
            if ((buttons & 4) != 0) return 1;
            return 0;
        }

        private int forwardPointerSample(MotionEvent ev, int idx, int kind, int button, int buttons) {
            final FrameHost s = surface;
            if (s == null || !s.handlesRawPointer()) return 0;
            final float x = ev.getX(idx) / density;
            final float y = ev.getY(idx) / density;
            final int pid = ev.getPointerId(idx);
            final int ptype = pointerTypeOf(ev, idx);
            final long tsUs = ev.getEventTime() * 1000L;
            final float pressure = ev.getPressure(idx);
            final float[] ext;
            if (pressure > 0f && Float.isFinite(pressure)) {
                extScratch[0] = Math.min(1f, Math.max(0f, pressure));
                for (int k = 1; k < 7; k++) extScratch[k] = 0f;
                ext = extScratch;
            } else {
                ext = null;
            }
            final int flags = (button & 7) << NvAbi.EVENT_FLAG_BUTTON_SHIFT;
            dispOut[0] = 0;
            dispOut[1] = 0;
            s.sendEx(r -> r.pointerRaw(kind, tsUs, x, y, pid, buttons, ptype, flags, ext), dispOut);
            return dispOut[1];
        }

        private boolean shouldYieldToNativePointer(MotionEvent ev, FrameHost s) {
            final OverlaySlab ov = overlays;
            if (ov == null || ov.count() == 0) return true;
            final float x = ev.getX() / density;
            final float y = ev.getY() / density;
            closes.clear();
            final long press = ov.pressOutcome(x, y, s.pressHit(x, y), closes);
            final int kind = OverlaySlab.pressKind(press);
            if (kind == OverlaySlab.PRESS_BLOCKED_BY_MODAL) return false;
            if (kind == OverlaySlab.PRESS_LIGHT_DISMISS) {
                if (OverlaySlab.pressBarrier(press)) return false;
                if (isPrimaryPress(ev)) closes.dispatchClose(s, NvSceneRenderer.now());
            }
            return true;
        }

        boolean canDeferRawMoveToNativeScroll() {
            return surface != null && surface.handlesRawPointer() && !rawClaimed && !rawYielded;
        }

        void yieldRawTouchToNativeScroll(MotionEvent ev) {
            if (rawYielded) return;
            rawYielded = true;
            rawClaimed = false;
            rawHandledRelease = inRawTouchUp = false;
            prevButtons = 0;
            if (surface == null || !surface.handlesRawPointer()) return;
            for (int i = 0; i < ev.getPointerCount(); i++) {
                forwardPointerSample(ev, i, NvAbi.INTERACTION_EVENT_POINTER_CANCEL, 0, 0);
            }
        }

        int dispatchRawTouch(MotionEvent ev, FrameLayout surfaceRoot, ViewGroup contentRoot, NvSceneRenderer renderer) {
            final FrameHost s = surface;
            if (s == null || !s.handlesRawPointer()) return RAW_PASS;
            final int action = ev.getActionMasked();
            final boolean terminal = action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL;
            if (action == MotionEvent.ACTION_DOWN) {
                rawClaimed = rawForwardedToChildren = rawYielded = false;
                rawHandledRelease = inRawTouchUp = false;
                if (NvComponentSync.ownsNativePointerAt(renderer, this, contentRoot, ev.getX(), ev.getY())
                        && shouldYieldToNativePointer(ev, s)) {
                    rawYielded = true;
                    return RAW_PASS;
                }
            } else if (rawYielded) {
                if (terminal) rawYielded = false;
                return RAW_PASS;
            }
            int outcome = 0;
            if (action == MotionEvent.ACTION_DOWN || action == MotionEvent.ACTION_POINTER_DOWN) {
                final int idx = ev.getActionIndex();
                final int buttons = buttonsOf(ev, NvAbi.INTERACTION_EVENT_POINTER_DOWN);
                final int btn = buttonCodeOf(ev, buttons);
                prevButtons = buttons;
                outcome = forwardPointerSample(ev, idx, NvAbi.INTERACTION_EVENT_POINTER_DOWN, btn, buttons);
            } else if (action == MotionEvent.ACTION_MOVE) {
                final int buttons = buttonsOf(ev, NvAbi.INTERACTION_EVENT_POINTER_MOVE);
                prevButtons = buttons;
                for (int i = 0; i < ev.getPointerCount(); i++) {
                    outcome |= forwardPointerSample(ev, i, NvAbi.INTERACTION_EVENT_POINTER_MOVE, 0, buttons);
                }
            } else if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_POINTER_UP) {
                final int idx = ev.getActionIndex();
                final int buttons = action == MotionEvent.ACTION_UP ? 0 : buttonsOf(ev, NvAbi.INTERACTION_EVENT_POINTER_UP);
                final int btn = buttonCodeOf(ev, buttons);
                prevButtons = buttons;
                outcome = forwardPointerSample(ev, idx, NvAbi.INTERACTION_EVENT_POINTER_UP, btn, buttons);
                if (action == MotionEvent.ACTION_UP && btn == 0
                        && (outcome & NvRuntimeAbi.POINTER_OUTCOME_TARGETED) != 0) {
                    rawHandledRelease = true;
                    inRawTouchUp = true;
                }
            } else if (action == MotionEvent.ACTION_CANCEL) {
                prevButtons = 0;
                for (int i = 0; i < ev.getPointerCount(); i++) {
                    outcome |= forwardPointerSample(ev, i, NvAbi.INTERACTION_EVENT_POINTER_CANCEL, 0, 0);
                }
            }
            if ((outcome & NvRuntimeAbi.POINTER_OUTCOME_MODAL_BARRIER) != 0) {
                final boolean cancelChildren = !rawClaimed && rawForwardedToChildren;
                rawClaimed = !terminal;
                rawHandledRelease = inRawTouchUp = false;
                return cancelChildren ? RAW_CANCEL_CHILDREN : RAW_SWALLOW;
            }
            if ((outcome & (NvRuntimeAbi.POINTER_OUTCOME_CLAIMED | NvRuntimeAbi.POINTER_OUTCOME_CONSUMED)) != 0) {
                final ViewParent parent = surfaceRoot.getParent();
                if (parent != null) parent.requestDisallowInterceptTouchEvent(true);
                final boolean cancelChildren = !rawClaimed && rawForwardedToChildren;
                rawClaimed = !terminal;
                rawHandledRelease = inRawTouchUp = false;
                return cancelChildren ? RAW_CANCEL_CHILDREN : RAW_SWALLOW;
            }
            if (rawClaimed) {
                if (terminal) rawClaimed = false;
                rawHandledRelease = inRawTouchUp = false;
                return RAW_SWALLOW;
            }
            rawForwardedToChildren = !terminal;
            return RAW_PASS;
        }

        void dispatchRawGenericMotion(MotionEvent ev) {
            final FrameHost s = surface;
            if (s == null || !s.handlesRawPointer()) return;
            final int action = ev.getActionMasked();
            if (action == MotionEvent.ACTION_HOVER_MOVE || action == MotionEvent.ACTION_HOVER_ENTER) {
                forwardPointerSample(ev, 0, NvAbi.INTERACTION_EVENT_POINTER_MOVE, 0, 0);
            } else if (action == MotionEvent.ACTION_HOVER_EXIT) {
                forwardPointerSample(ev, 0, NvAbi.INTERACTION_EVENT_POINTER_LEAVE, 0, 0);
            } else if (action == MotionEvent.ACTION_BUTTON_PRESS || action == MotionEvent.ACTION_BUTTON_RELEASE) {
                final int kind = action == MotionEvent.ACTION_BUTTON_PRESS
                        ? NvAbi.INTERACTION_EVENT_POINTER_DOWN : NvAbi.INTERACTION_EVENT_POINTER_UP;
                final int buttons = buttonsOf(ev, kind);
                final int btn = buttonCodeOf(ev, buttons);
                prevButtons = buttons;
                forwardPointerSample(ev, 0, kind, btn, buttons);
            }
        }

        @Override
        public boolean dispatchTouchEvent(MotionEvent ev) {
            final int action = ev.getActionMasked();
            if (action == MotionEvent.ACTION_DOWN) {
                blocking = inside = false;
                final FrameHost s = surface;
                final OverlaySlab ov = overlays;
                if (ov != null && ov.count() > 0 && (s == null || !s.handlesRawPointer())) {
                    final float x = ev.getX() / density;
                    final float y = ev.getY() / density;
                    closes.clear();
                    resolve(ov.pressOutcome(x, y, s != null ? s.pressHit(x, y) : 0, closes), isPrimaryPress(ev));
                }
            }
            if (blocking) return true;
            return super.dispatchTouchEvent(ev) || inside;
        }

        /**
         * Whether gesture-starting {@code ACTION_DOWN} {@code ev} is a primary press (W3C
         * {@code isPrimary} with button 0, the Rust / Web rule): later fingers arrive as
         * {@code ACTION_POINTER_DOWN}, so only the button state is checked: none (touch, stylus tip)
         * or the primary mouse button alone, never a secondary / tertiary / stylus-barrel button.
         */
        static boolean isPrimaryPress(MotionEvent ev) {
            return (ev.getButtonState() & ~MotionEvent.BUTTON_PRIMARY) == 0;
        }

        private void resolve(long press, boolean primary) {
            switch (OverlaySlab.pressKind(press)) {
                case OverlaySlab.PRESS_LIGHT_DISMISS:
                    if (primary) closes.dispatchClose(surface, NvSceneRenderer.now());
                    blocking = OverlaySlab.pressBarrier(press);
                    break;
                case OverlaySlab.PRESS_BLOCKED_BY_MODAL:
                    blocking = true;
                    break;
                case OverlaySlab.PRESS_INSIDE:
                    inside = true;
                    break;
                default:
                    break;
            }
        }
    }

}
