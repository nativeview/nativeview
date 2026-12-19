package io.github.nativeview.host;

import java.nio.ByteBuffer;

/**
 * Byte-level service transport targeted by generated Kotlin caller clients.
 *
 * <p>Implemented by {@link JniNvTransport} (Android + JVM 11+ via JNI), {@code FfmNvTransport}
 * (desktop JVM 22+ via {@code java.lang.foreign}), and in-memory test transports.
 */
public interface NvTransport {
    /** Single-shot completion callback for an asynchronous service call. */
    @FunctionalInterface
    interface Completion {
        /**
         * Delivers the final {@code NvHostStatus} code and reply payload ({@code null} or empty
         * when no payload was returned).
         */
        void onComplete(int hostStatus, byte[] payload);
    }

    /** Zero-copy decoder reading a borrowed {@link ByteBuffer} view during sync/async/event dispatch. */
    @FunctionalInterface
    interface BufferDecoder<T> {
        T decode(ByteBuffer payload);
    }

    /** Single-shot completion callback delivering an already-decoded async result. */
    @FunctionalInterface
    interface DecodedCompletion<T> {
        void onComplete(int hostStatus, T value, Throwable decodeError);
    }

    /** Cancellation handle for an in-flight asynchronous service call. */
    @FunctionalInterface
    interface CancelHandle {
        /** Attempts to cancel the in-flight call (idempotent). */
        void cancel();
    }

    /** Listener receiving push events emitted for a subscribed service. */
    @FunctionalInterface
    interface EventListener {
        void onEvent(int eventId, int flags, byte[] payload);
    }

    /** Zero-copy push-event listener receiving a borrowed {@link ByteBuffer} view valid during callback. */
    @FunctionalInterface
    interface BufferEventListener {
        void onEvent(int eventId, int flags, ByteBuffer payload);
    }

    /** RAII subscription handle; call {@link #close()} to unsubscribe. */
    @FunctionalInterface
    interface EventSubscription extends AutoCloseable {
        @Override
        void close();
    }

    /**
     * Verifies that the runtime's registered service for {@code (serviceId, serviceName)} matches
     * {@code schemaHash}, throwing {@link DirectException} with {@code SCHEMA_MISMATCH} on drift.
     * No-op for transports without a native runtime registry (e.g. unit-test mocks).
     */
    default void verifySchema(int serviceId, long schemaHash, String serviceName) {}

    /**
     * Synchronously invokes {@code (serviceId, methodId, request)} and returns the reply bytes.
     * Throws {@link DirectException} on non-OK status.
     */
    byte[] invokeSync(int serviceId, int methodId, byte[] request);

    /**
     * Synchronously invokes {@code (serviceId, methodId, request)} and decodes the reply directly
     * from a borrowed {@link ByteBuffer} view (zero intermediate {@code byte[]} copy on native transports).
     */
    default <T> T invokeSyncDecoded(
            int serviceId, int methodId, byte[] request, BufferDecoder<T> decoder) {
        final byte[] reply = invokeSync(serviceId, methodId, request);
        return decoder.decode(ByteBuffer.wrap(reply != null ? reply : WireCodec.EMPTY_BYTES));
    }

    /**
     * Asynchronously invokes {@code (serviceId, methodId, request)}, delivering the result to
     * {@code onComplete} at most once (possibly synchronously before returning).
     */
    CancelHandle invokeAsync(int serviceId, int methodId, byte[] request, Completion onComplete);

    /**
     * Asynchronously invokes {@code (serviceId, methodId, request)} and decodes the reply directly
     * from a borrowed {@link ByteBuffer} view before native memory is released.
     */
    default <T> CancelHandle invokeAsyncDecoded(
            int serviceId,
            int methodId,
            byte[] request,
            BufferDecoder<T> decoder,
            DecodedCompletion<T> onComplete) {
        return invokeAsync(serviceId, methodId, request, (status, payload) -> {
            if (status != HybridRuntime.HostStatus.OK.code) {
                onComplete.onComplete(status, null, null);
                return;
            }
            try {
                final T val = decoder.decode(ByteBuffer.wrap(payload != null ? payload : WireCodec.EMPTY_BYTES));
                onComplete.onComplete(status, val, null);
            } catch (Throwable t) {
                onComplete.onComplete(status, null, t);
            }
        });
    }

    /** Subscribes {@code listener} to push events for {@code serviceId}. */
    EventSubscription subscribeEvents(int serviceId, EventListener listener);

    /** Subscribes {@code listener} to push events using a borrowed {@link ByteBuffer} view (zero copy on native transports). */
    default EventSubscription subscribeEventsDecoded(int serviceId, BufferEventListener listener) {
        return subscribeEvents(serviceId, (eventId, flags, payload) ->
                listener.onEvent(eventId, flags, ByteBuffer.wrap(payload != null ? payload : WireCodec.EMPTY_BYTES)));
    }
}
