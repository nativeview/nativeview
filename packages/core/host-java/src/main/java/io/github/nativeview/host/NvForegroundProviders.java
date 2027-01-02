package io.github.nativeview.host;

import java.util.Map;
import java.util.WeakHashMap;

/**
 * One provider per screen for a service that is bound to an Android {@code Activity}:
 * {@link NvServiceRegistry} always has the provider of the screen in front.
 */
public final class NvForegroundProviders<S, P> {
    private final int serviceId;
    private final Map<S, P> providers = new WeakHashMap<>();
    private final NvForeground<S> front = new NvForeground<>();

    public NvForegroundProviders(int serviceId) {
        this.serviceId = serviceId;
    }

    /** {@code screen} exists and is served by {@code provider}; it counts as in front. */
    public synchronized void add(S screen, P provider) {
        providers.put(screen, provider);
        enter(screen);
    }

    /** {@code screen} came to the front (nothing happens for a screen without a provider). */
    public synchronized void enter(S screen) {
        final P provider = providers.get(screen);
        if (provider == null) return;
        front.enter(screen);
        NvServiceRegistry.registerProvider(serviceId, provider);
    }

    /** {@code screen} is gone; returns its provider, or {@code null} if it had none. */
    public synchronized P remove(S screen) {
        final P provider = providers.remove(screen);
        if (front.leave(screen)) NvServiceRegistry.unregisterProvider(serviceId);
        return provider;
    }
}
