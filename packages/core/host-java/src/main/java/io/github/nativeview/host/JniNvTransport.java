package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicLong;

/**
 * {@link NvTransport} backed by {@link NativeRuntime}'s shared JNI layer (Android + JVM 11+).
 *
 * <p>Uses thread-local 4 KiB direct {@link ByteBuffer} scratch (with re-entrancy guard) and
 * {@code NewDirectByteBuffer} async/event views so hot calls avoid {@code byte[]} copies and
 * {@code byte[1][]} wrappers. Uses a monotonic {@code ownerTag} so {@link #close()} bulk-cancels
 * all in-flight async calls belonging to this transport without touching sibling callers.
 */
public final class JniNvTransport implements NvTransport, AutoCloseable {
    private static final int SCRATCH_CAP = 4096;
    private static final int MAX_BUFFER_RETRIES = 3;
    private static final AtomicLong NEXT_OWNER_TAG = new AtomicLong(1L);
    private static final byte[] EMPTY = WireCodec.EMPTY_BYTES;
    private static final ByteBuffer EMPTY_BUF = ByteBuffer.wrap(EMPTY).asReadOnlyBuffer();
    private static final CancelHandle NOOP_CANCEL = () -> {};

    private static final class ThreadScratch {
        final ByteBuffer reqBuf = ByteBuffer.allocateDirect(SCRATCH_CAP).order(ByteOrder.LITTLE_ENDIAN);
        final ByteBuffer outBuf = ByteBuffer.allocateDirect(SCRATCH_CAP).order(ByteOrder.LITTLE_ENDIAN);
        final int[] outLen = new int[1];
        final long[] outReqId = new long[1];
        boolean inUse = false;
    }

    private final long runtimeHandle;
    private final long ownerTag;
    private final HostEventHub eventHub;
    private final ThreadLocal<ThreadScratch> tls = ThreadLocal.withInitial(ThreadScratch::new);
    private final AtomicBoolean closed = new AtomicBoolean(false);
    private final ConcurrentHashMap<Integer, Long> verifiedSchemas = new ConcurrentHashMap<>();

    public JniNvTransport(long runtimeHandle) {
        this(runtimeHandle, allocOwnerTag());
    }

    public JniNvTransport(long runtimeHandle, long ownerTag) {
        this.runtimeHandle = runtimeHandle;
        this.ownerTag = ownerTag;
        this.eventHub = new HostEventHub(installed ->
                NativeRuntime.setHostDirectEventCallback(runtimeHandle, installed ? this::dispatchEventBuffer : null));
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

    private static DirectException hostError(int rc, ByteBuffer diagBuf, String fallbackPrefix) {
        if (rc == HybridRuntime.HostStatus.SCHEMA_MISMATCH.code && diagBuf != null && diagBuf.hasRemaining()) {
            return new DirectException(
                    WireCodec.ModStatus.SCHEMA_MISMATCH.code,
                    new String(WireCodec.copyRemaining(diagBuf), StandardCharsets.UTF_8));
        }
        return new DirectException(mapHostError(rc), fallbackPrefix + rc);
    }

    private static ByteBuffer slicePrefix(ByteBuffer buf, int len) {
        if (len <= 0) return EMPTY_BUF;
        final ByteBuffer dup = buf.duplicate();
        ((Buffer) dup).position(0);
        ((Buffer) dup).limit(len);
        return dup;
    }

    @Override
    public void verifySchema(int serviceId, long schemaHash, String serviceName) {
        if (closed.get()) return;
        final Long cached = verifiedSchemas.get(serviceId);
        if (cached != null && cached.longValue() == schemaHash) return;
        final byte[] req = encodeVerifySchemaRequest(schemaHash, serviceName);
        final byte[][] outReply = new byte[1][];
        final int rc = NativeRuntime.invokeHostService(
                runtimeHandle, ownerTag, serviceId, NvAbi.HOST_METHOD_VERIFY_SCHEMA, req, outReply);
        if (rc == HybridRuntime.HostStatus.SCHEMA_MISMATCH.code) {
            final byte[] diag = outReply[0];
            if (diag != null && diag.length > 0) {
                throw new DirectException(
                        WireCodec.ModStatus.SCHEMA_MISMATCH.code,
                        new String(diag, StandardCharsets.UTF_8));
            }
            throw new DirectException(WireCodec.ModStatus.SCHEMA_MISMATCH.code, "service schema mismatch: status=" + rc);
        }
        if (rc == HybridRuntime.HostStatus.OK.code) {
            verifiedSchemas.put(serviceId, schemaHash);
        }
    }

    private <T> T retryBufferTooSmallDecoded(
            int serviceId,
            int methodId,
            ByteBuffer reqBuf,
            int reqLen,
            int initialNeed,
            int[] outLen,
            BufferDecoder<T> decoder) {
        int need = initialNeed;
        for (int attempt = 0; attempt < MAX_BUFFER_RETRIES; attempt++) {
            if (need <= 0) {
                throw new DirectException(WireCodec.ModStatus.INTERNAL_ERROR.code, "invalid reply size: " + need);
            }
            final ByteBuffer bigOut = ByteBuffer.allocateDirect(need).order(ByteOrder.LITTLE_ENDIAN);
            final int rc = NativeRuntime.invokeHostServiceDirect(
                    runtimeHandle, ownerTag, serviceId, methodId, reqBuf, reqLen, bigOut, need, outLen);
            if (rc == HybridRuntime.HostStatus.OK.code) {
                return decoder.decode(slicePrefix(bigOut, outLen[0]));
            }
            if (rc != HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code) {
                throw hostError(rc, slicePrefix(bigOut, outLen[0]), "invokeHostServiceDirect retry failed: status=");
            }
            need = outLen[0];
        }
        throw new DirectException(
                WireCodec.ModStatus.INTERNAL_ERROR.code, "invokeHostServiceDirect exceeded buffer resize retries");
    }

    @Override
    public byte[] invokeSync(int serviceId, int methodId, byte[] request) {
        return invokeSyncDecoded(serviceId, methodId, request, WireCodec::copyRemaining);
    }

    @Override
    public <T> T invokeSyncDecoded(
            int serviceId, int methodId, byte[] request, BufferDecoder<T> decoder) {
        if (closed.get()) {
            throw new DirectException(WireCodec.ModStatus.CANCELLED.code, "transport closed");
        }
        final byte[] req = request == null ? EMPTY : request;
        final ThreadScratch sc = tls.get();
        final boolean reentrant = sc.inUse;
        if (!reentrant) sc.inUse = true;
        final ByteBuffer reqBuf;
        final ByteBuffer outBuf;
        final int[] outLen;
        if (!reentrant && req.length <= SCRATCH_CAP) {
            reqBuf = req.length == 0 ? null : sc.reqBuf;
            if (req.length > 0) {
                ((Buffer) sc.reqBuf).clear();
                sc.reqBuf.put(req, 0, req.length);
            }
            outBuf = sc.outBuf;
            outLen = sc.outLen;
        } else {
            reqBuf = req.length == 0 ? null : HybridRuntime.directBuffer(req);
            outBuf = reentrant ? ByteBuffer.allocateDirect(SCRATCH_CAP).order(ByteOrder.LITTLE_ENDIAN) : sc.outBuf;
            outLen = reentrant ? new int[1] : sc.outLen;
        }
        try {
            final int rc = NativeRuntime.invokeHostServiceDirect(
                    runtimeHandle, ownerTag, serviceId, methodId, reqBuf, req.length, outBuf, SCRATCH_CAP, outLen);
            if (rc == HybridRuntime.HostStatus.OK.code) {
                return decoder.decode(slicePrefix(outBuf, outLen[0]));
            }
            if (rc == HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code) {
                return retryBufferTooSmallDecoded(serviceId, methodId, reqBuf, req.length, outLen[0], outLen, decoder);
            }
            throw hostError(rc, slicePrefix(outBuf, outLen[0]), "invokeHostServiceDirect failed: status=");
        } finally {
            if (!reentrant) sc.inUse = false;
        }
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
        return invokeAsyncDecoded(serviceId, methodId, request, WireCodec::copyRemaining, (status, val, err) -> {
            if (err != null) {
                onComplete.onComplete(WireCodec.ModStatus.CODEC.code, EMPTY);
            } else {
                onComplete.onComplete(status, val != null ? val : EMPTY);
            }
        });
    }

    @Override
    public <T> CancelHandle invokeAsyncDecoded(
            int serviceId,
            int methodId,
            byte[] request,
            BufferDecoder<T> decoder,
            DecodedCompletion<T> onComplete) {
        Objects.requireNonNull(decoder, "decoder");
        Objects.requireNonNull(onComplete, "onComplete");
        if (closed.get()) {
            onComplete.onComplete(HybridRuntime.HostStatus.CANCELLED.code, null, null);
            return NOOP_CANCEL;
        }
        final byte[] req = request == null ? EMPTY : request;
        final ThreadScratch sc = tls.get();
        final boolean reentrant = sc.inUse;
        if (!reentrant) sc.inUse = true;
        final ByteBuffer reqBuf;
        final ByteBuffer outBuf;
        final int[] outLen;
        final long[] outReqId;
        if (!reentrant && req.length <= SCRATCH_CAP) {
            reqBuf = req.length == 0 ? null : sc.reqBuf;
            if (req.length > 0) {
                ((Buffer) sc.reqBuf).clear();
                sc.reqBuf.put(req, 0, req.length);
            }
            outBuf = sc.outBuf;
            outLen = sc.outLen;
            outReqId = sc.outReqId;
        } else {
            reqBuf = req.length == 0 ? null : HybridRuntime.directBuffer(req);
            outBuf = reentrant ? ByteBuffer.allocateDirect(SCRATCH_CAP).order(ByteOrder.LITTLE_ENDIAN) : sc.outBuf;
            outLen = reentrant ? new int[1] : sc.outLen;
            outReqId = reentrant ? new long[1] : sc.outReqId;
        }
        try {
            final int rc = NativeRuntime.invokeHostServiceAsyncDirect(
                    runtimeHandle,
                    ownerTag,
                    serviceId,
                    methodId,
                    reqBuf,
                    req.length,
                    outBuf,
                    SCRATCH_CAP,
                    outLen,
                    outReqId,
                    (reqId, status, payloadBuf) -> {
                        if (status == HybridRuntime.HostStatus.OK.code) {
                            try {
                                final T decoded = decoder.decode(payloadBuf != null ? payloadBuf : EMPTY_BUF);
                                onComplete.onComplete(HybridRuntime.HostStatus.OK.code, decoded, null);
                            } catch (Throwable t) {
                                onComplete.onComplete(HybridRuntime.HostStatus.OK.code, null, t);
                            }
                        } else {
                            onComplete.onComplete(mapHostError(status), null, null);
                        }
                    });
            if (rc == HybridRuntime.HostStatus.PENDING.code) {
                final long reqId = outReqId[0];
                return () -> {
                    if (reqId != 0L && !closed.get()) {
                        NativeRuntime.cancelHostRequest(runtimeHandle, ownerTag, reqId);
                    }
                };
            }
            if (rc == HybridRuntime.HostStatus.OK.code) {
                try {
                    final T decoded = decoder.decode(slicePrefix(outBuf, outLen[0]));
                    onComplete.onComplete(HybridRuntime.HostStatus.OK.code, decoded, null);
                } catch (Throwable t) {
                    onComplete.onComplete(HybridRuntime.HostStatus.OK.code, null, t);
                }
            } else if (rc == HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code) {
                try {
                    final T decoded = retryBufferTooSmallDecoded(
                            serviceId, methodId, reqBuf, req.length, outLen[0], outLen, decoder);
                    onComplete.onComplete(HybridRuntime.HostStatus.OK.code, decoded, null);
                } catch (DirectException e) {
                    onComplete.onComplete(e.statusCode(), null, null);
                } catch (Throwable t) {
                    onComplete.onComplete(HybridRuntime.HostStatus.OK.code, null, t);
                }
            } else {
                onComplete.onComplete(mapHostError(rc), null, null);
            }
            return NOOP_CANCEL;
        } finally {
            if (!reentrant) sc.inUse = false;
        }
    }

    @Override
    public EventSubscription subscribeEvents(int serviceId, EventListener listener) {
        return eventHub.subscribe(serviceId, listener);
    }

    @Override
    public EventSubscription subscribeEventsDecoded(int serviceId, BufferEventListener listener) {
        return eventHub.subscribeBuffer(serviceId, listener);
    }

    private void dispatchEventBuffer(int serviceId, int eventId, int flags, ByteBuffer payload) {
        eventHub.dispatchBuffer(serviceId, eventId, flags, payload);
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
