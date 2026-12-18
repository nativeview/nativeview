package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;

/**
 * In-process {@link NvTransport} delivering push events (with retained snapshot replay) to
 * zero-arg Kotlin/Java clients when a module is used standalone without an attached runtime.
 */
public final class NvLocalEventHub implements NvTransport {
    private static final class Retained {
        final int serviceId;
        final int eventId;
        final int flags;
        final byte[] payload;

        Retained(int serviceId, int eventId, int flags, byte[] payload) {
            this.serviceId = serviceId;
            this.eventId = eventId;
            this.flags = flags;
            this.payload = payload;
        }
    }

    private static final class Sub {
        final int serviceId;
        final EventListener listener;

        Sub(int serviceId, EventListener listener) {
            this.serviceId = serviceId;
            this.listener = listener;
        }
    }

    private final Object lock = new Object();
    private long nextSubId = 0L;
    private final Map<Long, Sub> subscribers = new HashMap<>();
    private final Map<Long, Retained> retained = new HashMap<>();

    @Override
    public byte[] invokeSync(int serviceId, int methodId, byte[] request) {
        throw new DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "NvLocalEventHub only delivers events");
    }

    @Override
    public CancelHandle invokeAsync(int serviceId, int methodId, byte[] request, Completion onComplete) {
        if (onComplete != null) {
            onComplete.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, null);
        }
        return () -> {};
    }

    /** Emits one raw event to all active subscribers for {@code serviceId}, caching if retained. */
    public void emit(int serviceId, int eventId, int flags, byte[] payload) {
        final byte[] bytes = payload != null ? payload : new byte[0];
        final List<EventListener> targets = new ArrayList<>();
        synchronized (lock) {
            if ((flags & NvAbi.DIRECT_EVENT_FLAG_RETAINED) != 0) {
                final long key = (((long) serviceId) << 32) | (eventId & 0xFFFF_FFFFL);
                retained.put(key, new Retained(serviceId, eventId, flags, bytes));
            }
            for (Sub sub : subscribers.values()) {
                if (sub.serviceId == serviceId) targets.add(sub.listener);
            }
        }
        for (EventListener listener : targets) {
            try {
                listener.onEvent(eventId, flags, bytes);
            } catch (Throwable ignored) {
                // Isolate subscriber exceptions so other listeners still receive events.
            }
        }
    }

    @Override
    public EventSubscription subscribeEvents(int serviceId, EventListener listener) {
        Objects.requireNonNull(listener, "listener");
        final long subId;
        final List<Retained> replay = new ArrayList<>();
        synchronized (lock) {
            subId = ++nextSubId;
            subscribers.put(subId, new Sub(serviceId, listener));
            for (Retained item : retained.values()) {
                if (item.serviceId == serviceId) replay.add(item);
            }
        }
        for (Retained item : replay) {
            try {
                listener.onEvent(item.eventId, item.flags, item.payload);
            } catch (Throwable ignored) {
            }
        }
        return () -> {
            synchronized (lock) {
                subscribers.remove(subId);
            }
        };
    }
}
