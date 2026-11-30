package dev.nve.android;

import android.content.Context;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.widget.FrameLayout;

import dev.nve.host.FrameHost;
import dev.nve.host.OverlaySlab;
import dev.nve.host.SceneReader;
import dev.nve.host.generated.NveAbi;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.function.IntConsumer;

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
final class NveOverlayLayer {
    private final Context context;
    private final FrameLayout root;
    private final FrameLayout contentRoot;
    private final PressLayer overlayRoot;
    private final List<View> scrimPool = new ArrayList<>();
    private final List<View> desired = new ArrayList<>();
    private int modal;
    private int closeTarget;
    /** Native focus before the modal opened, restored when it closes (if still attached). */
    private View focusBeforeModal;

    NveOverlayLayer(Context context, FrameLayout root) {
        this.context = context;
        this.root = root;
        this.contentRoot = new FrameLayout(context);
        this.contentRoot.setClipChildren(false);
        this.overlayRoot = new PressLayer(context);
        this.overlayRoot.setClipChildren(false);
        ensureMounted();
    }

    FrameLayout contentRoot() {
        ensureMounted();
        return contentRoot;
    }

    FrameLayout overlayRoot() {
        ensureMounted();
        return overlayRoot;
    }

    /** The {@code close_target} fact: non-zero iff a forwarded {@code Escape} / {@code GoBack} closes it. */
    int closeTarget() {
        return closeTarget;
    }

    void ensureMounted() {
        final FrameLayout.LayoutParams match =
                new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT);
        if (contentRoot.getParent() != root) {
            detach(contentRoot);
            root.addView(contentRoot, 0, match);
        }
        if (overlayRoot.getParent() != root) {
            detach(overlayRoot);
            root.addView(overlayRoot, match);
        } else if (root.getChildCount() > 0 && root.getChildAt(root.getChildCount() - 1) != overlayRoot) {
            overlayRoot.bringToFront();
        }
    }

    void reconcile(SceneReader s, Map<Integer, NveViewNode> nodes, FrameHost surface, float density) {
        ensureMounted();
        desired.clear();
        int scrimIdx = 0;
        final int nextModal = s.facts().topmostModal();
        closeTarget = s.facts().closeTarget();
        final OverlaySlab ov = s.overlays();
        overlayRoot.bind(ov, surface, density);
        // Overlays below the topmost modal are inert like the content beneath them.
        boolean belowModal = nextModal != 0;

        for (int k = 0; k < ov.count(); k++) {
            final int ovId = ov.nodeId(k);
            if (ovId == nextModal) belowModal = false;
            final NveViewNode node = nodes.get(ovId);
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
            if (x != node.x || y != node.y || w != node.w || h != node.h || node.view.getParent() != overlayRoot) {
                node.x = x;
                node.y = y;
                node.w = w;
                node.h = h;
                final ViewGroup.LayoutParams current = node.view.getLayoutParams();
                final FrameLayout.LayoutParams lp = current instanceof FrameLayout.LayoutParams
                        ? (FrameLayout.LayoutParams) current : new FrameLayout.LayoutParams(0, 0);
                lp.width = px(w, density);
                lp.height = px(h, density);
                lp.leftMargin = px(x, density);
                lp.topMargin = px(y, density);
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
                detach(v);
                overlayRoot.addView(v, Math.min(i, overlayRoot.getChildCount()));
            }
            while (overlayRoot.getChildCount() > desired.size()) {
                overlayRoot.removeViewAt(overlayRoot.getChildCount() - 1);
            }
        }

        // Focus trap: entering a modal parks native focus outside the inert content and remembers
        // it; leaving every modal hands it back (the runtime restores its own focus state).
        if (nextModal != 0 && modal == 0) {
            final View focused = root.findFocus();
            focusBeforeModal = focused != null && !isWithin(focused, overlayRoot) ? focused : null;
            contentRoot.clearFocus();
        }
        setInert(contentRoot, nextModal != 0);
        if (nextModal == 0 && modal != 0) {
            final View restore = focusBeforeModal;
            focusBeforeModal = null;
            if (restore != null && restore.isAttachedToWindow() && restore.isShown()) restore.requestFocus();
        }
        modal = nextModal;
    }

    void clear() {
        overlayRoot.removeAllViews();
        contentRoot.removeAllViews();
        scrimPool.clear();
        overlayRoot.bind(null, null, 1f);
        modal = 0;
        closeTarget = 0;
        focusBeforeModal = null;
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

    private static boolean isWithin(View v, View ancestor) {
        for (ViewParent p = v.getParent(); p != null; p = p.getParent()) {
            if (p == ancestor) return true;
        }
        return false;
    }

    /**
     * The overlay root: it resolves every gesture's first DOWN once against the open overlays
     * ({@link OverlaySlab#pressOutcome} on the runtime's hit node, the shared "hide popovers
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
    private static final class PressLayer extends FrameLayout {
        private OverlaySlab overlays;
        private FrameHost surface;
        private float density = 1f;
        /** The current gesture is swallowed whole. */
        private boolean blocking;
        /** The current gesture started inside an overlay: consumed even when no view handles it. */
        private boolean inside;
        /** Overlays the current press light-dismisses, front to back (reused). */
        private int[] dismissed = new int[4];
        private int dismissedCount;
        private final IntConsumer collect = id -> {
            if (dismissedCount == dismissed.length) dismissed = java.util.Arrays.copyOf(dismissed, 2 * dismissedCount);
            dismissed[dismissedCount++] = id;
        };

        PressLayer(Context context) {
            super(context);
        }

        void bind(OverlaySlab overlays, FrameHost surface, float density) {
            this.overlays = overlays;
            this.surface = surface;
            this.density = density;
        }

        @Override
        public boolean dispatchTouchEvent(MotionEvent ev) {
            if (ev.getActionMasked() == MotionEvent.ACTION_DOWN) {
                blocking = inside = false;
                final OverlaySlab ov = overlays;
                if (ov != null && ov.count() > 0) {
                    final float x = ev.getX() / density;
                    final float y = ev.getY() / density;
                    dismissedCount = 0;
                    resolve(ov.pressOutcome(x, y, surface.hitTest(x, y), collect), isPrimaryPress(ev));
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
                    final int[] ids = dismissed;
                    final int n = dismissedCount;
                    if (primary) {
                        surface.send(r -> {
                            final long ts = NveSceneRenderer.now();
                            for (int i = 0; i < n; i++) r.custom(ids[i], ts, "close", null, NveAbi.EVENT_FLAG_NO_BUBBLE);
                        });
                    }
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

    private static int px(float dp, float density) {
        return Float.isFinite(dp) ? Math.round(dp * density) : 0;
    }

    private static void detach(View v) {
        final ViewParent p = v.getParent();
        if (p instanceof ViewGroup) ((ViewGroup) p).removeView(v);
    }
}
