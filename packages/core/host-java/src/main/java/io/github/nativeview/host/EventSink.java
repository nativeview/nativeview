package io.github.nativeview.host;

/**
 * Where a host sends event batches ({@link FrameHost}, and wrappers such as the Compose runtime
 * host): the target of the reusable writers {@link CloseBatch} and {@link KeySend}.
 */
public interface EventSink {
    /** Dispatches the events {@code writer} writes (deferred while a frame is consumed); a {@code STATUS_*} code. */
    int send(FrameHost.EventWriter writer);

    /**
     * Dispatches the events {@code writer} writes via {@code dispatch_events_ex}, writing the
     * aggregate {@code NvRuntimeAbi.INPUT_DISPOSITION_*} code into {@code outDisposition[0]} and,
     * when {@code outDisposition} has a second slot, the raw-pointer {@code POINTER_OUTCOME_*}
     * bits into {@code outDisposition[1]}.
     */
    default int sendEx(FrameHost.EventWriter writer, int[] outDisposition) {
        if (outDisposition != null && outDisposition.length > 0) {
            outDisposition[0] = io.github.nativeview.host.generated.NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH;
        }
        return send(writer);
    }
}
