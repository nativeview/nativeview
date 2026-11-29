package dev.nve.host;

import static dev.nve.host.OverlaySlab.PRESS_BLOCKED_BY_MODAL;
import static dev.nve.host.OverlaySlab.PRESS_INSIDE;
import static dev.nve.host.OverlaySlab.PRESS_LIGHT_DISMISS;
import static dev.nve.host.OverlaySlab.PRESS_NONE;
import static dev.nve.host.generated.NveRuntimeAbi.OVERLAY_FLAG_CLOSE_ON_ESCAPE;
import static dev.nve.host.generated.NveRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS;
import static dev.nve.host.generated.NveRuntimeAbi.OVERLAY_FLAG_MODAL;
import static dev.nve.host.generated.NveRuntimeAbi.TOP_LAYER_STATE_HIDDEN;
import static dev.nve.host.generated.NveRuntimeAbi.TOP_LAYER_STATE_HOISTED;
import static dev.nve.host.generated.NveRuntimeAbi.TOP_LAYER_STATE_NONE;

/**
 * {@link OverlaySlab}: validation, close-request target, topmost modal, and the table-driven
 * press outcomes of the Skia shell reference (the same cases as the Dart and TS suites).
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
    static final Ov SCROLLED_ANCHOR = new Ov(P, LD, 200, 0, 50, 50, 8);

    static SceneReader open(Ov... ovs) {
        final PackedSceneBuilder b = scene();
        for (Ov o : ovs) b.overlay(o.slot, o.x, o.y, o.w, o.h, o.flags, 0, 0x8C2A170F, o.anchor);
        return b.attach(new SceneReader());
    }

    static void run(Check c) {
        press(c);
        policy(c);
        validation(c);
    }

    /** {name, overlays, x, y, hit-root slot, expected outcome, expected target slot}. */
    static void press(Check c) {
        final Object[][] cases = {
            {"no overlays", new Ov[] {}, 5f, 5f, 0, PRESS_NONE, 0},
            {"inside the popover box", new Ov[] {POP}, 20f, 50f, 0, PRESS_INSIDE, P},
            {"outside closes the popover", new Ov[] {POP}, 300f, 380f, 0, PRESS_LIGHT_DISMISS, P},
            {"the anchor never light-dismisses", new Ov[] {POP}, 20f, 15f, 0, PRESS_NONE, 0},
            {"hit in the subtree beyond the box", new Ov[] {POP}, 300f, 380f, P, PRESS_INSIDE, P},
            {"modal blocks without light dismiss", new Ov[] {MOD}, 5f, 5f, 0, PRESS_BLOCKED_BY_MODAL, M},
            {"light-dismiss modal closes", new Ov[] {MOD_LD}, 5f, 5f, 0, PRESS_LIGHT_DISMISS, M},
            {"inside the modal", new Ov[] {MOD}, 150f, 120f, M, PRESS_INSIDE, M},
            {"modal body closes its nested popover", new Ov[] {MOD, NESTED}, 120f, 120f, M, PRESS_LIGHT_DISMISS, N},
            {"nested popover hit", new Ov[] {MOD, NESTED}, 155f, 155f, N, PRESS_INSIDE, N},
            {"a nested hit is inside the enclosing modal", new Ov[] {NESTED, MOD}, 5f, 5f, N, PRESS_INSIDE, M},
            {"manual toast is skipped", new Ov[] {POP, TOAST}, 300f, 380f, 0, PRESS_LIGHT_DISMISS, P},
            {"inside the manual toast", new Ov[] {POP, TOAST}, 360f, 10f, T, PRESS_INSIDE, T},
            {"popover above the modal closes first", new Ov[] {MOD, POP}, 5f, 390f, 0, PRESS_LIGHT_DISMISS, P},
            {"scrolled anchor at its viewport box", new Ov[] {SCROLLED_ANCHOR}, 5f, 275f, 0, PRESS_NONE, 0},
            {"scrolled anchor's unscrolled box closes", new Ov[] {SCROLLED_ANCHOR}, 5f, 325f, 0, PRESS_LIGHT_DISMISS, P},
        };
        final PackedSceneBuilder ids = scene();
        for (Object[] k : cases) {
            final String name = (String) k[0];
            final SceneReader s = open((Ov[]) k[1]);
            final int hit = (int) k[4];
            final OverlaySlab o = s.overlays();
            c.eq(o.pressOutcome((float) k[2], (float) k[3], hit == 0 ? 0 : ids.nodeId(hit)), (int) k[5], name);
            final int target = (int) k[6];
            c.eq(o.pressTarget(), target == 0 ? 0 : ids.nodeId(target), name + " target");
        }
    }

    static void policy(Check c) {
        final PackedSceneBuilder ids = scene();
        final Object[][] close = {
            {"none open", new Ov[] {}, 0},
            {"light dismiss alone takes no close request", new Ov[] {POP}, 0},
            {"close-on-escape popover", new Ov[] {new Ov(P, LD | COE, 0, 0, 1, 1, 0)}, P},
            {"front close-on-escape wins", new Ov[] {new Ov(M, MODAL, 0, 0, 1, 1, 0), new Ov(P, COE, 0, 0, 1, 1, 0)}, P},
            {"a non-escapable modal owns and blocks", new Ov[] {new Ov(P, COE, 0, 0, 1, 1, 0), new Ov(M, MODAL, 0, 0, 1, 1, 0)}, 0},
            {"escapable modal", new Ov[] {MOD}, M},
        };
        for (Object[] k : close) {
            final int want = (int) k[2];
            c.eq(open((Ov[]) k[1]).overlays().topmostCloseRequestTarget(), want == 0 ? 0 : ids.nodeId(want), (String) k[0]);
        }
        final OverlaySlab o = open(POP, MOD, TOAST).overlays();
        c.eq(o.topmostModal(), 1, "topmost modal index");
        c.eq(open(POP, TOAST).overlays().topmostModal(), -1, "no modal");
        c.eq(o.find(ids.nodeId(T)), 2, "find");
        c.eq(o.find(0), -1, "find null");
        c.eq(o.backdropArgb(0), 0x8C0F172A, "RGBA8888 -> ARGB");
        c.eq(o.topLayerRootOf(ids.nodeId(5)), ids.nodeId(M), "nested node's root is the modal");
        c.eq(open(POP).overlays().topLayerRootOf(ids.nodeId(8)), 0, "not in the top layer");

        // Items and policy survive detach (input between frames); live-frame reads do not.
        final SceneReader s = open(MOD);
        s.detach();
        c.eq(s.overlays().count(), 1, "items survive detach");
        c.eq(s.overlays().topmostCloseRequestTarget(), ids.nodeId(M), "policy survives detach");
        c.eq(s.overlays().pressOutcome(5f, 5f, 0), PRESS_BLOCKED_BY_MODAL, "press survives detach");
        c.eq(s.overlays().topLayerState(ids.nodeId(M)), TOP_LAYER_STATE_NONE, "states need the live frame");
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
