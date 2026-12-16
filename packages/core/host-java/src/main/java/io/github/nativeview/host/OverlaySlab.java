package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvSceneFacts;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.function.IntConsumer;

/**
 * The frame's top-layer overlays ({@code NvSceneView::overlays}, back to front) and
 * their {@code top_layer_states} scene fact, validated once on attach, plus the one overlay check
 * that needs the host's hit node: the pointer-press outcome ({@link #press}), the HTML "hide
 * popovers until" rule of the Rust reference {@code nativeview_layout::hide_popovers_until}, pinned by
 * the generated conformance vectors ([INV:top-layer-policy-conformance]). The topmost modal and
 * the close-request target are the runtime's {@code topmost_modal} / {@code close_target} scene
 * facts ({@link SceneReader#facts()}), never derived from the overlay flags here.
 *
 * <p>Items are copied into reused owned memory together with the {@code topmost_modal} fact and the
 * scene tree's parent links (only
 * while an overlay is open), so the items and {@link #pressOutcome} stay valid after the reader
 * detaches, until it attaches the next frame: hosts answer input that arrives between frames. Only
 * {@link #topLayerState} reads the live frame. Every read is allocation-free.
 */
public final class OverlaySlab implements TopLayerTree {
    /** {@link #pressKind}: no open overlay reacts (the press reaches the scene). */
    public static final int PRESS_NONE = 0;
    /** {@link #pressKind}: the press lands inside an open overlay or on an active anchor. */
    public static final int PRESS_INSIDE = 1;
    /** {@link #pressKind}: send {@code close} to every dismissed overlay, one batch. */
    public static final int PRESS_LIGHT_DISMISS = 2;
    /** {@link #pressKind}: outside a modal without light dismiss: the press is swallowed. */
    public static final int PRESS_BLOCKED_BY_MODAL = 3;

    private static final int ITEM = NvRuntimeAbi.SIZEOF_OVERLAY_ITEM;
    private static final long BARRIER = 1L << 8;

    private final SceneReader scene;
    private ByteBuffer items = ByteBuffer.allocate(0).order(ByteOrder.LITTLE_ENDIAN);
    private int count;
    /** The captured {@code topmost_modal} fact ({@code 0}: none). */
    private int topmostModal;
    /** Captured live node id per slot ({@code 0}: dead) and its parent id, while overlays are open. */
    private int[] treeIds = new int[0];
    private int[] treeParents = new int[0];
    /** The attached frame's validated scene facts ({@code top_layer_states}); null when detached. */
    private NvSceneFacts states;
    private int capacity;
    /** The attached frame's validated items, copied by {@link #capture}. */
    private ByteBuffer pending;
    private int pendingBase;
    private int pendingCount;
    /** Per-slot validation stamp: rejects duplicate overlay node ids in O(n) without clearing. */
    private int[] seen = new int[0];
    private int stamp;

    OverlaySlab(SceneReader scene) {
        this.scene = scene;
    }

    /**
     * Validates the overlay items and the state slab against {@code rows} ({@code cap} rows,
     * already size-checked) and binds the state slab. Nothing is copied yet ({@link #capture}).
     */
    void attach(ByteBuffer ovs, int n, NvSceneFacts facts, ByteBuffer rows, int cap) {
        FrameSlabs.requireBytes(ovs, (long) n * ITEM, "overlays");
        final ByteBuffer ov = FrameSlabs.le(ovs);
        final int ovBase = FrameSlabs.base(ovs);
        final ByteBuffer r = FrameSlabs.le(rows);
        final int rBase = FrameSlabs.base(rows);
        if (n > 0 && seen.length < cap) seen = new int[cap];
        if (++stamp == 0) {
            java.util.Arrays.fill(seen, 0);
            stamp = 1;
        }
        for (int i = 0; i < n; i++) {
            final int at = ovBase + i * ITEM;
            final int nid = ov.getInt(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID);
            if (!isLiveId(r, rBase, cap, nid)) invalid(i, "dead or stale node");
            final int idx = SceneReader.indexOf(nid);
            if (seen[idx] == stamp) invalid(i, "duplicate node " + Integer.toUnsignedString(nid));
            seen[idx] = stamp;
            final int anchor = ov.getInt(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_ANCHOR_NODE_ID);
            if (anchor != 0 && !isLiveId(r, rBase, cap, anchor)) invalid(i, "dead or stale anchor");
            final float x = ov.getFloat(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_X);
            final float y = ov.getFloat(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_Y);
            final float w = ov.getFloat(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_WIDTH);
            final float h = ov.getFloat(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_HEIGHT);
            if (!Float.isFinite(x) || !Float.isFinite(y) || !Float.isFinite(w) || !Float.isFinite(h) || w < 0f || h < 0f) {
                invalid(i, "invalid rect");
            }
            final int flags = ov.getShort(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_FLAGS) & 0xFFFF;
            final int layer = ov.get(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_LAYER) & 0xFF;
            final int placement = ov.get(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_PLACEMENT) & 0xFF;
            if (layer > NvRuntimeAbi.OVERLAY_LAYER_MAX || placement > NvRuntimeAbi.OVERLAY_PLACEMENT_MAX
                    || (flags & ~NvRuntimeAbi.OVERLAY_FLAG_MASK) != 0) {
                invalid(i, "flags/layer/placement invalid");
            }
            if (facts.topLayerStatesAt(idx) != NvRuntimeAbi.TOP_LAYER_STATE_HOISTED) {
                throw new SceneException(SceneException.Kind.INVALID_TOP_LAYER_STATE, "overlay " + i + " not hoisted");
            }
        }
        states = facts;
        capacity = cap;
        pending = ov;
        pendingBase = ovBase;
        pendingCount = n;
    }

    /** Copies the validated items, and the tree links {@link #isWithin} needs while one is open. */
    void capture() {
        final int n = pendingCount;
        if (items.capacity() < n * ITEM) {
            items = ByteBuffer.allocate(Math.max(n * ITEM, items.capacity() * 2)).order(ByteOrder.LITTLE_ENDIAN);
        }
        for (int b = 0; b < n * ITEM; b += 4) items.putInt(b, pending.getInt(pendingBase + b));
        count = n;
        topmostModal = states.topmostModal();
        pending = null;
        if (n == 0) return;
        if (treeIds.length < capacity) {
            treeIds = new int[capacity];
            treeParents = new int[capacity];
        }
        for (int i = 0; i < treeIds.length; i++) {
            final boolean live = i > 0 && i < capacity && scene.isLive(i);
            treeIds[i] = live ? scene.nodeId(i) : 0;
            treeParents[i] = live ? scene.parent(i) : 0;
        }
    }

    /** Drops the live frame; the captured items and policy stay readable. */
    void detach() {
        states = null;
        pending = null;
        capacity = pendingBase = pendingCount = 0;
    }

    /** Forgets the captured frame too (a rejected frame shows nothing). */
    void clear() {
        detach();
        count = topmostModal = 0;
    }

    private static void invalid(int i, String why) {
        throw new SceneException(SceneException.Kind.INVALID_OVERLAY, "overlay " + i + " " + why);
    }

    private static boolean isLiveId(ByteBuffer rows, int rowsBase, int cap, int nodeId) {
        final int idx = SceneReader.indexOf(nodeId);
        if (idx <= 0 || idx >= cap) return false;
        final int at = rowsBase + idx * NvRuntimeAbi.SIZEOF_NODE_ROW;
        return (rows.get(at + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS) & NvRuntimeAbi.NODE_ROW_FLAG_LIVE) != 0
                && (rows.get(at + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION) & 0xFF) == SceneReader.generationOf(nodeId);
    }

    // ---- items (back to front) ---------------------------------------------------------------

    public int count() {
        return count;
    }

    public int nodeId(int i) {
        return items.getInt(at(i, NvRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID));
    }

    /** Viewport-space origin and size (logical points). */
    public float x(int i) {
        return items.getFloat(at(i, NvRuntimeAbi.OVERLAY_ITEM_OFFSET_X));
    }

    public float y(int i) {
        return items.getFloat(at(i, NvRuntimeAbi.OVERLAY_ITEM_OFFSET_Y));
    }

    public float width(int i) {
        return items.getFloat(at(i, NvRuntimeAbi.OVERLAY_ITEM_OFFSET_WIDTH));
    }

    public float height(int i) {
        return items.getFloat(at(i, NvRuntimeAbi.OVERLAY_ITEM_OFFSET_HEIGHT));
    }

    /** {@code NV_OVERLAY_FLAG_*} bits. */
    public int flags(int i) {
        return items.getShort(at(i, NvRuntimeAbi.OVERLAY_ITEM_OFFSET_FLAGS)) & 0xFFFF;
    }

    /** {@code NV_OVERLAY_LAYER_*}. */
    public int layer(int i) {
        return items.get(at(i, NvRuntimeAbi.OVERLAY_ITEM_OFFSET_LAYER)) & 0xFF;
    }

    /** Scrim color, RGBA8888 {@code r | g<<8 | b<<16 | a<<24}; painted only with {@link #hasBackdropScrim}. */
    public int backdropColor(int i) {
        return items.getInt(at(i, NvRuntimeAbi.OVERLAY_ITEM_OFFSET_BACKDROP_COLOR));
    }

    /** Scrim color as Android / AWT {@code 0xAARRGGBB}. */
    public int backdropArgb(int i) {
        final int c = backdropColor(i);
        return (c & 0xFF000000) | ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >>> 16) & 0xFF);
    }

    /** Live {@code NodeId} of the resolved anchor, {@code 0} when unanchored. */
    public int anchorNodeId(int i) {
        return items.getInt(at(i, NvRuntimeAbi.OVERLAY_ITEM_OFFSET_ANCHOR_NODE_ID));
    }

    public boolean isModal(int i) {
        return (flags(i) & NvRuntimeAbi.OVERLAY_FLAG_MODAL) != 0;
    }

    public boolean hasBackdropScrim(int i) {
        return (flags(i) & NvRuntimeAbi.OVERLAY_FLAG_BACKDROP_SCRIM) != 0;
    }

    public boolean lightDismiss(int i) {
        return (flags(i) & NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS) != 0;
    }

    private int at(int i, int offset) {
        if (i < 0 || i >= count) throw new IndexOutOfBoundsException("overlay " + i + " of " + count);
        return i * ITEM + offset;
    }

    // ---- policy ------------------------------------------------------------------------------

    /** The captured {@code topmost_modal} fact ({@code 0}: none). */
    public int topmostModal() {
        return topmostModal;
    }

    /** Whether {@code node} takes focus and input: no modal, or within the topmost modal or an overlay above it. */
    public boolean inActiveLayer(int node, TopLayerTree tree) {
        return inActiveLayer(items, count, indexOf(items, count, topmostModal), node, tree);
    }

    /** Index of open overlay {@code nodeId}, or {@code -1}. */
    public int find(int nodeId) {
        if (nodeId == 0) return -1;
        for (int i = 0; i < count; i++) {
            if (items.getInt(i * ITEM + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID) == nodeId) return i;
        }
        return -1;
    }

    /**
     * O(1) {@code NV_TOP_LAYER_STATE_*} of packed {@code nodeId} in the attached frame:
     * {@code HOISTED} for an open top-layer root, {@code HIDDEN} for a closed overlay root (its
     * subtree stays alive but hidden), {@code NONE} otherwise and for stale or out-of-range ids.
     */
    public int topLayerState(int nodeId) {
        final int index = SceneReader.indexOf(nodeId);
        if (states == null || index >= capacity || !scene.isLive(index)
                || scene.generation(index) != SceneReader.generationOf(nodeId)) {
            return NvRuntimeAbi.TOP_LAYER_STATE_NONE;
        }
        return states.topLayerStatesAt(index);
    }

    /**
     * Inclusive containment over the captured tree (valid after detach, like the items): stale or
     * dead ids contain nothing. O(depth).
     */
    @Override
    public boolean isWithin(int node, int ancestor) {
        int cur = node;
        for (int depth = 0; cur != 0 && depth <= treeIds.length; depth++) {
            final int idx = SceneReader.indexOf(cur);
            if (idx >= treeIds.length || treeIds[idx] != cur) return false;
            if (cur == ancestor) return true;
            cur = treeParents[idx];
        }
        return false;
    }

    /**
     * {@link #press} over the captured items, {@code topmost_modal} fact and tree: the outcome of a
     * primary pointer DOWN at viewport {@code (x, y)} on press hit {@code hit} ({@link
     * FrameHost#pressHit}: an unsigned raw id, {@code 0}: nothing painted). An unknown hit
     * ({@link FrameHost#PRESS_HIT_UNKNOWN}) skips the policy: {@link #PRESS_NONE}, nothing
     * dismissed. Stateless.
     */
    public long pressOutcome(float x, float y, long hit, IntConsumer dismiss) {
        if (hit < 0) return PRESS_NONE;
        return press(items, count, topmostModal, x, y, (int) hit, this, dismiss);
    }

    /**
     * The "hide popovers until" outcome of a primary pointer DOWN at viewport {@code (x, y)} on
     * hit node {@code hit} ({@code 0}: none; the deepest painted node) over {@code count}
     * little-endian {@code NvOverlayItem}s at {@code items[0..)} (back to front), with the
     * {@code topmost_modal} fact {@code topmostModal} ({@code 0}, or a node not open: none; the
     * MODAL flags are never read). Only light-dismiss overlays and the topmost modal take
     * part; a manual overlay never stops the walk and never closes, but a press inside it lands in
     * an open overlay ({@link #PRESS_INSIDE} when nothing closes, never blocked by the modal below
     * it). The walk stops at the first overlay taking part that contains the press (hit within it,
     * or inside its box), at the first light-dismiss overlay whose active anchor holds the hit (an
     * anchor made inert by a modal is no anchor), and at the topmost modal. {@code dismiss}
     * receives every overlay to close, front to back. Packed as {@code target << 32 | barrier << 8
     * | kind}: read with {@link #pressKind}, {@link #pressTarget} (the backmost overlay closed) and
     * {@link #pressBarrier}.
     */
    public static long press(
            ByteBuffer items, int count, int topmostModal, float x, float y, int hit, TopLayerTree tree, IntConsumer dismiss) {
        final int modal = indexOf(items, count, topmostModal);
        int from = count;
        boolean barrier = false;
        boolean inside = false;
        for (int i = count - 1; i >= 0; i--) {
            final int at = i * ITEM;
            final int flags = items.getShort(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_FLAGS) & 0xFFFF;
            final boolean light = (flags & NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS) != 0;
            final boolean contained = within(tree, hit, items.getInt(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID))
                    || contains(items, at, x, y);
            if (i != modal && !light) {
                inside |= contained;
                continue;
            }
            if (contained) {
                inside = true;
                break;
            }
            if (i == modal) {
                barrier = !inside;
                if (light) from = i;
                break;
            }
            if (within(tree, hit, items.getInt(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_ANCHOR_NODE_ID))
                    && inActiveLayer(items, count, modal, hit, tree)) {
                inside = true;
                break;
            }
            from = i;
        }
        final long flag = barrier ? BARRIER : 0L;
        if (from == count) return flag | (barrier ? PRESS_BLOCKED_BY_MODAL : inside ? PRESS_INSIDE : PRESS_NONE);
        for (int i = count - 1; i >= from; i--) {
            final int at = i * ITEM;
            if ((items.getShort(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_FLAGS) & NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS) != 0) {
                dismiss.accept(items.getInt(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID));
            }
        }
        final long target = items.getInt(from * ITEM + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID) & 0xFFFFFFFFL;
        return (target << 32) | flag | PRESS_LIGHT_DISMISS;
    }

    /** {@code PRESS_*} kind of a {@link #press} result. */
    public static int pressKind(long press) {
        return (int) press & 0xFF;
    }

    /** The backmost overlay a {@link #PRESS_LIGHT_DISMISS} closes ({@code 0} otherwise). */
    public static int pressTarget(long press) {
        return (int) (press >>> 32);
    }

    /** The press must not reach anything below (a modal stopped it). */
    public static boolean pressBarrier(long press) {
        return (press & BARRIER) != 0L;
    }

    private static boolean within(TopLayerTree tree, int hit, int node) {
        return hit != 0 && node != 0 && tree.isWithin(hit, node);
    }

    /** Paint index of item {@code nodeId} (the {@code topmost_modal} fact), {@code count} when none. */
    private static int indexOf(ByteBuffer items, int count, int nodeId) {
        for (int i = count - 1; nodeId != 0 && i >= 0; i--) {
            if (items.getInt(i * ITEM + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID) == nodeId) return i;
        }
        return count;
    }

    /** {@code hit} takes input: no modal, or it lies within the topmost modal or an overlay above it. */
    private static boolean inActiveLayer(ByteBuffer items, int count, int modal, int hit, TopLayerTree tree) {
        if (modal == count) return true;
        for (int i = modal; i < count; i++) {
            if (within(tree, hit, items.getInt(i * ITEM + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID))) return true;
        }
        return false;
    }

    /** Inclusive containment of {@code (x, y)} in item {@code at}'s non-empty box (NaN never contains). */
    private static boolean contains(ByteBuffer items, int at, float x, float y) {
        final float rx = items.getFloat(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_X);
        final float ry = items.getFloat(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_Y);
        final float rw = items.getFloat(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_WIDTH);
        final float rh = items.getFloat(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_HEIGHT);
        return rw > 0f && rh > 0f && x >= rx && y >= ry && x <= rx + rw && y <= ry + rh;
    }
}
