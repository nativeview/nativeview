package io.github.nativeview.host;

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
     * Throws {@link WireCodec.DirectException} on non-OK status.
     */
    byte[] invokeSync(int serviceId, int methodId, byte[] request);

    /**
     * Asynchronously invokes {@code (serviceId, methodId, request)}, delivering the result to
     * {@code onComplete} at most once (possibly synchronously before returning).
     */
    CancelHandle invokeAsync(int serviceId, int methodId, byte[] request, Completion onComplete);

    /** Subscribes {@code listener} to push events for {@code serviceId}. */
    EventSubscription subscribeEvents(int serviceId, EventListener listener);
}
