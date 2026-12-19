package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import java.nio.ByteBuffer;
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
 * re-entrant unsubscribe during retained-event replay cannot self-deadlock, waits for cross-thread
 * hook transitions so concurrent subscribers never miss retained events, tracks monotonic retained
 * sequence numbers to prevent duplicate replays, and supports zero-copy borrowed {@link ByteBuffer}
 * dispatch.
 */
final class HostEventHub {
    private static final byte[] EMPTY = WireCodec.EMPTY_BYTES;
    private static final ByteBuffer EMPTY_BUF = ByteBuffer.wrap(EMPTY).asReadOnlyBuffer();

    interface HookControl {
        void setInstalled(boolean installed);
    }

    private static final class SubEntry {
        final int serviceId;
        final NvTransport.EventListener bytesListener;
        final NvTransport.BufferEventListener bufListener;
        long maxDeliveredSeq = 0L;

        SubEntry(int serviceId, NvTransport.EventListener bytesListener, NvTransport.BufferEventListener bufListener) {
            this.serviceId = serviceId;
            this.bytesListener = bytesListener;
            this.bufListener = bufListener;
        }
    }

    private static final class RetainedEvent {
        final long seq;
        final int serviceId;
        final int eventId;
        final int flags;
        final byte[] payload;

        RetainedEvent(long seq, int serviceId, int eventId, int flags, byte[] payload) {
            this.seq = seq;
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
    private long retainedSeq = 0L;

    HostEventHub(HookControl hookControl) {
        this.hookControl = Objects.requireNonNull(hookControl, "hookControl");
    }

    boolean hasSubscribers() {
        return !subscribers.isEmpty();
    }

    NvTransport.EventSubscription subscribe(int serviceId, NvTransport.EventListener listener) {
        Objects.requireNonNull(listener, "listener");
        return subscribeEntry(new SubEntry(serviceId, listener, null));
    }

    NvTransport.EventSubscription subscribeBuffer(int serviceId, NvTransport.BufferEventListener listener) {
        Objects.requireNonNull(listener, "listener");
        return subscribeEntry(new SubEntry(serviceId, null, listener));
    }

    private NvTransport.EventSubscription subscribeEntry(SubEntry entry) {
        if (closed.get()) {
            return () -> {};
        }
        synchronized (lock) {
            if (closed.get()) {
                return () -> {};
            }
            if (!installed) {
                hookGen++;
            }
            subscribers.add(entry);
        }
        syncHook();

        final List<RetainedEvent> toReplay = new ArrayList<>();
        synchronized (lock) {
            if (!closed.get() && subscribers.contains(entry)) {
                long maxSeq = entry.maxDeliveredSeq;
                for (RetainedEvent ev : retainedEvents.values()) {
                    if (ev.serviceId == entry.serviceId && ev.seq > entry.maxDeliveredSeq) {
                        toReplay.add(ev);
                        if (ev.seq > maxSeq) maxSeq = ev.seq;
                    }
                }
                entry.maxDeliveredSeq = maxSeq;
            }
        }
        for (RetainedEvent ev : toReplay) {
            try {
                if (entry.bufListener != null) {
                    entry.bufListener.onEvent(ev.eventId, ev.flags, ByteBuffer.wrap(ev.payload).asReadOnlyBuffer());
                } else {
                    entry.bytesListener.onEvent(ev.eventId, ev.flags, ev.payload);
                }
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
        final boolean isRetained = (flags & NvAbi.DIRECT_EVENT_FLAG_RETAINED) != 0;
        long seq = 0L;
        if (isRetained) {
            synchronized (lock) {
                seq = ++retainedSeq;
                final long key = (Integer.toUnsignedLong(serviceId) << 32) | Integer.toUnsignedLong(eventId);
                retainedEvents.put(key, new RetainedEvent(seq, serviceId, eventId, flags, safePayload));
                for (SubEntry entry : subscribers) {
                    if (entry.serviceId == serviceId && seq > entry.maxDeliveredSeq) {
                        entry.maxDeliveredSeq = seq;
                    }
                }
            }
        }
        ByteBuffer wrapped = null;
        for (SubEntry entry : subscribers) {
            if (entry.serviceId == serviceId) {
                try {
                    if (entry.bufListener != null) {
                        if (wrapped == null) wrapped = ByteBuffer.wrap(safePayload).asReadOnlyBuffer();
                        entry.bufListener.onEvent(eventId, flags, wrapped.duplicate());
                    } else {
                        entry.bytesListener.onEvent(eventId, flags, safePayload);
                    }
                } catch (Throwable ignored) {
                    // One failing listener must not starve sibling subscribers.
                }
            }
        }
    }

    /** Zero-copy dispatch from a borrowed direct {@link ByteBuffer} view (copies only if retained or a {@code byte[]} listener is attached). */
    void dispatchBuffer(int serviceId, int eventId, int flags, ByteBuffer payload) {
        final ByteBuffer view = payload != null ? payload : EMPTY_BUF;
        final boolean isRetained = (flags & NvAbi.DIRECT_EVENT_FLAG_RETAINED) != 0;
        byte[] lazyCopy = null;
        if (isRetained) {
            lazyCopy = WireCodec.copyRemaining(view);
            synchronized (lock) {
                final long seq = ++retainedSeq;
                final long key = (Integer.toUnsignedLong(serviceId) << 32) | Integer.toUnsignedLong(eventId);
                retainedEvents.put(key, new RetainedEvent(seq, serviceId, eventId, flags, lazyCopy));
                for (SubEntry entry : subscribers) {
                    if (entry.serviceId == serviceId && seq > entry.maxDeliveredSeq) {
                        entry.maxDeliveredSeq = seq;
                    }
                }
            }
        }
        for (SubEntry entry : subscribers) {
            if (entry.serviceId == serviceId) {
                try {
                    if (entry.bufListener != null) {
                        entry.bufListener.onEvent(eventId, flags, view.duplicate());
                    } else {
                        if (lazyCopy == null) lazyCopy = WireCodec.copyRemaining(view);
                        entry.bytesListener.onEvent(eventId, flags, lazyCopy);
                    }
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
                while (syncInProgress) {
                    if (syncThread == me) {
                        return;
                    }
                    try {
                        lock.wait();
                    } catch (InterruptedException e) {
                        Thread.currentThread().interrupt();
                        return;
                    }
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
