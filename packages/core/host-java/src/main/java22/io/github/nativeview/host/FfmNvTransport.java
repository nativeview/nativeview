package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemoryLayout;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.StructLayout;
import java.lang.foreign.SymbolLookup;
import java.lang.foreign.ValueLayout;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicLong;

/**
 * Desktop JVM 22+ {@link NvTransport} backed directly by {@code java.lang.foreign} (FFM) calling
 * {@code libnv_runtime}'s {@code nv_runtime_invoke_host_service},
 * {@code nv_runtime_cancel_host_request}, and {@code nv_runtime_set_host_event_callback} exports
 * with zero C JNI glue.
 *
 * <p>Uses standard FFM downcalls (not {@code Linker.Option.critical}) so backends and cancel
 * handlers that invoke JVM upcalls remain safe while retaining HotSpot C2's 2.8x-3.7x speedup
 * over JNI {@code byte[]} marshaling. Keep {@link JniNvTransport} for Android (ART) and JVM 11-21.
 */
public final class FfmNvTransport implements NvTransport, AutoCloseable {
    private static final int SCRATCH_CAP = 4096;
    private static final int MAX_BUFFER_RETRIES = 3;
    private static final byte[] EMPTY = WireCodec.EMPTY_BYTES;
    private static final ByteBuffer EMPTY_BUF = ByteBuffer.wrap(EMPTY).asReadOnlyBuffer();
    private static final CancelHandle NOOP_CANCEL = () -> {};
    private static final AtomicLong NEXT_OWNER_TAG = new AtomicLong(1L);

    @FunctionalInterface
    private interface BufferCompletion {
        void onComplete(int status, ByteBuffer payload);
    }

    private static final Linker LINKER = Linker.nativeLinker();
    private static final ValueLayout SIZE_T = (ValueLayout) LINKER.canonicalLayouts().get("size_t");
    private static final boolean IS_64_BIT = ValueLayout.ADDRESS.byteSize() == 8L;
    private static final long SLICE_LEN_OFFSET = ValueLayout.ADDRESS.byteSize();

    private static final long OWNED_RELEASE_OFFSET = ValueLayout.ADDRESS.byteSize() * 2L;

    private static final StructLayout NV_BUFFER_SLICE = MemoryLayout.structLayout(
            ValueLayout.ADDRESS.withName("ptr"),
            SIZE_T.withName("len")
    );

    private static final StructLayout NV_OWNED_BUF = MemoryLayout.structLayout(
            ValueLayout.ADDRESS.withName("ptr"),
            SIZE_T.withName("len"),
            ValueLayout.ADDRESS.withName("release"),
            ValueLayout.ADDRESS.withName("release_ctx")
    );

    private static final FunctionDescriptor DESC_INVOKE = FunctionDescriptor.of(
            ValueLayout.JAVA_INT,
            ValueLayout.ADDRESS,   // handle
            ValueLayout.JAVA_LONG, // owner_tag
            ValueLayout.JAVA_INT,  // service_id
            ValueLayout.JAVA_INT,  // method_id
            NV_BUFFER_SLICE,       // request (by value)
            ValueLayout.ADDRESS,   // out_buf
            SIZE_T,                // out_cap
            ValueLayout.ADDRESS,   // out_len
            ValueLayout.ADDRESS,   // out_request_id
            ValueLayout.ADDRESS,   // on_complete
            ValueLayout.ADDRESS    // complete_ctx
    );

    private static final FunctionDescriptor DESC_CANCEL = FunctionDescriptor.of(
            ValueLayout.JAVA_INT,
            ValueLayout.ADDRESS,   // handle
            ValueLayout.JAVA_LONG, // owner_tag
            ValueLayout.JAVA_LONG  // request_id
    );

    private static final FunctionDescriptor DESC_SET_EVENT_CB = FunctionDescriptor.of(
            ValueLayout.JAVA_INT,
            ValueLayout.ADDRESS, // handle
            ValueLayout.ADDRESS, // cb
            ValueLayout.ADDRESS  // ctx
    );

    private static final FunctionDescriptor DESC_RELEASE_BUF = FunctionDescriptor.ofVoid(
            NV_OWNED_BUF // buf
    );

    private static final FunctionDescriptor DESC_ON_COMPLETE = FunctionDescriptor.ofVoid(
            ValueLayout.ADDRESS,   // ctx
            ValueLayout.JAVA_LONG, // request_id
            ValueLayout.JAVA_INT,  // status
            NV_OWNED_BUF           // payload
    );

    private static final FunctionDescriptor DESC_ON_EVENT = FunctionDescriptor.ofVoid(
            ValueLayout.ADDRESS,  // ctx
            ValueLayout.JAVA_INT, // service_id
            ValueLayout.JAVA_INT, // event_id
            ValueLayout.JAVA_INT, // flags
            NV_OWNED_BUF          // payload
    );

    private static final MethodHandle ON_COMPLETE_TARGET;
    private static final MethodHandle ON_EVENT_TARGET;

    static {
        try {
            final MethodHandles.Lookup lookup = MethodHandles.lookup();
            ON_COMPLETE_TARGET = lookup.findVirtual(
                    FfmNvTransport.class,
                    "onNativeComplete",
                    MethodType.methodType(
                            void.class, MemorySegment.class, long.class, int.class, MemorySegment.class));
            ON_EVENT_TARGET = lookup.findVirtual(
                    FfmNvTransport.class,
                    "onNativeEvent",
                    MethodType.methodType(
                            void.class, MemorySegment.class, int.class, int.class, int.class, MemorySegment.class));
        } catch (ReflectiveOperationException e) {
            throw new ExceptionInInitializerError(e);
        }
    }

    private static final class ThreadScratch {
        final Arena arena = Arena.ofAuto();
        final MemorySegment reqSlice = arena.allocate(NV_BUFFER_SLICE);
        final MemorySegment reqBuf = arena.allocate(SCRATCH_CAP);
        final MemorySegment outBuf = arena.allocate(SCRATCH_CAP);
        final MemorySegment outLen = arena.allocate(SIZE_T);
        final MemorySegment outReqId = arena.allocate(ValueLayout.JAVA_LONG);
        boolean inUse = false;
    }

    /** Resolved FFM downcall handles for one loaded {@code libnv_runtime} / {@code libnv_android_shell}. */
    public static final class RuntimeBindings {
        final MethodHandle invokeHostService;
        final MethodHandle cancelHostRequest;
        final MethodHandle setHostEventCallback;
        final MethodHandle releaseBuf;

        @SuppressWarnings("restricted")
        private RuntimeBindings(SymbolLookup lookup) {
            Objects.requireNonNull(lookup, "lookup");
            this.invokeHostService = LINKER.downcallHandle(
                    requireSymbol(lookup, "nv_runtime_invoke_host_service"), DESC_INVOKE);
            this.cancelHostRequest = LINKER.downcallHandle(
                    requireSymbol(lookup, "nv_runtime_cancel_host_request"), DESC_CANCEL);
            this.setHostEventCallback = LINKER.downcallHandle(
                    requireSymbol(lookup, "nv_runtime_set_host_event_callback"), DESC_SET_EVENT_CB);
            this.releaseBuf = LINKER.downcallHandle(
                    requireSymbol(lookup, "nv_runtime_release_buf"), DESC_RELEASE_BUF);
        }

        /** Binds symbols from libraries already loaded via {@link System#load}/{@link System#loadLibrary}. */
        public static RuntimeBindings fromLoaderLookup() {
            return new RuntimeBindings(SymbolLookup.loaderLookup());
        }

        /** Loads {@code libraryPath} into an auto-managed arena and binds the runtime exports. */
        @SuppressWarnings("restricted")
        public static RuntimeBindings fromLibrary(Path libraryPath) {
            Objects.requireNonNull(libraryPath, "libraryPath");
            return new RuntimeBindings(SymbolLookup.libraryLookup(libraryPath, Arena.ofAuto()));
        }

        /** Binds symbols from a caller-provided {@link SymbolLookup}. */
        public static RuntimeBindings fromLookup(SymbolLookup lookup) {
            return new RuntimeBindings(lookup);
        }

        private static MemorySegment requireSymbol(SymbolLookup lookup, String name) {
            return lookup.find(name)
                    .orElseThrow(() -> new UnsatisfiedLinkError("missing native symbol: " + name));
        }
    }

    private final RuntimeBindings bindings;
    private final MemorySegment rawRuntimeHandle;
    private final long ownerTag;
    private final ThreadLocal<ThreadScratch> tls = ThreadLocal.withInitial(ThreadScratch::new);
    private final ConcurrentHashMap<Long, BufferCompletion> pending = new ConcurrentHashMap<>();
    private final ConcurrentHashMap<Integer, Long> verifiedSchemas = new ConcurrentHashMap<>();
    private final AtomicLong nextCtxId = new AtomicLong(1L);
    private final HostEventHub eventHub;
    private final AtomicBoolean closed = new AtomicBoolean(false);
    // Auto-managed upcall arena prevents teardown crashes if a background completion races close().
    private final Arena upcallArena = Arena.ofAuto();
    private final MemorySegment completeStub;
    private final MemorySegment eventStub;

    /** Creates a transport targeting an already-loaded {@code libnv_runtime} / {@code libnv_android_shell}. */
    public FfmNvTransport(long rawRuntimeHandle) {
        this(RuntimeBindings.fromLoaderLookup(), rawRuntimeHandle, allocOwnerTag());
    }

    /** Creates a transport with explicit {@link RuntimeBindings} and a monotonic {@code ownerTag}. */
    public FfmNvTransport(RuntimeBindings bindings, long rawRuntimeHandle) {
        this(bindings, rawRuntimeHandle, allocOwnerTag());
    }

    /** Creates a transport with explicit {@link RuntimeBindings}, raw {@code NvRuntimeHandle}, and {@code ownerTag}. */
    @SuppressWarnings("restricted")
    public FfmNvTransport(RuntimeBindings bindings, long rawRuntimeHandle, long ownerTag) {
        this.bindings = Objects.requireNonNull(bindings, "bindings");
        if (rawRuntimeHandle == 0L) {
            throw new IllegalArgumentException("rawRuntimeHandle must be non-zero");
        }
        this.rawRuntimeHandle = MemorySegment.ofAddress(rawRuntimeHandle);
        this.ownerTag = ownerTag;
        this.completeStub = LINKER.upcallStub(ON_COMPLETE_TARGET.bindTo(this), DESC_ON_COMPLETE, upcallArena);
        this.eventStub = LINKER.upcallStub(ON_EVENT_TARGET.bindTo(this), DESC_ON_EVENT, upcallArena);
        this.eventHub = new HostEventHub(installed ->
                callSetEventCallback(installed ? eventStub : MemorySegment.NULL, MemorySegment.NULL));
    }

    private static long allocOwnerTag() {
        long tag = NEXT_OWNER_TAG.getAndIncrement();
        return tag == 0L ? NEXT_OWNER_TAG.getAndIncrement() : tag;
    }

    public long ownerTag() {
        return ownerTag;
    }

    @Override
    public void verifySchema(int serviceId, long schemaHash, String serviceName) {
        if (closed.get()) return;
        final Long cached = verifiedSchemas.get(serviceId);
        if (cached != null && cached.longValue() == schemaHash) return;
        final byte[] nameBytes = serviceName != null ? serviceName.getBytes(StandardCharsets.UTF_8) : EMPTY;
        final byte[] req = new byte[8 + nameBytes.length];
        for (int i = 0; i < 8; i++) {
            req[i] = (byte) ((schemaHash >>> (i * 8)) & 0xFFL);
        }
        System.arraycopy(nameBytes, 0, req, 8, nameBytes.length);
        final ThreadScratch sc = tls.get();
        if (!sc.inUse && req.length <= SCRATCH_CAP) {
            sc.inUse = true;
            try {
                writeSlice(sc.reqSlice, sc.reqBuf, req);
                final int rc = callInvoke(
                        serviceId, NvAbi.HOST_METHOD_VERIFY_SCHEMA, sc.reqSlice, sc.outBuf, SCRATCH_CAP, sc.outLen,
                        MemorySegment.NULL, MemorySegment.NULL, MemorySegment.NULL);
                finishVerifySchema(serviceId, schemaHash, rc, sc.outBuf, sc.outLen);
            } finally {
                sc.inUse = false;
            }
            return;
        }
        try (Arena tmp = Arena.ofConfined()) {
            final MemorySegment slice = allocRequestSlice(tmp, req);
            final MemorySegment outBuf = tmp.allocate(SCRATCH_CAP);
            final MemorySegment outLen = tmp.allocate(SIZE_T);
            final int rc = callInvoke(
                    serviceId, NvAbi.HOST_METHOD_VERIFY_SCHEMA, slice, outBuf, SCRATCH_CAP, outLen,
                    MemorySegment.NULL, MemorySegment.NULL, MemorySegment.NULL);
            finishVerifySchema(serviceId, schemaHash, rc, outBuf, outLen);
        }
    }

    private void finishVerifySchema(
            int serviceId, long schemaHash, int rc, MemorySegment outBuf, MemorySegment outLen) {
        if (rc == HybridRuntime.HostStatus.SCHEMA_MISMATCH.code) {
            final long len = getSizeT(outLen);
            final String msg = len > 0L && len <= Integer.MAX_VALUE
                    ? WireCodec.decodeRawStr(segmentAsByteBuffer(outBuf, len))
                    : "service schema mismatch: status=" + rc;
            throw new DirectException(WireCodec.ModStatus.SCHEMA_MISMATCH.code, msg);
        }
        if (rc == HybridRuntime.HostStatus.OK.code) {
            verifiedSchemas.put(serviceId, schemaHash);
        }
    }

    @Override
    public byte[] invokeSync(int serviceId, int methodId, byte[] request) {
        return invokeSyncDecoded(serviceId, methodId, request, WireCodec::copyRemaining);
    }

    @Override
    public <T> T invokeSyncDecoded(
            int serviceId, int methodId, byte[] request, BufferDecoder<T> decoder) {
        Objects.requireNonNull(decoder, "decoder");
        if (closed.get()) {
            throw new DirectException(WireCodec.ModStatus.CANCELLED.code, "transport closed");
        }
        final ThreadScratch sc = tls.get();
        final byte[] req = request == null ? EMPTY : request;
        if (!sc.inUse && req.length <= SCRATCH_CAP) {
            sc.inUse = true;
            try {
                writeSlice(sc.reqSlice, sc.reqBuf, req);
                return invokeSyncWithSlice(serviceId, methodId, sc.reqSlice, sc.outBuf, sc.outLen, decoder);
            } finally {
                sc.inUse = false;
            }
        }
        final boolean reentrant = sc.inUse;
        if (!reentrant) sc.inUse = true;
        try (Arena tmp = Arena.ofConfined()) {
            final MemorySegment slice = allocRequestSlice(tmp, req);
            final MemorySegment outBuf = reentrant ? tmp.allocate(SCRATCH_CAP) : sc.outBuf;
            final MemorySegment outLen = reentrant ? tmp.allocate(SIZE_T) : sc.outLen;
            return invokeSyncWithSlice(serviceId, methodId, slice, outBuf, outLen, decoder);
        } finally {
            if (!reentrant) sc.inUse = false;
        }
    }

    private <T> T invokeSyncWithSlice(
            int serviceId,
            int methodId,
            MemorySegment reqSlice,
            MemorySegment outBuf,
            MemorySegment outLen,
            BufferDecoder<T> decoder) {
        final int rc = callInvoke(
                serviceId, methodId, reqSlice, outBuf, SCRATCH_CAP, outLen,
                MemorySegment.NULL, MemorySegment.NULL, MemorySegment.NULL);
        if (rc == HybridRuntime.HostStatus.OK.code) {
            return decoder.decode(segmentAsByteBuffer(outBuf, getSizeT(outLen)));
        }
        if (rc == HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code) {
            return retryBufferTooSmallDecoded(serviceId, methodId, reqSlice, outLen, decoder);
        }
        if (rc == HybridRuntime.HostStatus.SCHEMA_MISMATCH.code) {
            final long len = getSizeT(outLen);
            final String msg = len > 0L && len <= Integer.MAX_VALUE
                    ? WireCodec.decodeRawStr(segmentAsByteBuffer(outBuf, len))
                    : "invoke_host_service failed: status=" + rc;
            throw new DirectException(WireCodec.ModStatus.SCHEMA_MISMATCH.code, msg);
        }
        throw new DirectException(mapHostError(rc), "invoke_host_service failed: status=" + rc);
    }

    private <T> T retryBufferTooSmallDecoded(
            int serviceId,
            int methodId,
            MemorySegment reqSlice,
            MemorySegment outLen,
            BufferDecoder<T> decoder) {
        int rc = HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code;
        for (int attempt = 0; attempt < MAX_BUFFER_RETRIES; attempt++) {
            final long need = getSizeT(outLen);
            if (need <= 0L || need > Integer.MAX_VALUE) {
                throw new DirectException(
                        WireCodec.ModStatus.INTERNAL_ERROR.code, "invalid reply size: " + need);
            }
            try (Arena tmp = Arena.ofConfined()) {
                final MemorySegment bigOut = tmp.allocate(need);
                rc = callInvoke(
                        serviceId, methodId, reqSlice, bigOut, need, outLen,
                        MemorySegment.NULL, MemorySegment.NULL, MemorySegment.NULL);
                if (rc == HybridRuntime.HostStatus.OK.code) {
                    return decoder.decode(segmentAsByteBuffer(bigOut, getSizeT(outLen)));
                }
                if (rc != HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code) {
                    throw new DirectException(mapHostError(rc), "invoke_host_service retry failed: status=" + rc);
                }
            }
        }
        throw new DirectException(
                WireCodec.ModStatus.INTERNAL_ERROR.code, "invoke_host_service exceeded buffer resize retries");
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
        long ctxId = nextCtxId.getAndIncrement();
        if (ctxId == 0L) ctxId = nextCtxId.getAndIncrement();
        final BufferCompletion cb = (status, payloadBuf) -> {
            if (status == HybridRuntime.HostStatus.OK.code) {
                try {
                    final T decoded = decoder.decode(payloadBuf != null ? payloadBuf : EMPTY_BUF);
                    onComplete.onComplete(HybridRuntime.HostStatus.OK.code, decoded, null);
                } catch (Throwable t) {
                    onComplete.onComplete(HybridRuntime.HostStatus.OK.code, null, t);
                }
            } else {
                onComplete.onComplete(status, null, null);
            }
        };
        pending.put(ctxId, cb);

        final ThreadScratch sc = tls.get();
        final byte[] req = request == null ? EMPTY : request;
        final MemorySegment ctxSeg = MemorySegment.ofAddress(ctxId);
        if (!sc.inUse && req.length <= SCRATCH_CAP) {
            sc.inUse = true;
            try {
                writeSlice(sc.reqSlice, sc.reqBuf, req);
                return invokeAsyncWithSlice(
                        serviceId, methodId, ctxId, ctxSeg, sc.reqSlice, sc.outBuf, sc.outLen, sc.outReqId,
                        decoder, onComplete);
            } finally {
                sc.inUse = false;
            }
        }
        final boolean reentrant = sc.inUse;
        if (!reentrant) sc.inUse = true;
        try (Arena tmp = Arena.ofConfined()) {
            final MemorySegment slice = allocRequestSlice(tmp, req);
            final MemorySegment outBuf = reentrant ? tmp.allocate(SCRATCH_CAP) : sc.outBuf;
            final MemorySegment outLen = reentrant ? tmp.allocate(SIZE_T) : sc.outLen;
            final MemorySegment outReqId = reentrant ? tmp.allocate(ValueLayout.JAVA_LONG) : sc.outReqId;
            return invokeAsyncWithSlice(
                    serviceId, methodId, ctxId, ctxSeg, slice, outBuf, outLen, outReqId,
                    decoder, onComplete);
        } finally {
            if (!reentrant) sc.inUse = false;
        }
    }

    private <T> CancelHandle invokeAsyncWithSlice(
            int serviceId,
            int methodId,
            long ctxId,
            MemorySegment ctxSeg,
            MemorySegment reqSlice,
            MemorySegment outBuf,
            MemorySegment outLen,
            MemorySegment outReqId,
            BufferDecoder<T> decoder,
            DecodedCompletion<T> onComplete) {
        final int rc = callInvoke(
                serviceId, methodId, reqSlice, outBuf, SCRATCH_CAP, outLen,
                outReqId, completeStub, ctxSeg);
        if (rc == HybridRuntime.HostStatus.PENDING.code) {
            final long reqId = outReqId.get(ValueLayout.JAVA_LONG, 0L);
            return () -> {
                if (reqId != 0L && !closed.get()) {
                    callCancel(reqId);
                }
            };
        }
        final BufferCompletion taken = pending.remove(ctxId);
        if (taken == null) {
            // Already completed or cancelled via onNativeComplete during invoke.
            return NOOP_CANCEL;
        }
        if (rc == HybridRuntime.HostStatus.OK.code) {
            taken.onComplete(HybridRuntime.HostStatus.OK.code, segmentAsByteBuffer(outBuf, getSizeT(outLen)));
        } else if (rc == HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code) {
            try {
                final T decoded = retryBufferTooSmallDecoded(serviceId, methodId, reqSlice, outLen, decoder);
                onComplete.onComplete(HybridRuntime.HostStatus.OK.code, decoded, null);
            } catch (DirectException e) {
                onComplete.onComplete(e.statusCode(), null, null);
            } catch (Throwable t) {
                onComplete.onComplete(HybridRuntime.HostStatus.OK.code, null, t);
            }
        } else {
            taken.onComplete(mapHostError(rc), EMPTY_BUF);
        }
        return NOOP_CANCEL;
    }

    @Override
    public EventSubscription subscribeEvents(int serviceId, EventListener listener) {
        return eventHub.subscribe(serviceId, listener);
    }

    @Override
    public EventSubscription subscribeEventsDecoded(int serviceId, BufferEventListener listener) {
        return eventHub.subscribeBuffer(serviceId, listener);
    }

    @Override
    public void close() {
        if (!closed.compareAndSet(false, true)) {
            return;
        }
        eventHub.close();
        if (ownerTag != 0L) {
            callCancel(0L);
        }
    }

    @SuppressWarnings("unused") // Invoked via FFM upcall stub.
    private void onNativeComplete(MemorySegment ctx, long reqId, int status, MemorySegment payloadBuf) {
        try {
            final BufferCompletion cb = pending.remove(ctx.address());
            if (cb == null) return;
            final long len = getSizeT(payloadBuf, SLICE_LEN_OFFSET);
            if (len > Integer.MAX_VALUE) {
                cb.onComplete(WireCodec.ModStatus.INTERNAL_ERROR.code, EMPTY_BUF);
                return;
            }
            final int mapped = status == HybridRuntime.HostStatus.OK.code ? status : mapHostError(status);
            cb.onComplete(mapped, sliceAsByteBuffer(payloadBuf, len));
        } finally {
            releaseOwnedBuf(payloadBuf);
        }
    }

    @SuppressWarnings("unused") // Invoked via FFM upcall stub.
    private void onNativeEvent(
            MemorySegment ctx, int serviceId, int eventId, int flags, MemorySegment payloadBuf) {
        try {
            if (!eventHub.hasSubscribers()) return;
            final long len = getSizeT(payloadBuf, SLICE_LEN_OFFSET);
            if (len > Integer.MAX_VALUE) return;
            eventHub.dispatchBuffer(serviceId, eventId, flags, sliceAsByteBuffer(payloadBuf, len));
        } finally {
            releaseOwnedBuf(payloadBuf);
        }
    }

    private void releaseOwnedBuf(MemorySegment ownedBuf) {
        final MemorySegment rel = ownedBuf.get(ValueLayout.ADDRESS, OWNED_RELEASE_OFFSET);
        if (rel.address() == 0L) return;
        try {
            bindings.releaseBuf.invokeExact(ownedBuf);
        } catch (Throwable ignored) {
        }
    }

    private int callInvoke(
            int serviceId, int methodId, MemorySegment reqSlice, MemorySegment outBuf, long outCap,
            MemorySegment outLen, MemorySegment outReqId, MemorySegment onComplete, MemorySegment ctx) {
        try {
            if (IS_64_BIT) {
                return (int) bindings.invokeHostService.invokeExact(
                        rawRuntimeHandle, ownerTag, serviceId, methodId, reqSlice,
                        outBuf, outCap, outLen, outReqId, onComplete, ctx);
            }
            return (int) bindings.invokeHostService.invokeExact(
                    rawRuntimeHandle, ownerTag, serviceId, methodId, reqSlice,
                    outBuf, (int) outCap, outLen, outReqId, onComplete, ctx);
        } catch (Throwable t) {
            throw new IllegalStateException("FFM invoke_host_service failed", t);
        }
    }

    private void callCancel(long requestId) {
        try {
            final int ignored = (int) bindings.cancelHostRequest.invokeExact(rawRuntimeHandle, ownerTag, requestId);
            if (ignored < 0) return;
        } catch (Throwable t) {
            throw new IllegalStateException("FFM cancel_host_request failed", t);
        }
    }

    private void callSetEventCallback(MemorySegment cb, MemorySegment ctx) {
        try {
            final int ignored = (int) bindings.setHostEventCallback.invokeExact(rawRuntimeHandle, cb, ctx);
            if (ignored < 0) return;
        } catch (Throwable t) {
            throw new IllegalStateException("FFM set_host_event_callback failed", t);
        }
    }

    private static void writeSlice(MemorySegment slice, MemorySegment scratchBuf, byte[] bytes) {
        if (bytes.length == 0) {
            slice.set(ValueLayout.ADDRESS, 0L, MemorySegment.NULL);
            setSizeT(slice, SLICE_LEN_OFFSET, 0L);
        } else {
            MemorySegment.copy(bytes, 0, scratchBuf, ValueLayout.JAVA_BYTE, 0, bytes.length);
            slice.set(ValueLayout.ADDRESS, 0L, scratchBuf);
            setSizeT(slice, SLICE_LEN_OFFSET, bytes.length);
        }
    }

    private static MemorySegment allocRequestSlice(Arena arena, byte[] bytes) {
        final MemorySegment slice = arena.allocate(NV_BUFFER_SLICE);
        if (bytes.length == 0) {
            slice.set(ValueLayout.ADDRESS, 0L, MemorySegment.NULL);
            setSizeT(slice, SLICE_LEN_OFFSET, 0L);
        } else {
            final MemorySegment buf = arena.allocate(bytes.length);
            MemorySegment.copy(bytes, 0, buf, ValueLayout.JAVA_BYTE, 0, bytes.length);
            slice.set(ValueLayout.ADDRESS, 0L, buf);
            setSizeT(slice, SLICE_LEN_OFFSET, bytes.length);
        }
        return slice;
    }

    private static ByteBuffer segmentAsByteBuffer(MemorySegment buf, long len) {
        if (len <= 0L) return EMPTY_BUF;
        if (len > Integer.MAX_VALUE) {
            throw new DirectException(WireCodec.ModStatus.INTERNAL_ERROR.code, "reply exceeds 2 GiB");
        }
        return buf.asSlice(0L, len).asByteBuffer().order(ByteOrder.LITTLE_ENDIAN);
    }

    @SuppressWarnings("restricted")
    private static ByteBuffer sliceAsByteBuffer(MemorySegment slice, long len) {
        if (len <= 0L) return EMPTY_BUF;
        final MemorySegment ptr = slice.get(ValueLayout.ADDRESS, 0L);
        return ptr.address() == 0L ? EMPTY_BUF : ptr.reinterpret(len).asByteBuffer().order(ByteOrder.LITTLE_ENDIAN);
    }

    private static long getSizeT(MemorySegment seg) { return getSizeT(seg, 0L); }
    private static long getSizeT(MemorySegment seg, long offset) {
        return IS_64_BIT ? seg.get(ValueLayout.JAVA_LONG, offset) : Integer.toUnsignedLong(seg.get(ValueLayout.JAVA_INT, offset));
    }
    private static void setSizeT(MemorySegment seg, long offset, long val) {
        if (IS_64_BIT) seg.set(ValueLayout.JAVA_LONG, offset, val); else seg.set(ValueLayout.JAVA_INT, offset, (int) val);
    }
    private static int mapHostError(int hostStatus) {
        return (hostStatus == HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code || hostStatus >= 0)
                ? WireCodec.ModStatus.INTERNAL_ERROR.code : hostStatus;
    }
}
