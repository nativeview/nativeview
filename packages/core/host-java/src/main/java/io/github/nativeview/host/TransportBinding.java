package io.github.nativeview.host;

/** Picks the {@link NativeTransport} of a live runtime. JDK 22+ replaces this class (Multi-Release JAR). */
final class TransportBinding {
    private TransportBinding() {}

    static NvTransport create(long surfaceHandle, long rawRuntimeHandle) {
        return new JniNvTransport(surfaceHandle);
    }
}
