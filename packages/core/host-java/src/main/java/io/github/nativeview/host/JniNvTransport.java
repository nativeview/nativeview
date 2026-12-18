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
import java.util.concurrent.atomic.AtomicLong;

/**
 * {@link NvTransport} backed by {@link NativeRuntime}'s shared JNI layer (Android + JVM 11+).
 *
 * <p>Uses a monotonic {@code ownerTag} so {@link #close()} bulk-cancels all in-flight async calls
 * belonging to this transport without touching sibling callers on the same surface.
 */
public final class JniNvTransport implements NvTransport, AutoCloseable {
    private static final AtomicLong NEXT_OWNER_TAG = new AtomicLong(1L);
    private static final byte[] EMPTY = new byte[0];
    private static final CancelHandle NOOP_CANCEL = () -> {};

    private final long runtimeHandle;
    private final long ownerTag;
    private final Object eventHookLock = new Object();
    private final List<SubEntry> subscribers = new CopyOnWriteArrayList<>();
    private final Map<Long, RetainedEvent> retainedEvents = new ConcurrentHashMap<>();
    private boolean eventCallbackInstalled = false;
    private boolean hookSyncInProgress = false;
    private Thread hookSyncThread = null;
    private long hookGen = 0L;
    private final AtomicBoolean closed = new AtomicBoolean(false);

    private static final class SubEntry {
        final int serviceId;
        final EventListener listener;

        SubEntry(int serviceId, EventListener listener) {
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

    public JniNvTransport(long runtimeHandle) {
        this(runtimeHandle, allocOwnerTag());
    }

    public JniNvTransport(long runtimeHandle, long ownerTag) {
        this.runtimeHandle = runtimeHandle;
        this.ownerTag = ownerTag;
    }

    private static long allocOwnerTag() {
        long tag = NEXT_OWNER_TAG.getAndIncrement();
        return tag == 0L ? NEXT_OWNER_TAG.getAndIncrement() : tag;
    }

    public long ownerTag() {
        return ownerTag;
    }

    @Override
    public byte[] invokeSync(int serviceId, int methodId, byte[] request) {
        if (closed.get()) {
            throw new WireCodec.DirectException(WireCodec.ModStatus.CANCELLED.code, "transport closed");
        }
        final byte[][] outReply = new byte[1][];
        final int rc = NativeRuntime.invokeHostService(
                runtimeHandle, ownerTag, serviceId, methodId, request == null ? EMPTY : request, outReply);
        if (rc == HybridRuntime.HostStatus.OK.code) {
            return outReply[0] != null ? outReply[0] : EMPTY;
        }
        throw new WireCodec.DirectException(
                rc < 0 ? rc : WireCodec.ModStatus.INTERNAL_ERROR.code,
                "invokeHostService failed: status=" + rc);
    }

    /**
     * Zero-copy direct-buffer synchronous invocation path (avoids {@code byte[]} copies on hot
     * calls). Writes reply byte count into {@code outLen[0]} and returns the raw {@code NvHostStatus}.
     */
    public int invokeSyncDirect(
            int serviceId,
            int methodId,
            ByteBuffer request,
            int reqLen,
            ByteBuffer outBuf,
            int outCap,
            int[] outLen) {
        if (closed.get()) {
            return HybridRuntime.HostStatus.CANCELLED.code;
        }
        return NativeRuntime.invokeHostServiceDirect(
                runtimeHandle, ownerTag, serviceId, methodId, request, reqLen, outBuf, outCap, outLen);
    }

    @Override
    public CancelHandle invokeAsync(int serviceId, int methodId, byte[] request, Completion onComplete) {
        Objects.requireNonNull(onComplete, "onComplete");
        if (closed.get()) {
            onComplete.onComplete(HybridRuntime.HostStatus.CANCELLED.code, EMPTY);
            return NOOP_CANCEL;
        }
        final byte[][] outReply = new byte[1][];
        final long[] outReqId = new long[1];
        final int rc = NativeRuntime.invokeHostServiceAsync(
                runtimeHandle,
                ownerTag,
                serviceId,
                methodId,
                request == null ? EMPTY : request,
                outReply,
                outReqId,
                (reqId, status, payload) -> onComplete.onComplete(status, payload != null ? payload : EMPTY));
        if (rc == HybridRuntime.HostStatus.PENDING.code) {
            final long reqId = outReqId[0];
            return () -> {
                if (reqId != 0L) {
                    NativeRuntime.cancelHostRequest(runtimeHandle, ownerTag, reqId);
                }
            };
        }
        if (rc == HybridRuntime.HostStatus.OK.code) {
            onComplete.onComplete(rc, outReply[0] != null ? outReply[0] : EMPTY);
        } else {
            onComplete.onComplete(rc < 0 ? rc : HybridRuntime.HostStatus.INTERNAL_ERROR.code, EMPTY);
        }
        return NOOP_CANCEL;
    }

    @Override
    public EventSubscription subscribeEvents(int serviceId, EventListener listener) {
        Objects.requireNonNull(listener, "listener");
        if (closed.get()) {
            return () -> {};
        }
        final SubEntry entry = new SubEntry(serviceId, listener);
        final List<RetainedEvent> toReplay = new ArrayList<>();
        synchronized (eventHookLock) {
            if (closed.get()) {
                return () -> {};
            }
            if (eventCallbackInstalled) {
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
        syncEventHook();
        for (RetainedEvent ev : toReplay) {
            try {
                listener.onEvent(ev.eventId, ev.flags, ev.payload);
            } catch (Throwable ignored) {
                // Keep event replay isolated per listener.
            }
        }
        return () -> {
            synchronized (eventHookLock) {
                subscribers.remove(entry);
                if (subscribers.isEmpty()) {
                    retainedEvents.clear();
                    hookGen++;
                }
            }
            syncEventHook();
        };
    }

    private void syncEventHook() {
        final Thread me = Thread.currentThread();
        while (true) {
            final boolean want;
            final long targetGen;
            synchronized (eventHookLock) {
                if (hookSyncInProgress) {
                    return;
                }
                want = !closed.get() && !subscribers.isEmpty();
                if (want == eventCallbackInstalled) {
                    return;
                }
                hookSyncInProgress = true;
                hookSyncThread = me;
                targetGen = hookGen;
            }
            try {
                NativeRuntime.setHostEventCallback(runtimeHandle, want ? this::dispatchEvent : null);
            } finally {
                synchronized (eventHookLock) {
                    eventCallbackInstalled = want;
                    hookSyncInProgress = false;
                    hookSyncThread = null;
                    eventHookLock.notifyAll();
                }
            }
            synchronized (eventHookLock) {
                final boolean nowWant = !closed.get() && !subscribers.isEmpty();
                if (nowWant == eventCallbackInstalled && hookGen == targetGen) {
                    return;
                }
            }
        }
    }

    private void dispatchEvent(int serviceId, int eventId, int flags, byte[] payload) {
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

    @Override
    public void close() {
        if (!closed.compareAndSet(false, true)) {
            return;
        }
        final Thread me = Thread.currentThread();
        synchronized (eventHookLock) {
            subscribers.clear();
            retainedEvents.clear();
            hookGen++;
            while (hookSyncInProgress && hookSyncThread != me) {
                try {
                    eventHookLock.wait();
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                    break;
                }
            }
        }
        syncEventHook();
        if (ownerTag != 0L) {
            NativeRuntime.cancelHostRequest(runtimeHandle, ownerTag, 0L);
        }
    }
}
