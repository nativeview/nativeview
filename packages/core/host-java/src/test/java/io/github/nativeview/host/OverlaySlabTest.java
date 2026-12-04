package io.github.nativeview.host;

import static io.github.nativeview.host.OverlaySlab.PRESS_INSIDE;
import static io.github.nativeview.host.OverlaySlab.PRESS_LIGHT_DISMISS;
import static io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_ANCHOR_NODE_ID;
import static io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_BACKDROP_COLOR;
import static io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_FLAGS;
import static io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_HEIGHT;
import static io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_LAYER;
import static io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID;
import static io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_WIDTH;
import static io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_X;
import static io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_Y;
import static io.github.nativeview.host.generated.NvRuntimeAbi.SIZEOF_OVERLAY_ITEM;
import static io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_FLAG_CLOSE_ON_ESCAPE;
import static io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS;
import static io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_FLAG_MODAL;
import static io.github.nativeview.host.generated.NvRuntimeAbi.TOP_LAYER_STATE_HIDDEN;
import static io.github.nativeview.host.generated.NvRuntimeAbi.TOP_LAYER_STATE_HOISTED;
import static io.github.nativeview.host.generated.NvRuntimeAbi.TOP_LAYER_STATE_NONE;

import io.github.nativeview.host.generated.NvSceneFacts;
import io.github.nativeview.host.generated.TopLayerVectors;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;

/**
 * {@link OverlaySlab}: validation, the snapshot (items and tree) that survives detach, and the
 * generated top-layer conformance vectors of the Rust reference.
 */
final class OverlaySlabTest {
    private OverlaySlabTest() {}

    // Slots: 1 root, 2 anchor button, 3 popover P, 4 modal M, 5 popover N nested in M,
    // 6 manual toast T, 7 scroll container (scrolled y = 50), 8 anchor inside the scroller.
    static final int P = 3, M = 4, N = 5, T = 6;
    static final int LD = OVERLAY_FLAG_LIGHT_DISMISS, MODAL = OVERLAY_FLAG_MODAL, COE = OVERLAY_FLAG_CLOSE_ON_ESCAPE;

    static PackedSceneBuilder scene() {
        final PackedSceneBuilder b = new PackedSceneBuilder(9, 1L, 1)
                .rect(1, 0, 0, 400, 400)
                .node(2, 1, 10, 10, 50, 20)
                .node(3, 1, 0, 0, 100, 100)
                .node(4, 1, 0, 0, 200, 200)
                .node(5, 4, 50, 50, 20, 20)
                .node(6, 1, 0, 0, 50, 50)
                .node(7, 1, 0, 300, 100, 100)
                .node(8, 7, 0, 320, 10, 10);
        return b.scroll(b.nodeId(7), 0f, 50f);
    }

    /** One overlay of a press case: slot, flags, box, anchor slot. */
    static final class Ov {
        final int slot;
        final int flags;
        final float x;
        final float y;
        final float w;
        final float h;
        final int anchor;

        Ov(int slot, int flags, float x, float y, float w, float h, int anchor) {
            this.slot = slot;
            this.flags = flags;
            this.x = x;
            this.y = y;
            this.w = w;
            this.h = h;
            this.anchor = anchor;
        }
    }

    static final Ov POP = new Ov(P, LD, 10, 40, 100, 100, 2);
    static final Ov MOD = new Ov(M, MODAL | COE, 100, 100, 200, 200, 0);
    static final Ov MOD_LD = new Ov(M, MODAL | LD, 100, 100, 200, 200, 0);
    static final Ov NESTED = new Ov(N, LD, 150, 150, 20, 20, 0);
    static final Ov TOAST = new Ov(T, 0, 350, 0, 50, 50, 0);
    static final int ITEM = SIZEOF_OVERLAY_ITEM;

    static SceneReader open(Ov... ovs) {
        final PackedSceneBuilder b = scene();
        for (Ov o : ovs) {
            b.overlay(o.slot, o.x, o.y, o.w, o.h, o.flags, 0, 0x8C2A170F, o.anchor);
            // The runtime publishes the topmost MODAL-flagged overlay as the topmost_modal fact.
            if ((o.flags & MODAL) != 0) b.topmostModal(o.slot);
        }
        return b.attach(new SceneReader());
    }

    static void run(Check c) {
        vectors(c);
        policy(c);
        validation(c);
    }

    /**
     * Every generated conformance vector ([INV:top-layer-policy-conformance]) through
     * {@link OverlaySlab#press}: the verdicts the Rust reference computed, plus the close keys.
     */
    static void vectors(Check c) {
        final TopLayerVectors.Press[] all = TopLayerVectors.press();
        c.that(all.length >= 40, "conformance vector count");
        for (TopLayerVectors.Press v : all) {
            final ByteBuffer items = ByteBuffer.allocate(v.overlays.length * ITEM).order(ByteOrder.LITTLE_ENDIAN);
            for (int i = 0; i < v.overlays.length; i++) {
                final TopLayerVectors.Item o = v.overlays[i];
                final int at = i * ITEM;
                items.putInt(at + OVERLAY_ITEM_OFFSET_NODE_ID, o.node)
                        .putFloat(at + OVERLAY_ITEM_OFFSET_X, o.x)
                        .putFloat(at + OVERLAY_ITEM_OFFSET_Y, o.y)
                        .putFloat(at + OVERLAY_ITEM_OFFSET_WIDTH, o.width)
                        .putFloat(at + OVERLAY_ITEM_OFFSET_HEIGHT, o.height)
                        .putShort(at + OVERLAY_ITEM_OFFSET_FLAGS, (short) o.flags)
                        .put(at + OVERLAY_ITEM_OFFSET_LAYER, (byte) o.layer)
                        .putInt(at + OVERLAY_ITEM_OFFSET_BACKDROP_COLOR, o.color)
                        .putInt(at + OVERLAY_ITEM_OFFSET_ANCHOR_NODE_ID, o.anchor);
            }
            final TopLayerTree tree = (node, ancestor) -> {
                int cur = node;
                for (int hops = 0; cur != 0 && hops <= v.tree.length / 2; hops++) {
                    if (cur == ancestor) return true;
                    int parent = 0;
                    for (int k = 0; k < v.tree.length; k += 2) {
                        if (v.tree[k] == cur) parent = v.tree[k + 1];
                    }
                    cur = parent;
                }
                return false;
            };
            final int[] dismissed = new int[v.overlays.length];
            final int[] n = {0};
            final long press = OverlaySlab.press(items, v.overlays.length, v.topmostModal, v.x, v.y, v.hit, tree, id -> dismissed[n[0]++] = id);
            c.eq(OverlaySlab.pressKind(press), v.outcome, v.name);
            c.eq(OverlaySlab.pressTarget(press), v.until, v.name + " until");
            c.that(OverlaySlab.pressBarrier(press) == v.modalBarrier, v.name + " barrier");
            c.that(Arrays.equals(Arrays.copyOf(dismissed, n[0]), v.dismissed), v.name + " dismissed " + Arrays.toString(Arrays.copyOf(dismissed, n[0])));
        }
        final String[] keys = TopLayerVectors.closeKeys();
        for (int i = 0; i < keys.length; i++) {
            c.that(NvSceneFacts.isCloseRequestKey(keys[i]) == TopLayerVectors.isCloseKey(i), "close key '" + keys[i] + "'");
        }
    }

    static void policy(Check c) {
        final PackedSceneBuilder ids = scene();
        final OverlaySlab o = open(POP, MOD, TOAST).overlays();
        c.eq(o.find(ids.nodeId(T)), 2, "find");
        c.eq(o.find(0), -1, "find null");
        c.eq(o.backdropArgb(0), 0x8C0F172A, "RGBA8888 -> ARGB");

        // Items, tree and press survive detach (input between frames); live-frame reads do not.
        final SceneReader s = open(MOD, NESTED);
        s.detach();
        final OverlaySlab d = s.overlays();
        c.eq(d.count(), 2, "items survive detach");
        c.that(d.isWithin(ids.nodeId(5), ids.nodeId(M)) && d.isWithin(ids.nodeId(M), ids.nodeId(M)), "captured tree");
        c.that(!d.isWithin(ids.nodeId(M), ids.nodeId(5)) && !d.isWithin(ids.nodeId(2), ids.nodeId(M)), "not within");
        c.that(!d.isWithin(ids.nodeId(5) + (1 << 24), ids.nodeId(M)) && !d.isWithin(99, ids.nodeId(1)), "stale or out of range");
        final int[] closed = {0};
        final long press = d.pressOutcome(5f, 5f, ids.nodeId(2), id -> closed[0] = id);
        c.eq(OverlaySlab.pressKind(press), PRESS_LIGHT_DISMISS, "press survives detach");
        c.eq(closed[0], ids.nodeId(N), "the popover above the modal closes");
        c.that(OverlaySlab.pressBarrier(press), "the modal still blocks");
        c.eq(OverlaySlab.pressKind(d.pressOutcome(155f, 155f, ids.nodeId(5), id -> {})), PRESS_INSIDE, "hit by tree");
        closed[0] = 0;
        final long unknown = d.pressOutcome(5f, 5f, FrameHost.PRESS_HIT_UNKNOWN, id -> closed[0] = id);
        c.that(OverlaySlab.pressKind(unknown) == OverlaySlab.PRESS_NONE && !OverlaySlab.pressBarrier(unknown) && closed[0] == 0,
                "an unknown hit skips the policy: nothing closes, nothing blocks");
        c.eq(d.topLayerState(ids.nodeId(M)), TOP_LAYER_STATE_NONE, "states need the live frame");
    }

    static void validation(Check c) {
        final PackedSceneBuilder ids = scene();
        final SceneReader s = scene().hiddenOverlay(P).overlay(M, 0, 0, 1, 1, MODAL, 1).attach(new SceneReader());
        c.eq(s.overlays().topLayerState(ids.nodeId(M)), TOP_LAYER_STATE_HOISTED, "hoisted");
        c.eq(s.overlays().topLayerState(ids.nodeId(P)), TOP_LAYER_STATE_HIDDEN, "hidden");
        c.eq(s.overlays().topLayerState(ids.nodeId(2)), TOP_LAYER_STATE_NONE, "none");

        final PackedSceneBuilder dup = scene().overlay(P, 0, 0, 1, 1, 0, 0).overlay(P, 0, 0, 1, 1, 0, 0);
        final SceneReader reader = open(MOD);
        final SceneException e = c.throwsA(SceneException.class, () -> dup.attach(reader), "duplicate overlay node");
        c.that(e != null && e.kind() == SceneException.Kind.INVALID_OVERLAY, "duplicate kind");
        c.eq(reader.overlays().count(), 0, "a rejected frame clears the captured overlays");
    }
}
