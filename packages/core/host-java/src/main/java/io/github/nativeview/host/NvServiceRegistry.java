package io.github.nativeview.host;

import java.util.Objects;
import java.util.ServiceLoader;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.Supplier;

/**
 * Process-wide registry of in-process module providers, lazy default module loaders/factories,
 * per-service local event hubs, and the default {@link NvTransport} used by zero-argument
 * generated client constructors ({@code <Name>Client()}).
 */
public final class NvServiceRegistry {
    private static final ConcurrentHashMap<Integer, Object> PROVIDERS = new ConcurrentHashMap<>();
    private static final ConcurrentHashMap<Integer, Supplier<Object>> DEFAULT_PROVIDER_FACTORIES =
            new ConcurrentHashMap<>();
    private static final ConcurrentHashMap<Integer, Object> DEFAULT_PROVIDERS = new ConcurrentHashMap<>();
    private static final ConcurrentHashMap<Integer, Runnable> DEFAULT_MODULE_LOADERS =
            new ConcurrentHashMap<>();
    private static final Set<Integer> LOADED_MODULES = ConcurrentHashMap.newKeySet();
    private static final AtomicReference<NvTransport> DEFAULT_TRANSPORT = new AtomicReference<>(null);
    private static final ConcurrentHashMap<Integer, NvTransport> EVENT_TRANSPORTS =
            new ConcurrentHashMap<>();
    private static final ConcurrentHashMap<Integer, Supplier<NvTransport>> DEFAULT_EVENT_FACTORIES =
            new ConcurrentHashMap<>();
    private static final ConcurrentHashMap<Integer, NvTransport> DEFAULT_EVENT_TRANSPORTS =
            new ConcurrentHashMap<>();
    private static final AtomicBoolean DEFAULTS_CLEARED = new AtomicBoolean(false);
    private static final AtomicBoolean SERVICE_LOADER_RAN = new AtomicBoolean(false);

    private NvServiceRegistry() {}

    private static void ensureServiceLoaderDiscovered() {
        if (SERVICE_LOADER_RAN.compareAndSet(false, true)) {
            try {
                for (NvModuleRegistrar registrar : ServiceLoader.load(NvModuleRegistrar.class)) {
                    registrar.register();
                }
            } catch (Throwable ignored) {
                // Ignore ServiceLoader failures on restricted environments.
            }
        }
    }

    /** Registers a lazy one-time module loader invoked on first {@code <Name>Client()} creation. */
    public static void registerDefaultModuleLoader(int serviceId, Runnable loader) {
        Objects.requireNonNull(loader, "loader");
        DEFAULT_MODULE_LOADERS.putIfAbsent(serviceId, loader);
    }

    /** Invokes any registered default module loader for {@code serviceId} at most once. */
    public static void ensureModuleLoaded(int serviceId) {
        if (DEFAULTS_CLEARED.get()) return;
        ensureServiceLoaderDiscovered();
        if (DEFAULTS_CLEARED.get()) return;
        final Runnable loader = DEFAULT_MODULE_LOADERS.get(serviceId);
        if (loader == null) return;
        if (LOADED_MODULES.add(serviceId)) {
            try {
                loader.run();
            } catch (Throwable t) {
                LOADED_MODULES.remove(serviceId);
                throw t;
            }
        }
    }

    /** Ensures the module for {@code serviceId} is loaded, then returns its registered provider. */
    public static <T> T resolveProvider(int serviceId, Class<T> type) {
        ensureModuleLoaded(serviceId);
        return provider(serviceId, type);
    }

    /** Ensures the module for {@code serviceId} is loaded, then returns the default transport. */
    public static NvTransport resolveDefaultTransport(int serviceId) {
        ensureModuleLoaded(serviceId);
        return defaultTransport();
    }

    /** Registers an explicit in-process provider override for {@code serviceId} (zero FFI hop). */
    public static void registerProvider(int serviceId, Object provider) {
        Objects.requireNonNull(provider, "provider");
        PROVIDERS.put(serviceId, provider);
    }

    /** Removes any explicit in-process provider override for {@code serviceId} (leaving defaults intact). */
    public static void unregisterProvider(int serviceId) {
        PROVIDERS.remove(serviceId);
    }

    /** Registers a lazy default provider factory (invoked at most once on first lookup). */
    public static void registerDefaultProviderFactory(int serviceId, Supplier<Object> factory) {
        Objects.requireNonNull(factory, "factory");
        DEFAULT_PROVIDER_FACTORIES.putIfAbsent(serviceId, factory);
    }

    /** Returns the registered in-process provider for {@code serviceId} if it matches {@code type}. */
    public static <T> T provider(int serviceId, Class<T> type) {
        final Object explicit = PROVIDERS.get(serviceId);
        if (explicit != null) {
            return type.isInstance(explicit) ? type.cast(explicit) : null;
        }
        if (DEFAULTS_CLEARED.get()) return null;
        ensureServiceLoaderDiscovered();
        if (DEFAULTS_CLEARED.get()) return null;
        Object resolved = DEFAULT_PROVIDERS.get(serviceId);
        if (resolved == null) {
            final Supplier<Object> factory = DEFAULT_PROVIDER_FACTORIES.get(serviceId);
            if (factory != null) {
                final Object created = factory.get();
                if (created != null && !DEFAULTS_CLEARED.get()) {
                    final Object prev = DEFAULT_PROVIDERS.putIfAbsent(serviceId, created);
                    resolved = prev != null ? prev : created;
                }
            }
        }
        return type.isInstance(resolved) ? type.cast(resolved) : null;
    }

    /** Sets (or clears with {@code null}) the default {@link NvTransport}. */
    public static void setDefaultTransport(NvTransport transport) {
        DEFAULT_TRANSPORT.set(transport);
    }

    /** Clears the default transport only if it is identical ({@code ==}) to {@code expected}. */
    public static void clearDefaultTransportIf(NvTransport expected) {
        if (expected != null) {
            DEFAULT_TRANSPORT.compareAndSet(expected, null);
        }
    }

    /** Returns the registered default {@link NvTransport}, or {@code null} if unset. */
    public static NvTransport defaultTransport() {
        return DEFAULT_TRANSPORT.get();
    }

    /** Registers an explicit per-service event transport (used when no default transport is set). */
    public static void registerEventTransport(int serviceId, NvTransport transport) {
        Objects.requireNonNull(transport, "transport");
        EVENT_TRANSPORTS.put(serviceId, transport);
    }

    /** Removes any explicit per-service event transport override for {@code serviceId}. */
    public static void unregisterEventTransport(int serviceId) {
        EVENT_TRANSPORTS.remove(serviceId);
    }

    /** Registers a lazy default per-service event transport factory. */
    public static void registerDefaultEventTransportFactory(int serviceId, Supplier<NvTransport> factory) {
        Objects.requireNonNull(factory, "factory");
        DEFAULT_EVENT_FACTORIES.putIfAbsent(serviceId, factory);
    }

    /**
     * Resolves the event transport for {@code serviceId}: {@link #defaultTransport()} → explicit
     * per-service override → lazy default per-service event hub.
     */
    public static NvTransport eventTransport(int serviceId) {
        final NvTransport tx = DEFAULT_TRANSPORT.get();
        if (tx != null) return tx;
        final NvTransport explicit = EVENT_TRANSPORTS.get(serviceId);
        if (explicit != null) return explicit;
        if (DEFAULTS_CLEARED.get()) return null;
        ensureServiceLoaderDiscovered();
        if (DEFAULTS_CLEARED.get()) return null;
        NvTransport resolved = DEFAULT_EVENT_TRANSPORTS.get(serviceId);
        if (resolved == null) {
            final Supplier<NvTransport> factory = DEFAULT_EVENT_FACTORIES.get(serviceId);
            if (factory != null) {
                final NvTransport created = factory.get();
                if (created != null && !DEFAULTS_CLEARED.get()) {
                    final NvTransport prev = DEFAULT_EVENT_TRANSPORTS.putIfAbsent(serviceId, created);
                    resolved = prev != null ? prev : created;
                }
            }
        }
        return resolved;
    }

    /** Clears active providers, transports, and suppresses defaults until {@link #restoreDefaults()}. */
    public static void clear() {
        DEFAULTS_CLEARED.set(true);
        PROVIDERS.clear();
        DEFAULT_PROVIDERS.clear();
        LOADED_MODULES.clear();
        DEFAULT_TRANSPORT.set(null);
        EVENT_TRANSPORTS.clear();
        DEFAULT_EVENT_TRANSPORTS.clear();
    }

    /** Re-enables module-registered default loaders and factories after {@link #clear()}. */
    public static void restoreDefaults() {
        DEFAULTS_CLEARED.set(false);
    }

    /** Returns {@code true} after {@link #clear()} until {@link #restoreDefaults()} is called. */
    public static boolean isDefaultsCleared() {
        return DEFAULTS_CLEARED.get();
    }
}
