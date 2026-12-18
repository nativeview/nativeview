package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;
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
    private final HostEventHub eventHub;
    private final AtomicBoolean closed = new AtomicBoolean(false);
    private final ConcurrentHashMap<Integer, Long> verifiedSchemas = new ConcurrentHashMap<>();

    public JniNvTransport(long runtimeHandle) {
        this(runtimeHandle, allocOwnerTag());
    }

    public JniNvTransport(long runtimeHandle, long ownerTag) {
        this.runtimeHandle = runtimeHandle;
        this.ownerTag = ownerTag;
        this.eventHub = new HostEventHub(installed ->
                NativeRuntime.setHostEventCallback(runtimeHandle, installed ? this::dispatchEvent : null));
    }

    private static long allocOwnerTag() {
        long tag = NEXT_OWNER_TAG.getAndIncrement();
        return tag == 0L ? NEXT_OWNER_TAG.getAndIncrement() : tag;
    }

    public long ownerTag() {
        return ownerTag;
    }

    private static int mapHostError(int rc) {
        if (rc == HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code || rc >= 0) {
            return WireCodec.ModStatus.INTERNAL_ERROR.code;
        }
        return rc;
    }

    private static byte[] encodeVerifySchemaRequest(long schemaHash, String serviceName) {
        final byte[] nameBytes = serviceName != null ? serviceName.getBytes(StandardCharsets.UTF_8) : EMPTY;
        final byte[] req = new byte[8 + nameBytes.length];
        for (int i = 0; i < 8; i++) {
            req[i] = (byte) ((schemaHash >>> (i * 8)) & 0xFFL);
        }
        System.arraycopy(nameBytes, 0, req, 8, nameBytes.length);
        return req;
    }

    private static DirectException hostError(int rc, byte[] diagBytes, String fallbackPrefix) {
        if (rc == HybridRuntime.HostStatus.SCHEMA_MISMATCH.code && diagBytes != null && diagBytes.length > 0) {
            return new DirectException(
                    WireCodec.ModStatus.SCHEMA_MISMATCH.code,
                    new String(diagBytes, StandardCharsets.UTF_8));
        }
        return new DirectException(mapHostError(rc), fallbackPrefix + rc);
    }

    @Override
    public void verifySchema(int serviceId, long schemaHash, String serviceName) {
        if (closed.get()) return;
        final Long cached = verifiedSchemas.get(serviceId);
        if (cached != null && cached.longValue() == schemaHash) return;
        final byte[][] outReply = new byte[1][];
        final int rc = NativeRuntime.invokeHostService(
                runtimeHandle,
                ownerTag,
                serviceId,
                NvAbi.HOST_METHOD_VERIFY_SCHEMA,
                encodeVerifySchemaRequest(schemaHash, serviceName),
                outReply);
        if (rc == HybridRuntime.HostStatus.SCHEMA_MISMATCH.code) {
            throw hostError(rc, outReply[0], "service schema mismatch: status=");
        }
        if (rc == HybridRuntime.HostStatus.OK.code) {
            verifiedSchemas.put(serviceId, schemaHash);
        }
    }

    @Override
    public byte[] invokeSync(int serviceId, int methodId, byte[] request) {
        if (closed.get()) {
            throw new DirectException(WireCodec.ModStatus.CANCELLED.code, "transport closed");
        }
        final byte[][] outReply = new byte[1][];
        final int rc = NativeRuntime.invokeHostService(
                runtimeHandle, ownerTag, serviceId, methodId, request == null ? EMPTY : request, outReply);
        if (rc == HybridRuntime.HostStatus.OK.code) {
            return outReply[0] != null ? outReply[0] : EMPTY;
        }
        throw hostError(rc, outReply[0], "invokeHostService failed: status=");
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
                (reqId, status, payload) -> onComplete.onComplete(
                        status == HybridRuntime.HostStatus.OK.code ? status : mapHostError(status),
                        payload != null ? payload : EMPTY));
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
            onComplete.onComplete(mapHostError(rc), EMPTY);
        }
        return NOOP_CANCEL;
    }

    @Override
    public EventSubscription subscribeEvents(int serviceId, EventListener listener) {
        return eventHub.subscribe(serviceId, listener);
    }

    private void dispatchEvent(int serviceId, int eventId, int flags, byte[] payload) {
        eventHub.dispatch(serviceId, eventId, flags, payload);
    }

    @Override
    public void close() {
        if (!closed.compareAndSet(false, true)) {
            return;
        }
        eventHub.close();
        if (ownerTag != 0L) {
            NativeRuntime.cancelHostRequest(runtimeHandle, ownerTag, 0L);
        }
    }
}
