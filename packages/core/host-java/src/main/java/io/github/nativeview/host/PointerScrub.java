package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;

/**
 * Feeds the pointer that opened a menu, and still holds it, to the core scrub state machine
 * ({@code SCRUB} samples) and applies what core decides: which row is highlighted, which haptic
 * plays, what the release activates. Nodes are highlighted and pressed by core itself. Reused
 * between menus; no sample allocates.
 */
public final class PointerScrub implements FrameHost.EventWriter {
    /** What lies under the pointer: an NV node, else a host-owned row, else nothing (both 0). */
    public static final class Target {
        public int nodeId;
        /** Any nonzero token that stays equal while the pointer is over the same row. */
        public int row;
    }

    /** The open menu. Coordinates are the ones the samples were given in. */
    public interface Menu {
        /** Writes what a release at {@code (x, y)} would activate, from live geometry, into {@code out}. */
        void hitTest(float x, float y, Target out);

        /** Moves the menu's own highlight to {@code row} (0: to none). */
        void highlightRow(int row);

        void activateRow(int row);

        /** The pointer entered a target: the OS selection tick. */
        void selectionHaptic();

        /** The release activated a target: the OS light impact. */
        void impactHaptic();
    }

    private final Menu menu;
    private final Target target = new Target();
    private final int[] outcome = new int[2];
    private EventSink sink;
    private int pointerId;
    private int pointerType;
    private int highlighted;
    private boolean active;
    private int kind;
    private int samplePointer;
    private long timestampUs;
    private float x;
    private float y;

    public PointerScrub(Menu menu) {
        this.menu = menu;
    }

    public boolean isActive() {
        return active;
    }

    /** The menu opened while {@code pointerId} rests at {@code (x, y)}. */
    public void begin(EventSink sink, int pointerId, int pointerType, long timestampUs, float x, float y) {
        cancel();
        if (sink == null) return;
        this.sink = sink;
        this.pointerId = pointerId;
        this.pointerType = pointerType;
        active = true;
        send(NvAbi.INTERACTION_EVENT_POINTER_DOWN, pointerId, timestampUs, x, y);
    }

    /** Another pointer went down: core ends the scrub without activation. */
    public void secondPointer(int pointerId, long timestampUs) {
        if (!active || pointerId == this.pointerId) return;
        send(NvAbi.INTERACTION_EVENT_POINTER_DOWN, pointerId, timestampUs, x, y);
        finish();
    }

    public void move(long timestampUs, float x, float y) {
        if (!active) return;
        sample(NvAbi.INTERACTION_EVENT_POINTER_MOVE, timestampUs, x, y);
        highlight(targeted() ? target.row : 0);
        if ((outcome[1] & NvRuntimeAbi.POINTER_OUTCOME_HAPTIC_SELECTION) != 0) menu.selectionHaptic();
    }

    /** The pointer was released: activates what lies under it, if core says so. */
    public void up(long timestampUs, float x, float y) {
        if (!active) return;
        // Ended first: an activated node may close the menu, which cancels.
        active = false;
        sample(NvAbi.INTERACTION_EVENT_POINTER_UP, timestampUs, x, y);
        final int row = targeted() ? target.row : 0;
        final boolean impact = (outcome[1] & NvRuntimeAbi.POINTER_OUTCOME_HAPTIC_IMPACT) != 0;
        finish();
        if (impact) menu.impactHaptic();
        if (row != 0) menu.activateRow(row);
    }

    /** The gesture was cancelled or the menu closed: ends without activation. */
    public void cancel() {
        if (!active) return;
        send(NvAbi.INTERACTION_EVENT_POINTER_CANCEL, pointerId, timestampUs, x, y);
        finish();
    }

    private void finish() {
        active = false;
        sink = null;
        highlight(0);
    }

    private void highlight(int row) {
        if (row == highlighted) return;
        highlighted = row;
        menu.highlightRow(row);
    }

    private boolean targeted() {
        return (outcome[1] & NvRuntimeAbi.POINTER_OUTCOME_TARGETED) != 0;
    }

    private void sample(int kind, long timestampUs, float x, float y) {
        target.nodeId = 0;
        target.row = 0;
        menu.hitTest(x, y, target);
        if (target.nodeId != 0) target.row = 0;
        send(kind, pointerId, timestampUs, x, y);
        target.nodeId = 0;
    }

    private void send(int kind, int pointerId, long timestampUs, float x, float y) {
        this.kind = kind;
        this.samplePointer = pointerId;
        this.timestampUs = timestampUs;
        this.x = x;
        this.y = y;
        outcome[0] = 0;
        outcome[1] = 0;
        if (sink != null) sink.sendEx(this, outcome);
    }

    @Override
    public void write(EventRingWriter ring) {
        final boolean hits = kind == NvAbi.INTERACTION_EVENT_POINTER_MOVE || kind == NvAbi.INTERACTION_EVENT_POINTER_UP;
        ring.pointerScrub(kind, timestampUs, x, y, samplePointer, pointerType, hits ? target.nodeId : 0, hits ? target.row : 0);
    }
}
