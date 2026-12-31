package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvPressPolicy;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

/**
 * Which press moves the focus, and where to: the port of {@code nativeview_engine::press_focus}
 * ([INV:press-focus-conformance]). As in a browser, a press ends what people edit unless it lands on something that leaves the
 * focus alone.
 *
 * <p>An instance finds the press among the samples of all contacts:
 * <ul>
 *   <li>A mouse presses on the way down, with its primary button.
 *   <li>A finger or a pen presses when it lifts: scrolling a page does not end an edit. It was the only contact, stayed within
 *       the slop, lifted before the time of a long press, and no gesture took it.
 * </ul>
 *
 * <p>Ask twice for each sample. {@link #before} comes before the app hears of it, so that what the app focuses in answer to the
 * release of a finger keeps the focus. {@link #after} comes with the answer of the core. Samples that go to a native control
 * and not to the core count too, with an empty answer.
 */
public final class FocusPress {
    private final float slop;
    private final long longPressUs;
    /** Contacts that are down. */
    private final int[] down = new int[NvPressPolicy.MAX_ACTIVE_POINTERS];
    private int count;

    /** A finger that can still turn out to be a press. */
    private boolean isCandidate;
    private int id;
    private float x;
    private float y;
    private long sinceUs;
    /** Whether the core has answered to the finger that went down, and whether the app captured it then. */
    private boolean isAnswered;
    private boolean isCaptured;

    /** What the OS calls a tap: {@code slop} in logical points, and the time of a long press. {@code 0} keeps the default. */
    public FocusPress(float slop, int longPressMs) {
        this.slop = slop > 0f ? slop : NvPressPolicy.TOUCH_SLOP_DP;
        this.longPressUs = (longPressMs > 0 ? longPressMs : NvPressPolicy.LONG_PRESS_MS) * 1000L;
    }

    /**
     * Focus target of a primary press on {@code hit} (the deepest painted node, {@code 0}: nothing): the nearest focusable
     * ancestor-or-self, {@code 0} to blur, or {@code current} when the walk reaches an
     * {@code Interaction.keep_focus_on_press} node first. The keeper itself never takes the focus.
     */
    public static int target(SceneReader s, int hit, int current) {
        final TableReader interaction = s.findTable(NvTables.Interaction.KEY);
        int i = hit == 0 ? -1 : s.resolve(hit);
        for (int depth = 0; i > 0 && depth < NvRuntimeAbi.MAX_TREE_DEPTH; depth++) {
            final int r = s.rowOf(interaction, i);
            if (r >= 0 && interaction.bool(r, NvTables.Interaction.KEEP_FOCUS_ON_PRESS)) return current;
            if (s.facts().focusableAt(i) != 0) return s.nodeId(i);
            final int parent = s.parent(i);
            final int next = parent == 0 ? -1 : s.resolve(parent);
            if (next == i) return 0;
            i = next;
        }
        return 0;
    }

    /**
     * Whether this sample ends the press of a finger or pen that moves the focus. {@code event} is
     * {@code NvAbi.INTERACTION_EVENT_POINTER_*}, {@code atX} and {@code atY} are in logical points.
     */
    public boolean before(int event, int contact, int pointerType, float atX, float atY, long timestampUs) {
        if (pointerType == NvAbi.POINTER_TYPE_MOUSE) return false;
        switch (event) {
            case NvAbi.INTERACTION_EVENT_POINTER_DOWN:
                lift(contact); // its release was lost
                isCandidate = count == 0;
                if (count < down.length) down[count++] = contact;
                id = contact;
                x = atX;
                y = atY;
                sinceUs = timestampUs;
                isAnswered = false;
                return false;
            case NvAbi.INTERACTION_EVENT_POINTER_MOVE:
                if (contact == id && !isNear(atX, atY)) isCandidate = false;
                return false;
            case NvAbi.INTERACTION_EVENT_POINTER_UP:
                lift(contact);
                if (!isCandidate || contact != id) return false;
                isCandidate = false;
                return isNear(atX, atY) && timestampUs - sinceUs < longPressUs;
            case NvAbi.INTERACTION_EVENT_POINTER_CANCEL:
                lift(contact);
                isCandidate = false;
                return false;
            default:
                return false;
        }
    }

    /**
     * Whether this sample, which the core answered with the {@code NvRuntimeAbi.POINTER_OUTCOME_*} bits {@code outcome}, is the
     * press of a mouse that moves the focus.
     */
    public boolean after(int event, int pointerType, int button, int outcome) {
        final boolean isTaken =
                (outcome & (NvRuntimeAbi.POINTER_OUTCOME_CONSUMED | NvRuntimeAbi.POINTER_OUTCOME_MODAL_BARRIER)) != 0;
        if (pointerType == NvAbi.POINTER_TYPE_MOUSE) {
            return event == NvAbi.INTERACTION_EVENT_POINTER_DOWN && button == 0 && !isTaken;
        }
        // What captures every contact that goes down still gets presses. What captures one later started a gesture.
        final boolean isClaimed = (outcome & NvRuntimeAbi.POINTER_OUTCOME_CLAIMED) != 0;
        if (!isAnswered) {
            isAnswered = true;
            isCaptured = isClaimed;
        }
        if (isTaken || (isClaimed && !isCaptured)) isCandidate = false;
        return false;
    }

    /** Forgets all contacts: the OS took them away, or the surface is gone. */
    public void clear() {
        count = 0;
        isCandidate = false;
    }

    private boolean isNear(float atX, float atY) {
        final float dx = atX - x, dy = atY - y;
        return dx * dx + dy * dy <= slop * slop;
    }

    private void lift(int contact) {
        for (int i = 0; i < count; i++) {
            if (down[i] == contact) {
                down[i] = down[--count];
                return;
            }
        }
    }
}
