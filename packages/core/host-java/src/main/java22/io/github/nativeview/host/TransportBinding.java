package io.github.nativeview.host;

/** JDK 22+: {@link FfmNvTransport} when the runtime's symbols are visible, else {@link JniNvTransport}. */
final class TransportBinding {
    private TransportBinding() {}

    static NvTransport create(long surfaceHandle, long rawRuntimeHandle) {
        if (rawRuntimeHandle != 0L) {
            try {
                return new FfmNvTransport(rawRuntimeHandle);
            } catch (Throwable ignored) {
                // The current class loader does not see the symbols.
            }
        }
        return new JniNvTransport(surfaceHandle);
    }
}
