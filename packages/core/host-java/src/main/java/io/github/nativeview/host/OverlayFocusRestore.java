package io.github.nativeview.host;

import java.util.Arrays;

/**
 * Top-layer focus bookkeeping matching {@code nv::host::OverlayFocusRestore} identically: remembers
 * the element focused when each overlay opened (its opener), hands focus back to it when that
 * overlay closes with focus inside (nested overlays included), traps focus into the topmost
 * modal, and follows the focus moves of the engine.
 *
 * <p>Call {@link #update} after every sync with the synced overlays and the focus before the sync;
 * call {@link #settle} once the outermost sync finishes. Allocation-free after warm-up (primitive
 * arrays, packed {@code long} step).
 */
public final class OverlayFocusRestore {
    /** Focus stays where it is. */
    public static final int ACTION_KEEP = 0;
    /** Focus {@link #stepNode(long)} (a closed overlay's live, active opener, or where the engine moved the focus). */
    public static final int ACTION_RESTORE = 1;
    /** Step focus into the topmost modal; if still outside the active layer, blur. */
    public static final int ACTION_TRAP = 2;
    /** Clear node focus: it sat inside a closed overlay (or was removed) with no modal open. */
    public static final int ACTION_BLUR = 3;

    /** Host callbacks for {@link #settleHost} / {@link #completePendingTrap} (shared by Android Views and Compose). */
    public interface FocusHost {
        int focusedNode();
        boolean focusNode(int nodeId);
        void clearFocus();
        int focusTraverseFirst(int[] outTarget, int[] outFlags);
    }

    /** Tree queries {@link #settle} needs (generation-checked in {@link SceneTree}). */
    public interface FocusTree extends TopLayerTree {
        boolean isLive(int node);
        /** Whether {@code node} is live and takes the focus (the {@code focusable} fact). */
        boolean isFocusable(int node);
    }

    /** Reusable {@link FocusTree} backed directly by an attached {@link SceneReader}. */
    public static final class SceneTree implements FocusTree {
        private SceneReader scene;

        public SceneTree() {}

        public SceneTree(SceneReader scene) {
            this.scene = scene;
        }

        public SceneTree bind(SceneReader scene) {
            this.scene = scene;
            return this;
        }

        @Override
        public boolean isLive(int node) {
            return node != 0 && scene != null && scene.resolve(node) > 0;
        }

        @Override
        public boolean isFocusable(int node) {
            return scene != null && takesFocus(scene, node);
        }

        @Override
        public boolean isWithin(int node, int ancestor) {
            if (node == 0 || ancestor == 0 || scene == null) return false;
            int id = node;
            final int cap = scene.nodeCapacity();
            for (int hops = 0; id != 0 && hops <= cap; hops++) {
                final int idx = scene.resolve(id);
                if (idx <= 0) return false;
                if (id == ancestor) return true;
                if (idx == 1) return false;
                id = scene.parent(idx);
            }
            return false;
        }
    }

    private int[] openOverlays = new int[4];
    private int[] openOpeners = new int[4];
    private int openCount;

    private int[] closedOverlays = new int[4];
    private int[] closedOpeners = new int[4];
    private int closedCount;

    private int focusedBefore;
    private boolean pending;
    /** The {@code focus_moves} and {@code topmost_modal} facts of the last {@link #settle}. */
    private int focusMoves;
    private int focusModal;
    private int pendingTrapModal;
    /** The element outside of the modal that had the focus when the last trap was settled ({@code 0}: none). */
    private int trapped;
    private boolean settlingFocus;
    private boolean deferredSettlePending;
    private long deferredStep;
    private int deferredModal;
    private final int[] targetOut = new int[1];
    private final int[] flagsOut = new int[1];
    private final SceneTree sceneTree = new SceneTree();

    /** Whether {@code node} is live in {@code scene} and can have the focus (the {@code focusable} fact). */
    public static boolean takesFocus(SceneReader scene, int node) {
        final int index = node == 0 ? 0 : scene.resolve(node);
        return index > 0 && scene.facts().focusableAt(index) != 0;
    }

    /** Packs {@code (node << 32) | action}. */
    public static long step(int action, int node) {
        return (((long) node) << 32) | (action & 0xFFFFFFFFL);
    }

    public static int stepAction(long step) {
        return (int) step;
    }

    public static int stepNode(long step) {
        return (int) (step >>> 32);
    }

    /** Opener focus returns to when the topmost tracked overlay closes ({@code 0}: none). */
    public int opener() {
        return openCount == 0 ? 0 : openOpeners[openCount - 1];
    }

    public void clear() {
        openCount = 0;
        closedCount = 0;
        focusedBefore = 0;
        pending = false;
        focusMoves = 0;
        focusModal = 0;
        pendingTrapModal = 0;
        trapped = 0;
        deferredSettlePending = false;
        deferredStep = 0L;
        deferredModal = 0;
    }

    /**
     * Runs {@link #update} + {@link #settle} and applies Restore / Blur / Trap through {@code host}
     * (matching C++ {@code nv::host::settle_overlay_focus}); defers the modal trap when
     * {@code focusTraverseFirst} returns {@code STATUS_BUSY} until {@link #completePendingTrap}.
     * Re-entrant calls still update the overlay stack and enqueue their settled step for the
     * outermost settle/trap loop.
     */
    public void settleHost(SceneReader scene, int focusedBeforeSync, FocusHost host) {
        final OverlaySlab ov = scene.overlays();
        update(ov, focusedBeforeSync);
        final int nextModal = ov.topmostModal();
        final int focused = host.focusedNode();
        final boolean isStillWanted = deferredSettlePending && isDeferredStepWanted(scene, nextModal, focused);
        final long step = settle(scene, focused);
        if (stepAction(step) == ACTION_TRAP) trapped = focused;
        if (settlingFocus) {
            if (pendingTrapModal != nextModal) pendingTrapModal = 0;  // The modal that the trap waits for is closed.
            deferredModal = nextModal;
            // SceneReader is only attached for this callback: capture the settled step now so the
            // outermost loop applies it once focusNode/clearFocus unwinds without stack recursion.
            // A frame that has nothing to say leaves what the one before it wanted, if there still is a reason for that.
            if (stepAction(step) == ACTION_KEEP && isStillWanted) return;
            deferredStep = step;
            deferredSettlePending = true;
            return;
        }
        settlingFocus = true;
        pendingTrapModal = 0;
        try {
            applySettledStep(scene, step, nextModal, host);
            drainDeferredSettles(host);
        } finally {
            settlingFocus = false;
        }
    }

    /** Whether the reason for the step of an earlier nested frame is still there in {@code scene}, before that is settled. */
    private boolean isDeferredStepWanted(SceneReader scene, int modal, int focused) {
        final OverlaySlab ov = scene.overlays();
        final SceneTree tree = sceneTree.bind(scene);
        try {
            switch (stepAction(deferredStep)) {
                case ACTION_RESTORE:
                    return takesFocus(stepNode(deferredStep), ov, tree);
                case ACTION_TRAP:
                    return modal == deferredModal && !isUsable(focused, ov, tree);
                case ACTION_BLUR:
                    return !isUsable(focused, ov, tree);
                default:
                    return false;
            }
        } finally {
            tree.bind(null);
        }
    }

    /** Completes a modal trap deferred while {@code RuntimeSurface.inFrame} was active, plus any re-entrant settles. */
    public void completePendingTrap(FocusHost host) {
        if (settlingFocus || (pendingTrapModal == 0 && !deferredSettlePending)) return;
        settlingFocus = true;
        try {
            for (int hops = 0; hops < 8 && (pendingTrapModal != 0 || deferredSettlePending); hops++) {
                if (deferredSettlePending) {
                    drainDeferredSettles(host);
                } else {
                    final int modal = pendingTrapModal;
                    pendingTrapModal = 0;
                    if (!trapInModal(null, modal, host)) break;  // still STATUS_BUSY
                }
            }
        } finally {
            settlingFocus = false;
        }
    }

    private void drainDeferredSettles(FocusHost host) {
        for (int hops = 0; deferredSettlePending && hops < 8; hops++) {
            final long step = deferredStep;
            final int nextModal = deferredModal;
            deferredSettlePending = false;
            applySettledStep(null, step, nextModal, host);
        }
        deferredSettlePending = false;
    }

    private void applySettledStep(SceneReader scene, long step, int nextModal, FocusHost host) {
        switch (stepAction(step)) {
            case ACTION_RESTORE:
                // A frame that the host caused meanwhile knows better.
                if (host.focusNode(stepNode(step)) || deferredSettlePending) return;
                // The host refused it (a button or a dialog on a touch screen): nobody has the focus. It never stays inside a
                // closed overlay, and another element of the modal would be one that nobody chose (a text field opens the
                // keyboard).
                if (host.focusedNode() != 0) host.clearFocus();
                return;
            case ACTION_BLUR:
                host.clearFocus();
                return;
            case ACTION_TRAP:
                trapInModal(scene, nextModal, host);
                return;
            default:
                return;
        }
    }

    /** Returns {@code false} when {@code STATUS_BUSY} re-armed {@link #pendingTrapModal}. */
    private boolean trapInModal(SceneReader scene, int modal, FocusHost host) {
        // Without a scene, all that is known is which element was outside: another one got the focus since then.
        if (scene == null && host.focusedNode() != 0 && host.focusedNode() != trapped) return true;
        targetOut[0] = 0;
        flagsOut[0] = 0;
        final int st = host.focusTraverseFirst(targetOut, flagsOut);
        if (st == io.github.nativeview.host.generated.NvRuntimeAbi.STATUS_BUSY) {
            pendingTrapModal = modal;
            if (scene != null) clearIfInactive(scene, host);
            return false;
        }
        int target = st == io.github.nativeview.host.generated.NvRuntimeAbi.STATUS_OK ? targetOut[0] : 0;
        if (st == io.github.nativeview.host.generated.NvRuntimeAbi.STATUS_UNSUPPORTED && scene != null) {
            target = firstFocusableInActiveLayer(scene);
        }
        if (target != 0 && host.focusNode(target)) return true;
        if (!deferredSettlePending) clearIfInactive(scene, host);
        return true;
    }

    private void clearIfInactive(SceneReader scene, FocusHost host) {
        final int cur = host.focusedNode();
        if (cur == 0 || (scene == null && cur != trapped)) return;
        if (scene != null) {
            try {
                if (scene.overlays().inActiveLayer(cur, sceneTree.bind(scene))) return;
            } finally {
                sceneTree.bind(null);
            }
        }
        host.clearFocus();
    }

    /** Records overlays opened and closed against {@code overlays}. */
    public void update(OverlaySlab overlays, int focusedBeforeSync) {
        if (!pending) focusedBefore = focusedBeforeSync;
        pending = true;
        for (int i = openCount - 1; i >= 0; i--) {
            if (overlays.find(openOverlays[i]) >= 0) continue;
            pushClosed(openOverlays[i], openOpeners[i]);
            removeOpenAt(i);
        }
        final int n = overlays.count();
        for (int i = 0; i < n; i++) {
            open(overlays.nodeId(i));
        }
    }

    /** Records overlays opened and closed against raw overlay ids {@code openIds[0..count)} (for tests). */
    public void updateIds(int[] openIds, int count, int focusedBeforeSync) {
        if (!pending) focusedBefore = focusedBeforeSync;
        pending = true;
        for (int i = openCount - 1; i >= 0; i--) {
            if (containsId(openIds, count, openOverlays[i])) continue;
            pushClosed(openOverlays[i], openOpeners[i]);
            removeOpenAt(i);
        }
        for (int i = 0; i < count; i++) {
            open(openIds[i]);
        }
    }

    /** Computes the packed focus step against a live, attached {@link SceneReader}. */
    public long settle(SceneReader scene, int focused) {
        final OverlaySlab ov = scene.overlays();
        final SceneTree tree = sceneTree.bind(scene);
        try {
            return settleRaw(ov.topmostModal(), ov, focused, tree, scene.facts().focusTarget(), scene.facts().focusMoves());
        } finally {
            tree.bind(null);
        }
    }

    /**
     * Computes the packed focus step against explicit policy state and tree (tests / custom trees). {@code movedTo} /
     * {@code moves}: the {@code focus_target} / {@code focus_moves} facts. The first that applies: an element that asked
     * for the focus since the last call (odd {@code moves}), the opener of an overlay that closed with the focus inside,
     * and without an element that can have the focus any other focus move of the engine, or the trap of a modal. Without
     * any focus, a modal only takes it when it opens.
     */
    public long settleRaw(int topmostModal, OverlaySlab overlays, int focused, FocusTree tree, int movedTo, int moves) {
        for (int i = 0; i < openCount; i++) {
            openOpeners[i] = resolveOpener(openOpeners[i], tree);
        }
        final int before = focusedBefore;
        final int heldIdx = closedHoldingIndex(before, tree);
        final boolean lost = heldIdx >= 0 || before == 0 || !tree.isLive(before);
        final int targetOpener = heldIdx >= 0
                ? resolveOpener(closedOpeners[heldIdx], tree)
                : (closedCount == 0 ? 0 : resolveOpener(closedOpeners[closedCount - 1], tree));

        final boolean movesChanged = moves != focusMoves;
        final boolean isBlurMove = (moves & io.github.nativeview.host.generated.NvRuntimeAbi.FOCUS_MOVES_BLUR) != 0;
        final boolean moved = movesChanged && !isBlurMove && takesFocus(movedTo, overlays, tree);
        focusMoves = moves;
        final boolean modalOpened = topmostModal != focusModal;
        focusModal = topmostModal;

        long result = step(ACTION_KEEP, 0);
        if (moved && (moves & 1) != 0) {
            result = step(ACTION_RESTORE, movedTo);
        } else if (movesChanged && isBlurMove) {
            if (movedTo != 0 && focused == movedTo) result = step(ACTION_BLUR, 0);
        } else if (closedCount > 0 && lost && takesFocus(targetOpener, overlays, tree)) {
            result = step(ACTION_RESTORE, targetOpener);
        } else if (moved && !takesFocus(focused, overlays, tree)) {
            result = step(ACTION_RESTORE, movedTo);
        } else if (!isUsable(focused, overlays, tree) && (focused != 0 || (topmostModal != 0 && modalOpened))) {
            result = step(topmostModal != 0 ? ACTION_TRAP : ACTION_BLUR, 0);
        }
        if (stepAction(result) == ACTION_RESTORE && stepNode(result) == focused) result = step(ACTION_KEEP, 0);

        pending = false;
        focusedBefore = 0;
        closedCount = 0;
        return result;
    }

    /**
     * Fallback first focusable node inside the active layer (topmost modal and overlays painted
     * above it) in scene DFS order, used only when {@link FrameHost#focusTraverse} is unsupported.
     */
    public static int firstFocusableInActiveLayer(SceneReader scene) {
        final OverlaySlab ov = scene.overlays();
        final int modal = ov.topmostModal();
        if (modal == 0) return 0;
        final int modalPos = ov.find(modal);
        if (modalPos < 0) return 0;
        for (int i = modalPos; i < ov.count(); i++) {
            final int found = findFocusableDfs(scene, ov.nodeId(i), 0);
            if (found != 0) return found;
        }
        return 0;
    }

    private static int findFocusableDfs(SceneReader scene, int nodeId, int depth) {
        if (depth > scene.nodeCapacity()) return 0;
        final int idx = scene.resolve(nodeId);
        if (idx <= 0) return 0;
        if (scene.facts().focusableAt(idx) != 0) return nodeId;
        final int count = scene.childCount(idx);
        for (int k = 0; k < count; k++) {
            final int found = findFocusableDfs(scene, scene.childId(idx, k), depth + 1);
            if (found != 0) return found;
        }
        return 0;
    }

    private boolean isUsable(int node, OverlaySlab overlays, FocusTree tree) {
        return node != 0
                && tree.isLive(node)
                && closedHoldingIndex(node, tree) < 0
                && overlays.inActiveLayer(node, tree);
    }

    private boolean takesFocus(int node, OverlaySlab overlays, FocusTree tree) {
        return isUsable(node, overlays, tree) && tree.isFocusable(node);
    }

    private int closedHoldingIndex(int node, FocusTree tree) {
        if (node == 0) return -1;
        for (int i = 0; i < closedCount; i++) {
            if (tree.isWithin(node, closedOverlays[i])) return i;
        }
        return -1;
    }

    private int resolveOpener(int opener, FocusTree tree) {
        int cur = opener;
        for (int hops = 0; hops <= closedCount; hops++) {
            final int idx = closedHoldingIndex(cur, tree);
            if (idx < 0) break;
            cur = closedOpeners[idx];
        }
        return cur;
    }

    private boolean hasOpen(int overlay) {
        for (int i = 0; i < openCount; i++) {
            if (openOverlays[i] == overlay) return true;
        }
        return false;
    }

    private static boolean containsId(int[] ids, int count, int target) {
        for (int i = 0; i < count; i++) {
            if (ids[i] == target) return true;
        }
        return false;
    }

    /** Tracks {@code overlay}. One that closed and opens again before a {@link #settle} keeps its opener. */
    private void open(int overlay) {
        if (hasOpen(overlay)) return;
        int opener = focusedBefore;
        for (int i = 0; i < closedCount; i++) {
            if (closedOverlays[i] != overlay) continue;
            opener = closedOpeners[i];
            closedCount--;
            System.arraycopy(closedOverlays, i + 1, closedOverlays, i, closedCount - i);
            System.arraycopy(closedOpeners, i + 1, closedOpeners, i, closedCount - i);
            break;
        }
        pushOpen(overlay, opener);
    }

    private void pushOpen(int overlay, int opener) {
        if (openCount == openOverlays.length) {
            final int next = openOverlays.length * 2;
            openOverlays = Arrays.copyOf(openOverlays, next);
            openOpeners = Arrays.copyOf(openOpeners, next);
        }
        openOverlays[openCount] = overlay;
        openOpeners[openCount] = opener;
        openCount++;
    }

    private void removeOpenAt(int index) {
        final int tail = openCount - index - 1;
        if (tail > 0) {
            System.arraycopy(openOverlays, index + 1, openOverlays, index, tail);
            System.arraycopy(openOpeners, index + 1, openOpeners, index, tail);
        }
        openCount--;
    }

    private void pushClosed(int overlay, int opener) {
        if (closedCount == closedOverlays.length) {
            final int next = closedOverlays.length * 2;
            closedOverlays = Arrays.copyOf(closedOverlays, next);
            closedOpeners = Arrays.copyOf(closedOpeners, next);
        }
        closedOverlays[closedCount] = overlay;
        closedOpeners[closedCount] = opener;
        closedCount++;
    }
}
