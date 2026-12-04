package io.github.nativeview.host;

/**
 * Where a host sends event batches ({@link FrameHost}, and wrappers such as the Compose runtime
 * host): the target of the reusable writers {@link CloseBatch} and {@link KeySend}.
 */
public interface EventSink {
    /** Dispatches the events {@code writer} writes (deferred while a frame is consumed); a {@code STATUS_*} code. */
    int send(FrameHost.EventWriter writer);
}
