package io.github.nativeview.host;

import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicReference;

/**
 * Process-wide registry of in-process module providers and the default {@link NvTransport} used by
 * zero-argument generated client constructors ({@code <Name>Client()}).
 */
public final class NvServiceRegistry {
    private static final ConcurrentHashMap<Integer, Object> PROVIDERS = new ConcurrentHashMap<>();
    private static final AtomicReference<NvTransport> DEFAULT_TRANSPORT = new AtomicReference<>(null);

    private NvServiceRegistry() {}

    /** Registers an in-process provider for {@code serviceId} (zero FFI hop). */
    public static void registerProvider(int serviceId, Object provider) {
        Objects.requireNonNull(provider, "provider");
        PROVIDERS.put(serviceId, provider);
    }

    /** Unregisters the in-process provider for {@code serviceId}. */
    public static void unregisterProvider(int serviceId) {
        PROVIDERS.remove(serviceId);
    }

    /** Returns the registered in-process provider for {@code serviceId} if it matches {@code type}. */
    public static <T> T provider(int serviceId, Class<T> type) {
        final Object raw = PROVIDERS.get(serviceId);
        return type.isInstance(raw) ? type.cast(raw) : null;
    }

    /** Sets (or clears with {@code null}) the default {@link NvTransport}. */
    public static void setDefaultTransport(NvTransport transport) {
        DEFAULT_TRANSPORT.set(transport);
    }

    /** Returns the registered default {@link NvTransport}, or {@code null} if unset. */
    public static NvTransport defaultTransport() {
        return DEFAULT_TRANSPORT.get();
    }

    /** Removes all registered providers and clears the default transport (for tests). */
    public static void clear() {
        PROVIDERS.clear();
        DEFAULT_TRANSPORT.set(null);
    }
}
