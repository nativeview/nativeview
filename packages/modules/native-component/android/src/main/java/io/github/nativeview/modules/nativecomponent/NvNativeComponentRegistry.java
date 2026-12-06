package io.github.nativeview.modules.nativecomponent;

import io.github.nativeview.host.Utf8;
import io.github.nativeview.modules.nativecomponent.generated.NvNativeComponentPolicy;

import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Thread-safe {@code nv.native_component} name → {@link NvNativeComponentFactory} map. Register
 * factories before or after the host starts; nodes created afterwards use them. Names longer than
 * {@code NATIVE_COMPONENT_MAX_NAME_BYTES} (UTF-8) never resolve, so they render the placeholder.
 */
public final class NvNativeComponentRegistry {
    private static final NvNativeComponentRegistry SHARED = new NvNativeComponentRegistry();

    private final ConcurrentHashMap<String, NvNativeComponentFactory> factories = new ConcurrentHashMap<>();

    /** The process-wide registry the default components read. */
    public static NvNativeComponentRegistry shared() {
        return SHARED;
    }

    /** Registers (or replaces) the factory of {@code name}; returns {@code this}. */
    public NvNativeComponentRegistry register(String name, NvNativeComponentFactory factory) {
        factories.put(Objects.requireNonNull(name, "name"), Objects.requireNonNull(factory, "factory"));
        return this;
    }

    /** Removes the factory of {@code name}; live views keep theirs until they are recreated. */
    public NvNativeComponentRegistry unregister(String name) {
        if (name != null) factories.remove(name);
        return this;
    }

    /** The factory of {@code name}, or {@code null} when unregistered or over the name cap. */
    public NvNativeComponentFactory find(String name) {
        if (name == null || Utf8.encodedLength(name) > NvNativeComponentPolicy.NATIVE_COMPONENT_MAX_NAME_BYTES) return null;
        return factories.get(name);
    }
}
