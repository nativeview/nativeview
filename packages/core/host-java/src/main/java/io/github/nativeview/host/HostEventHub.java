package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Package-private event subscription hub shared by {@link JniNvTransport} and
 * {@code FfmNvTransport}.
 *
 * <p>Reconciles native callback install/clear transitions strictly outside the monitor so
 * re-entrant unsubscribe during retained-event replay cannot self-deadlock, caches
 * {@link NvAbi#DIRECT_EVENT_FLAG_RETAINED} snapshots for subsequent subscribers, and isolates
 * listener exceptions.
 */
final class HostEventHub {
    private static final byte[] EMPTY = new byte[0];

    interface HookControl {
        void setInstalled(boolean installed);
    }

    private static final class SubEntry {
        final int serviceId;
        final NvTransport.EventListener listener;

        SubEntry(int serviceId, NvTransport.EventListener listener) {
            this.serviceId = serviceId;
            this.listener = listener;
        }
    }

    private static final class RetainedEvent {
        final int serviceId;
        final int eventId;
        final int flags;
        final byte[] payload;

        RetainedEvent(int serviceId, int eventId, int flags, byte[] payload) {
            this.serviceId = serviceId;
            this.eventId = eventId;
            this.flags = flags;
            this.payload = payload;
        }
    }

    private final HookControl hookControl;
    private final Object lock = new Object();
    private final List<SubEntry> subscribers = new CopyOnWriteArrayList<>();
    private final Map<Long, RetainedEvent> retainedEvents = new ConcurrentHashMap<>();
    private final AtomicBoolean closed = new AtomicBoolean(false);
    private boolean installed = false;
    private boolean syncInProgress = false;
    private Thread syncThread = null;
    private long hookGen = 0L;

    HostEventHub(HookControl hookControl) {
        this.hookControl = Objects.requireNonNull(hookControl, "hookControl");
    }

    boolean hasSubscribers() {
        return !subscribers.isEmpty();
    }

    NvTransport.EventSubscription subscribe(int serviceId, NvTransport.EventListener listener) {
        Objects.requireNonNull(listener, "listener");
        if (closed.get()) {
            return () -> {};
        }
        final SubEntry entry = new SubEntry(serviceId, listener);
        final List<RetainedEvent> toReplay = new ArrayList<>();
        synchronized (lock) {
            if (closed.get()) {
                return () -> {};
            }
            if (installed) {
                for (RetainedEvent ev : retainedEvents.values()) {
                    if (ev.serviceId == serviceId) {
                        toReplay.add(ev);
                    }
                }
            } else {
                hookGen++;
            }
            subscribers.add(entry);
        }
        syncHook();
        for (RetainedEvent ev : toReplay) {
            try {
                listener.onEvent(ev.eventId, ev.flags, ev.payload);
            } catch (Throwable ignored) {
                // Keep retained replay isolated per listener.
            }
        }
        return () -> {
            synchronized (lock) {
                subscribers.remove(entry);
                if (subscribers.isEmpty()) {
                    retainedEvents.clear();
                    hookGen++;
                }
            }
            syncHook();
        };
    }

    void dispatch(int serviceId, int eventId, int flags, byte[] payload) {
        final byte[] safePayload = payload != null ? payload : EMPTY;
        if ((flags & NvAbi.DIRECT_EVENT_FLAG_RETAINED) != 0) {
            final long key = (Integer.toUnsignedLong(serviceId) << 32) | Integer.toUnsignedLong(eventId);
            retainedEvents.put(key, new RetainedEvent(serviceId, eventId, flags, safePayload.clone()));
        }
        for (SubEntry entry : subscribers) {
            if (entry.serviceId == serviceId) {
                try {
                    entry.listener.onEvent(eventId, flags, safePayload);
                } catch (Throwable ignored) {
                    // One failing listener must not starve sibling subscribers.
                }
            }
        }
    }

    void close() {
        if (!closed.compareAndSet(false, true)) {
            return;
        }
        final Thread me = Thread.currentThread();
        synchronized (lock) {
            subscribers.clear();
            retainedEvents.clear();
            hookGen++;
            while (syncInProgress && syncThread != me) {
                try {
                    lock.wait();
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                    break;
                }
            }
        }
        syncHook();
    }

    private void syncHook() {
        final Thread me = Thread.currentThread();
        while (true) {
            final boolean want;
            final long targetGen;
            synchronized (lock) {
                if (syncInProgress) {
                    return;
                }
                want = !closed.get() && !subscribers.isEmpty();
                if (want == installed) {
                    return;
                }
                syncInProgress = true;
                syncThread = me;
                targetGen = hookGen;
            }
            try {
                hookControl.setInstalled(want);
            } finally {
                synchronized (lock) {
                    installed = want;
                    syncInProgress = false;
                    syncThread = null;
                    lock.notifyAll();
                }
            }
            synchronized (lock) {
                final boolean nowWant = !closed.get() && !subscribers.isEmpty();
                if (nowWant == installed && hookGen == targetGen) {
                    return;
                }
            }
        }
    }
}
