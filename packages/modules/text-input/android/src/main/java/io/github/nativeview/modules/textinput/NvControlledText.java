package io.github.nativeview.modules.textinput;

import java.util.ArrayDeque;
import java.util.Iterator;

/**
 * Canonical JVM controlled-text state machine shared by Android Views
 * ({@link NvTextInputAndroidComponent}) and Jetpack Compose
 * ({@code NvTextInputComposeComponent}), matching C++ {@code nv::text_input::ControlledText},
 * Swift {@code NvControlledTextState}, and Dart {@code NvControlledText}.
 *
 * <p>Tracks a 32-entry FIFO of in-flight user edits, absorbs lagging echoes without clobbering
 * newer typing, guards unchanged {@code appValue} before scanning {@code inFlight} (fixing the
 * {@code A -> B -> A} unrelated-frame echo race), handles explicit {@code ValueGeneration}
 * resets, and preserves deferred publishes / {@code ValueGeneration} resets across active IME
 * composition until composition ends or cancels.
 */
public final class NvControlledText {
    public static final int MAX_IN_FLIGHT = 32;

    private String appValue = "";
    private String dispatched = "";
    private final ArrayDeque<String> inFlight = new ArrayDeque<>();
    private int lastValueGen;
    private boolean synced;
    private boolean hasPendingPublish;
    private String pendingAppValue = "";
    private int pendingValueGen;
    private int publishSeq;

    public String appValue() {
        return appValue;
    }

    public String dispatched() {
        return dispatched;
    }

    public int lastValueGen() {
        return lastValueGen;
    }

    public boolean isSynced() {
        return synced;
    }

    public boolean hasPendingPublish() {
        return hasPendingPublish;
    }

    public String pendingAppValue() {
        return pendingAppValue;
    }

    public int pendingValueGen() {
        return pendingValueGen;
    }

    public int publishSeq() {
        return publishSeq;
    }

    /**
     * Records an app publish received while IME composition is active without advancing
     * {@link #appValue()} or {@link #lastValueGen()} until composition ends or cancels.
     */
    public void deferAppValue(String value, int valueGen) {
        pendingAppValue = value == null ? "" : value;
        pendingValueGen = valueGen;
        hasPendingPublish = true;
    }

    /** Clears any publish deferred during active IME composition. */
    public void clearPendingPublish() {
        hasPendingPublish = false;
        pendingAppValue = "";
    }

    /**
     * Records a committed user edit; returns {@code true} when {@code text} differs from
     * {@link #dispatched()} and should be emitted as {@code TextInput.Event.CHANGE}.
     */
    public boolean userEdited(String text) {
        final String next = text == null ? "" : text;
        if (next.equals(dispatched)) {
            return false;
        }
        dispatched = next;
        clearPendingPublish();
        if (inFlight.size() >= MAX_IN_FLIGHT) {
            inFlight.removeFirst();
        }
        inFlight.addLast(next);
        return true;
    }

    /**
     * Decides whether the host must write {@code value} into the widget while it currently displays
     * {@code shown}.
     *
     * <p>IMPORTANT: {@code valueGen} is strictly an explicit app-reset counter (unsigned 32-bit
     * bit pattern). Unrelated frames carrying unchanged {@code appValue} return {@code false}
     * before scanning {@code inFlight}, and lagging echoes matching an in-flight edit are absorbed
     * without clobbering newer typing.
     */
    public boolean appPublished(String value, String shown, int valueGen) {
        final String next = value == null ? "" : value;
        final String current = shown == null ? "" : shown;
        clearPendingPublish();
        publishSeq++;

        if (synced && valueGen != lastValueGen) {
            lastValueGen = valueGen;
            if (!next.equals(appValue) && popEcho(next)) {
                appValue = next;
                return false;
            }
            dispatched = next;
            inFlight.clear();
            appValue = next;
            return !next.equals(current);
        }
        lastValueGen = valueGen;

        if (synced && next.equals(appValue)) {
            return false;
        }

        boolean write = false;
        if (popEcho(next)) {
            // Lagging or current echo of an in-flight user edit absorbed.
        } else if (!synced || !next.equals(current)) {
            dispatched = next;
            inFlight.clear();
            write = true;
        }
        appValue = next;
        synced = true;
        return write;
    }

    /**
     * Replays a publish deferred during active IME composition once composition ends without
     * emitting a new user edit; returns {@code true} when {@link #appValue()} must be written to
     * the widget.
     */
    public boolean replayPendingPublish(String shown) {
        if (!hasPendingPublish) {
            return false;
        }
        final String next = pendingAppValue;
        final int gen = pendingValueGen;
        clearPendingPublish();
        return appPublished(next, shown, gen);
    }

    /**
     * Reconciles a synchronous app verdict (with its current {@code valueGen}) after dispatching an
     * edit; returns {@code true} when {@code value} must be written back to the widget (transformed
     * or rejected edit).
     */
    public boolean appAnswered(String value, int valueGen) {
        final String answer = value == null ? "" : value;
        clearPendingPublish();
        lastValueGen = valueGen;
        synced = true;
        inFlight.clear();
        final boolean write = !answer.equals(dispatched);
        if (write) {
            dispatched = answer;
        }
        appValue = answer;
        return write;
    }

    private boolean popEcho(String value) {
        if (inFlight.isEmpty()) {
            return false;
        }
        int matchIdx = -1;
        int idx = 0;
        for (String pending : inFlight) {
            if (pending.equals(value)) {
                matchIdx = idx;
                break;
            }
            idx++;
        }
        if (matchIdx < 0) {
            return false;
        }
        final Iterator<String> it = inFlight.iterator();
        for (int k = 0; k <= matchIdx && it.hasNext(); k++) {
            it.next();
            it.remove();
        }
        return true;
    }
}
