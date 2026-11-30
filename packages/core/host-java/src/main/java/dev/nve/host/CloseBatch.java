package dev.nve.host;

import dev.nve.host.generated.NveAbi;
import dev.nve.host.generated.NveRuntimeAbi;
import java.util.Arrays;
import java.util.function.IntConsumer;

/**
 * A reusable batch of non-bubbling {@code "close"} custom events (the overlays one press
 * light-dismisses, front to back): collect the ids as the {@code dismiss} sink of
 * {@link OverlaySlab#pressOutcome}, then {@link #dispatchClose} them in one batch, only on a
 * {@code PRESS_LIGHT_DISMISS} outcome ([INV:close-request-single-path]: the one host-java close
 * helper). Allocation-free once the id array has grown to the deepest stack seen.
 */
public final class CloseBatch implements IntConsumer, FrameHost.EventWriter {
    private int[] ids = new int[4];
    private int count;
    private long timestampUs;

    /** Forgets the collected ids. */
    public void clear() {
        count = 0;
    }

    public int count() {
        return count;
    }

    /** Collects overlay {@code nodeId}. */
    @Override
    public void accept(int nodeId) {
        if (count == ids.length) ids = Arrays.copyOf(ids, 2 * count);
        ids[count++] = nodeId;
    }

    /** Sends one {@code close} per collected id, stamped {@code timestampUs}; a {@code STATUS_*} code. */
    public int dispatchClose(EventSink host, long timestampUs) {
        if (count == 0) return NveRuntimeAbi.STATUS_OK;
        this.timestampUs = timestampUs;
        return host.send(this);
    }

    @Override
    public void write(EventRingWriter ring) {
        for (int i = 0; i < count; i++) ring.custom(ids[i], timestampUs, "close", null, NveAbi.EVENT_FLAG_NO_BUBBLE);
    }
}
