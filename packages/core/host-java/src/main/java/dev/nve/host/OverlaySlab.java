package dev.nve.host;

import dev.nve.host.generated.NveRuntimeAbi;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/**
 * The frame's top-layer overlays ({@code NveSceneView::overlays}, back to front) and
 * {@code top_layer_states}, validated once on attach, plus the one host-side overlay policy every
 * Java / Kotlin host shares: topmost modal, the close-request target, and the pointer-press
 * outcome (light dismiss with anchor exclusion, modal barrier) of the Skia shell reference.
 *
 * <p>Items are copied into reused owned memory together with what the policy derives from the
 * scene (each overlay's enclosing open overlay, its anchor's viewport box), so the items and the
 * policy stay valid after the reader detaches, until it attaches the next frame: hosts answer
 * input that arrives between frames. Only {@link #topLayerState} and {@link #topLayerRootOf} read
 * the live frame. Every read is allocation-free.
 */
public final class OverlaySlab {
    /** {@link #pressOutcome}: no open overlay reacts (the press reaches the scene). */
    public static final int PRESS_NONE = 0;
    /** {@link #pressOutcome}: the press lands inside overlay {@link #pressTarget()}. */
    public static final int PRESS_INSIDE = 1;
    /** {@link #pressOutcome}: send {@code close} to overlay {@link #pressTarget()}. */
    public static final int PRESS_LIGHT_DISMISS = 2;
    /** {@link #pressOutcome}: modal {@link #pressTarget()} blocks the press (no close). */
    public static final int PRESS_BLOCKED_BY_MODAL = 3;

    private static final int ITEM = NveRuntimeAbi.SIZEOF_OVERLAY_ITEM;

    private final SceneReader scene;
    private ByteBuffer items = ByteBuffer.allocate(0).order(ByteOrder.LITTLE_ENDIAN);
    private int count;
    /** Index of the open overlay enclosing overlay {@code i} in the scene tree, or {@code -1}. */
    private int[] parentOverlay = new int[0];
    /** Viewport box {@code (x, y, w, h)} of overlay {@code i}'s anchor; {@code w < 0} when unanchored. */
    private float[] anchorBox = new float[0];
    private ByteBuffer states;
    private int statesBase;
    private int capacity;
    /** The attached frame's validated items, copied by {@link #capture}. */
    private ByteBuffer pending;
    private int pendingBase;
    private int pendingCount;
    /** Per-slot validation stamp: rejects duplicate overlay node ids in O(n) without clearing. */
    private int[] seen = new int[0];
    private int stamp;
    private int pressTarget;

    OverlaySlab(SceneReader scene) {
        this.scene = scene;
    }

    /**
     * Validates the overlay items and the state slab against {@code rows} ({@code cap} rows,
     * already size-checked) and binds the state slab. Nothing is copied yet ({@link #capture}).
     */
    void attach(ByteBuffer ovs, int n, ByteBuffer stateSlab, ByteBuffer rows, int cap) {
        SceneReader.requireBytes(ovs, (long) n * ITEM, "overlays");
        SceneReader.requireBytes(stateSlab, cap, "topLayerStates");
        final ByteBuffer st = SceneReader.le(stateSlab);
        final int stBase = SceneReader.base(stateSlab);
        for (int i = 0; i < cap; i++) {
            if ((st.get(stBase + i) & 0xFF) > NveRuntimeAbi.TOP_LAYER_STATE_HIDDEN) {
                throw new SceneException(SceneException.Kind.INVALID_TOP_LAYER_STATE, "slot " + i);
            }
        }
        final ByteBuffer ov = SceneReader.le(ovs);
        final int ovBase = SceneReader.base(ovs);
        final ByteBuffer r = SceneReader.le(rows);
        final int rBase = SceneReader.base(rows);
        if (n > 0 && seen.length < cap) seen = new int[cap];
        if (++stamp == 0) {
            java.util.Arrays.fill(seen, 0);
            stamp = 1;
        }
        for (int i = 0; i < n; i++) {
            final int at = ovBase + i * ITEM;
            final int nid = ov.getInt(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID);
            if (!isLiveId(r, rBase, cap, nid)) invalid(i, "dead or stale node");
            final int idx = SceneReader.indexOf(nid);
            if (seen[idx] == stamp) invalid(i, "duplicate node " + Integer.toUnsignedString(nid));
            seen[idx] = stamp;
            final int anchor = ov.getInt(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_ANCHOR_NODE_ID);
            if (anchor != 0 && !isLiveId(r, rBase, cap, anchor)) invalid(i, "dead or stale anchor");
            final float x = ov.getFloat(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_X);
            final float y = ov.getFloat(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_Y);
            final float w = ov.getFloat(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_WIDTH);
            final float h = ov.getFloat(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_HEIGHT);
            if (!Float.isFinite(x) || !Float.isFinite(y) || !Float.isFinite(w) || !Float.isFinite(h) || w < 0f || h < 0f) {
                invalid(i, "invalid rect");
            }
            final int flags = ov.getShort(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_FLAGS) & 0xFFFF;
            final int layer = ov.get(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_LAYER) & 0xFF;
            final int pad = ov.get(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_PAD) & 0xFF;
            if (layer > NveRuntimeAbi.OVERLAY_LAYER_MAX || pad != 0 || (flags & ~NveRuntimeAbi.OVERLAY_FLAG_MASK) != 0) {
                invalid(i, "flags/layer/pad invalid");
            }
            if ((st.get(stBase + idx) & 0xFF) != NveRuntimeAbi.TOP_LAYER_STATE_HOISTED) {
                throw new SceneException(SceneException.Kind.INVALID_TOP_LAYER_STATE, "overlay " + i + " not hoisted");
            }
        }
        states = st;
        statesBase = stBase;
        capacity = cap;
        pending = ov;
        pendingBase = ovBase;
        pendingCount = n;
    }

    /** Copies the validated items and derives the policy inputs once every scene slab is bound. */
    void capture() {
        final int n = pendingCount;
        if (items.capacity() < n * ITEM) {
            items = ByteBuffer.allocate(Math.max(n * ITEM, items.capacity() * 2)).order(ByteOrder.LITTLE_ENDIAN);
            parentOverlay = new int[items.capacity() / ITEM];
            anchorBox = new float[4 * parentOverlay.length];
        }
        for (int b = 0; b < n * ITEM; b += 4) items.putInt(b, pending.getInt(pendingBase + b));
        count = n;
        pending = null;
        for (int i = 0; i < n; i++) {
            final int parentIdx = scene.resolve(scene.parent(SceneReader.indexOf(nodeId(i))));
            parentOverlay[i] = parentIdx > 0 ? find(topLayerRootOf(scene.nodeId(parentIdx))) : -1;
            final int anchor = anchorNodeId(i);
            anchorBox[4 * i + 2] = -1f;
            if (anchor != 0) resolveViewportBox(SceneReader.indexOf(anchor), 4 * i);
        }
    }

    /** Drops the live frame; the captured items and policy stay readable. */
    void detach() {
        states = pending = null;
        statesBase = capacity = pendingBase = pendingCount = 0;
    }

    /** Forgets the captured frame too (a rejected frame shows nothing). */
    void clear() {
        detach();
        count = pressTarget = 0;
    }

    private static void invalid(int i, String why) {
        throw new SceneException(SceneException.Kind.INVALID_OVERLAY, "overlay " + i + " " + why);
    }

    private static boolean isLiveId(ByteBuffer rows, int rowsBase, int cap, int nodeId) {
        final int idx = SceneReader.indexOf(nodeId);
        if (idx <= 0 || idx >= cap) return false;
        final int at = rowsBase + idx * NveRuntimeAbi.SIZEOF_NODE_ROW;
        return (rows.get(at + NveRuntimeAbi.NODE_ROW_OFFSET_FLAGS) & NveRuntimeAbi.NODE_ROW_FLAG_LIVE) != 0
                && (rows.get(at + NveRuntimeAbi.NODE_ROW_OFFSET_GENERATION) & 0xFF) == SceneReader.generationOf(nodeId);
    }

    /**
     * Writes live slot {@code index}'s viewport box into {@code anchorBox[at..at+4)}: its unscrolled
     * layout rect minus every scrolled ancestor's offset, re-based onto the published origin of
     * the open top-layer root it is hoisted under.
     */
    private void resolveViewportBox(int index, int at) {
        float dx = 0f;
        float dy = 0f;
        for (int cur = index, depth = 0; cur > 0 && depth < capacity; depth++) {
            final int id = scene.nodeId(cur);
            if (cur != index) {
                dx -= scene.scrollX(id);
                dy -= scene.scrollY(id);
            }
            final int k = (states.get(statesBase + cur) & 0xFF) == NveRuntimeAbi.TOP_LAYER_STATE_HOISTED ? find(id) : -1;
            if (k >= 0) {
                dx += x(k) - scene.x(cur);
                dy += y(k) - scene.y(cur);
                break;
            }
            final int parent = scene.parent(cur);
            cur = parent == 0 ? 0 : scene.resolve(parent);
        }
        anchorBox[at] = scene.x(index) + dx;
        anchorBox[at + 1] = scene.y(index) + dy;
        anchorBox[at + 2] = Math.max(0f, scene.width(index));
        anchorBox[at + 3] = Math.max(0f, scene.height(index));
    }

    // ---- items (back to front) ---------------------------------------------------------------

    public int count() {
        return count;
    }

    public int nodeId(int i) {
        return items.getInt(at(i, NveRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID));
    }

    /** Viewport-space origin and size (logical points). */
    public float x(int i) {
        return items.getFloat(at(i, NveRuntimeAbi.OVERLAY_ITEM_OFFSET_X));
    }

    public float y(int i) {
        return items.getFloat(at(i, NveRuntimeAbi.OVERLAY_ITEM_OFFSET_Y));
    }

    public float width(int i) {
        return items.getFloat(at(i, NveRuntimeAbi.OVERLAY_ITEM_OFFSET_WIDTH));
    }

    public float height(int i) {
        return items.getFloat(at(i, NveRuntimeAbi.OVERLAY_ITEM_OFFSET_HEIGHT));
    }

    /** {@code NVE_OVERLAY_FLAG_*} bits. */
    public int flags(int i) {
        return items.getShort(at(i, NveRuntimeAbi.OVERLAY_ITEM_OFFSET_FLAGS)) & 0xFFFF;
    }

    /** {@code NVE_OVERLAY_LAYER_*}. */
    public int layer(int i) {
        return items.get(at(i, NveRuntimeAbi.OVERLAY_ITEM_OFFSET_LAYER)) & 0xFF;
    }

    /** Scrim color, RGBA8888 {@code r | g<<8 | b<<16 | a<<24}; painted only with {@link #hasBackdropScrim}. */
    public int backdropColor(int i) {
        return items.getInt(at(i, NveRuntimeAbi.OVERLAY_ITEM_OFFSET_BACKDROP_COLOR));
    }

    /** Scrim color as Android / AWT {@code 0xAARRGGBB}. */
    public int backdropArgb(int i) {
        final int c = backdropColor(i);
        return (c & 0xFF000000) | ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >>> 16) & 0xFF);
    }

    /** Live {@code NodeId} of the resolved anchor, {@code 0} when unanchored. */
    public int anchorNodeId(int i) {
        return items.getInt(at(i, NveRuntimeAbi.OVERLAY_ITEM_OFFSET_ANCHOR_NODE_ID));
    }

    public boolean isModal(int i) {
        return (flags(i) & NveRuntimeAbi.OVERLAY_FLAG_MODAL) != 0;
    }

    public boolean hasBackdropScrim(int i) {
        return (flags(i) & NveRuntimeAbi.OVERLAY_FLAG_BACKDROP_SCRIM) != 0;
    }

    public boolean lightDismiss(int i) {
        return (flags(i) & NveRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS) != 0;
    }

    /** Takes close requests (hosts forward {@code Escape} / Back as a key; the runtime closes). */
    public boolean closeOnEscape(int i) {
        return (flags(i) & NveRuntimeAbi.OVERLAY_FLAG_CLOSE_ON_ESCAPE) != 0;
    }

    private int at(int i, int offset) {
        if (i < 0 || i >= count) throw new IndexOutOfBoundsException("overlay " + i + " of " + count);
        return i * ITEM + offset;
    }

    // ---- policy ------------------------------------------------------------------------------

    /** Index of open overlay {@code nodeId}, or {@code -1}. */
    public int find(int nodeId) {
        if (nodeId == 0) return -1;
        for (int i = 0; i < count; i++) {
            if (items.getInt(i * ITEM + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID) == nodeId) return i;
        }
        return -1;
    }

    /**
     * O(1) {@code NVE_TOP_LAYER_STATE_*} of packed {@code nodeId} in the attached frame:
     * {@code HOISTED} for an open top-layer root, {@code HIDDEN} for a closed overlay root (its
     * subtree stays alive but hidden), {@code NONE} otherwise and for stale or out-of-range ids.
     */
    public int topLayerState(int nodeId) {
        final int index = SceneReader.indexOf(nodeId);
        if (states == null || index >= capacity || !scene.isLive(index)
                || scene.generation(index) != SceneReader.generationOf(nodeId)) {
            return NveRuntimeAbi.TOP_LAYER_STATE_NONE;
        }
        return states.get(statesBase + index) & 0xFF;
    }

    /**
     * The open top-layer root whose subtree holds {@code nodeId} in the attached frame (itself
     * when it is one), or {@code 0}: the {@code hitRoot} of {@link #pressOutcome} for a host that
     * hit-tests the scene itself. O(depth).
     */
    public int topLayerRootOf(int nodeId) {
        int cur = nodeId;
        for (int depth = 0; cur != 0 && depth < capacity; depth++) {
            if (topLayerState(cur) == NveRuntimeAbi.TOP_LAYER_STATE_HOISTED) return cur;
            final int idx = scene.resolve(cur);
            if (idx <= 0) return 0;
            cur = scene.parent(idx);
        }
        return 0;
    }

    /** Index of the topmost modal overlay, or {@code -1}: everything beneath it is inert. */
    public int topmostModal() {
        for (int i = count - 1; i >= 0; i--) {
            if (isModal(i)) return i;
        }
        return -1;
    }

    /**
     * The overlay the runtime closes on an unconsumed {@code Escape} / Back: front to back, the
     * first modal or close-on-escape overlay owns the request and closes only if close-on-escape
     * ({@code LaidOutScene::close_request_target}). A host that must answer "did you consume
     * Back?" synchronously consumes iff this is non-zero, and forwards the key either way.
     */
    public int topmostCloseRequestTarget() {
        for (int i = count - 1; i >= 0; i--) {
            final int f = flags(i);
            if ((f & (NveRuntimeAbi.OVERLAY_FLAG_MODAL | NveRuntimeAbi.OVERLAY_FLAG_CLOSE_ON_ESCAPE)) != 0) {
                return (f & NveRuntimeAbi.OVERLAY_FLAG_CLOSE_ON_ESCAPE) != 0 ? nodeId(i) : 0;
            }
        }
        return 0;
    }

    /**
     * Outcome of a primary pointer DOWN at viewport {@code (x, y)}; {@code hitRoot} is the open
     * top-layer root whose subtree the host's hit test landed in ({@code 0}: none or unknown, e.g.
     * a scrim was hit). Front to back: inside an overlay (the hit is in its subtree, nested open
     * overlays included, or its box contains the point) ends the walk; a modal closes when
     * light-dismissable and otherwise blocks; a light-dismiss overlay closes unless the point is on
     * its anchor; manual overlays let the press through. {@link #pressTarget()} names the overlay
     * of a non-{@link #PRESS_NONE} outcome.
     */
    public int pressOutcome(float x, float y, int hitRoot) {
        final int hit = find(hitRoot);
        for (int i = count - 1; i >= 0; i--) {
            pressTarget = nodeId(i);
            if (encloses(i, hit) || contains(x(i), y(i), width(i), height(i), x, y)) return PRESS_INSIDE;
            final int f = flags(i);
            final boolean dismiss = (f & NveRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS) != 0;
            if ((f & NveRuntimeAbi.OVERLAY_FLAG_MODAL) != 0) return dismiss ? PRESS_LIGHT_DISMISS : PRESS_BLOCKED_BY_MODAL;
            if (dismiss) {
                final int a = 4 * i;
                if (!contains(anchorBox[a], anchorBox[a + 1], anchorBox[a + 2], anchorBox[a + 3], x, y)) {
                    return PRESS_LIGHT_DISMISS;
                }
                break;
            }
        }
        pressTarget = 0;
        return PRESS_NONE;
    }

    /** Overlay node id of the last {@link #pressOutcome} ({@code 0} for {@link #PRESS_NONE}). */
    public int pressTarget() {
        return pressTarget;
    }

    /** Overlay {@code outer} is overlay {@code inner} or encloses it through nested open overlays. */
    private boolean encloses(int outer, int inner) {
        for (int k = inner, depth = 0; k >= 0 && depth <= count; depth++) {
            if (k == outer) return true;
            k = parentOverlay[k];
        }
        return false;
    }

    private static boolean contains(float rx, float ry, float rw, float rh, float x, float y) {
        return rw >= 0f && x >= rx && y >= ry && x < rx + rw && y < ry + rh;
    }
}
