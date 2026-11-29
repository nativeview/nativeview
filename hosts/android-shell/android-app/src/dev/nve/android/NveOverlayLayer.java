package dev.nve.android;

import android.content.Context;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.widget.FrameLayout;

import dev.nve.host.FrameHost;
import dev.nve.host.SceneReader;
import dev.nve.host.generated.NveAbi;
import dev.nve.host.generated.NveRuntimeAbi;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;

/**
 * Manages the persistent bottom {@code contentRoot} and top {@code overlayRoot} layers inside the
 * embedder-owned {@code root} {@link FrameLayout} so open top-layer overlays escape ancestor
 * clipping/transforms, stack scrims + portals in exact z-order, and isolate background Views from
 * focus, IME, touch, scroll, and TalkBack accessibility while a modal is open.
 */
final class NveOverlayLayer {
    private static final int SCRIM_ARGB = 0x8C0F172A;

    private final Context context;
    private final FrameLayout root;
    private final FrameLayout contentRoot;
    private final FrameLayout overlayRoot;
    private final List<View> scrimPool = new ArrayList<>();
    private final List<View> desired = new ArrayList<>();
    private boolean hasModal;
    private int topmostDismissible;

    NveOverlayLayer(Context context, FrameLayout root) {
        this.context = context;
        this.root = root;
        this.contentRoot = new FrameLayout(context);
        this.contentRoot.setClipChildren(false);
        this.overlayRoot = new FrameLayout(context);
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

    boolean hasOpenModalOverlay() {
        return hasModal;
    }

    int topmostDismissibleOverlayNodeId() {
        return topmostDismissible;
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
        boolean modal = false;
        int dismissible = 0;

        final int count = s.overlayCount();
        for (int k = 0; k < count; k++) {
            final int ovId = s.overlayNodeId(k);
            final NveViewNode node = nodes.get(ovId);
            if (node == null) continue;
            final int flags = s.overlayFlags(k);
            final boolean isModal = (flags & NveRuntimeAbi.OVERLAY_FLAG_MODAL) != 0;
            final boolean hasScrim = (flags & NveRuntimeAbi.OVERLAY_FLAG_BACKDROP_SCRIM) != 0;
            final boolean lightDismiss = (flags & NveRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS) != 0;
            if (isModal) modal = true;
            if (isModal || lightDismiss) dismissible = ovId;

            if (hasScrim || isModal || lightDismiss) {
                final View scrim;
                if (scrimIdx < scrimPool.size()) {
                    scrim = scrimPool.get(scrimIdx);
                } else {
                    scrim = new View(context);
                    scrim.setLayoutParams(new FrameLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
                    scrimPool.add(scrim);
                }
                scrimIdx++;
                scrim.setBackgroundColor(hasScrim ? SCRIM_ARGB : 0x00000000);
                scrim.setClickable(true);
                scrim.setFocusable(false);
                // Intercept touch/scroll events on backdrop so background scroll views stay locked;
                // delegate clicks cleanly via performClick so Robolectric/TalkBack tests work too.
                scrim.setOnClickListener(lightDismiss
                        ? v -> surface.send(r -> r.custom(
                                ovId, NveSceneRenderer.now(), "close", null, NveAbi.EVENT_FLAG_NO_BUBBLE))
                        : null);
                scrim.setOnTouchListener((v, ev) -> {
                    if (ev.getActionMasked() == android.view.MotionEvent.ACTION_UP && lightDismiss) {
                        v.performClick();
                    }
                    return true;
                });
                desired.add(scrim);
            }

            final float x = s.overlayX(k);
            final float y = s.overlayY(k);
            final float w = Math.max(0f, s.overlayWidth(k));
            final float h = Math.max(0f, s.overlayHeight(k));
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

        final boolean enteredModal = modal && !hasModal;
        hasModal = modal;
        topmostDismissible = dismissible;
        if (modal) {
            contentRoot.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
            contentRoot.setDescendantFocusability(ViewGroup.FOCUS_BLOCK_DESCENDANTS);
            if (enteredModal) contentRoot.clearFocus();
        } else {
            contentRoot.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
            contentRoot.setDescendantFocusability(ViewGroup.FOCUS_AFTER_DESCENDANTS);
        }
    }

    boolean handleBackOrEscape(FrameHost surface) {
        if (topmostDismissible == 0 || surface == null) return false;
        final int target = topmostDismissible;
        surface.send(r -> r.custom(target, NveSceneRenderer.now(), "close", null, NveAbi.EVENT_FLAG_NO_BUBBLE));
        return true;
    }

    void clear() {
        overlayRoot.removeAllViews();
        contentRoot.removeAllViews();
        scrimPool.clear();
        hasModal = false;
        topmostDismissible = 0;
        contentRoot.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
        contentRoot.setDescendantFocusability(ViewGroup.FOCUS_AFTER_DESCENDANTS);
    }

    private static int px(float dp, float density) {
        return Float.isFinite(dp) ? Math.round(dp * density) : 0;
    }

    private static void detach(View v) {
        final ViewParent p = v.getParent();
        if (p instanceof ViewGroup) ((ViewGroup) p).removeView(v);
    }
}
