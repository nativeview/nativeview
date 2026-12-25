package io.github.nativeview.host;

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
import java.nio.file.Path;
import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;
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
public final class FfmNvTransport extends NativeTransport {
    private static final Linker LINKER = Linker.nativeLinker();
    private static final ValueLayout SIZE_T = (ValueLayout) LINKER.canonicalLayouts().get("size_t");
    private static final boolean IS_64_BIT = ValueLayout.ADDRESS.byteSize() == 8L;
    private static final long SLICE_LEN_OFFSET = ValueLayout.ADDRESS.byteSize();

    private static final long OWNED_RELEASE_OFFSET = ValueLayout.ADDRESS.byteSize() * 2L;
    private static final long OWNED_RELEASE_CTX_OFFSET = ValueLayout.ADDRESS.byteSize() * 3L;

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

    /** What native code calls back. The stubs live as long as the process, so no late callback finds them freed. */
    private static final MemorySegment ON_COMPLETE = upcallStub(
            "onNativeComplete", DESC_ON_COMPLETE,
            MethodType.methodType(void.class, MemorySegment.class, long.class, int.class, MemorySegment.class));
    private static final MemorySegment ON_EVENT = upcallStub(
            "onNativeEvent", DESC_ON_EVENT,
            MethodType.methodType(void.class, MemorySegment.class, int.class, int.class, int.class, MemorySegment.class));
    /** Calls {@code NvOwnedBuf::release} with its {@code release_ctx}. */
    private static final MethodHandle RELEASE = releaseHandle();

    // Native code holds only numbers. These maps keep the Java side of each call and subscription
    // alive while it is due, also when the app has dropped the transport.
    private static final AtomicLong NEXT_CONTEXT = new AtomicLong(1L);
    private static final ConcurrentHashMap<Long, NativeRuntime.HostInvokeCompletion> PENDING = new ConcurrentHashMap<>();
    private static final ConcurrentHashMap<Long, FfmNvTransport> LISTENING = new ConcurrentHashMap<>();

    @SuppressWarnings("restricted")
    private static MemorySegment upcallStub(String method, FunctionDescriptor descriptor, MethodType type) {
        try {
            final MethodHandle target = MethodHandles.lookup().findStatic(FfmNvTransport.class, method, type);
            return LINKER.upcallStub(target, descriptor, Arena.global());
        } catch (ReflectiveOperationException e) {
            throw new ExceptionInInitializerError(e);
        }
    }

    @SuppressWarnings("restricted")
    private static MethodHandle releaseHandle() {
        return LINKER.downcallHandle(FunctionDescriptor.ofVoid(ValueLayout.ADDRESS));
    }

    private static final class FfmFrame extends Frame {
        private final Arena arena = Arena.ofAuto();
        private final MemorySegment requestSlice = arena.allocate(NV_BUFFER_SLICE);
        private final MemorySegment requestScratch = arena.allocate(SCRATCH_BYTES);
        private final MemorySegment replyScratch = arena.allocate(SCRATCH_BYTES);
        private final MemorySegment replyLength = arena.allocate(SIZE_T);
        private final MemorySegment requestId = arena.allocate(ValueLayout.JAVA_LONG);
        private final ByteBuffer replyScratchView = replyScratch.asByteBuffer();
        private MemorySegment reply = replyScratch;
        private ByteBuffer replyView = replyScratchView;
        /** Owns the parts of the current call that exceed the scratch buffers. */
        private Arena large;

        private Arena large() {
            if (large == null) large = Arena.ofConfined();
            return large;
        }

        @Override
        void putRequest(byte[] bytes) {
            final MemorySegment data;
            if (bytes.length == 0) {
                data = MemorySegment.NULL;
            } else if (bytes.length <= SCRATCH_BYTES) {
                MemorySegment.copy(bytes, 0, requestScratch, ValueLayout.JAVA_BYTE, 0L, bytes.length);
                data = requestScratch;
            } else {
                data = large().allocateFrom(ValueLayout.JAVA_BYTE, bytes);
            }
            requestSlice.set(ValueLayout.ADDRESS, 0L, data);
            setSizeT(requestSlice, SLICE_LEN_OFFSET, bytes.length);
        }

        @Override
        void reserveReply(int bytes) {
            reply = large().allocate(bytes);
            replyView = reply.asByteBuffer();
        }

        @Override int replyCapacity() { return replyView.capacity(); }
        @Override long replyLength() { return getSizeT(replyLength, 0L); }
        @Override ByteBuffer reply(int length) { return replyView.clear().limit(length).order(ByteOrder.LITTLE_ENDIAN); }
        @Override long requestId() { return requestId.get(ValueLayout.JAVA_LONG, 0L); }

        @Override
        void recycle() {
            if (large == null) return;
            reply = replyScratch;
            replyView = replyScratchView;
            large.close();
            large = null;
        }
    }

    /** Resolved FFM downcall handles for one loaded {@code libnv_runtime} / {@code libnv_android_shell}. */
    public static final class RuntimeBindings {
        final MethodHandle invokeHostService;
        final MethodHandle cancelHostRequest;
        final MethodHandle setHostEventCallback;

        @SuppressWarnings("restricted")
        private RuntimeBindings(SymbolLookup lookup) {
            Objects.requireNonNull(lookup, "lookup");
            this.invokeHostService = LINKER.downcallHandle(
                    requireSymbol(lookup, "nv_runtime_invoke_host_service"), DESC_INVOKE);
            this.cancelHostRequest = LINKER.downcallHandle(
                    requireSymbol(lookup, "nv_runtime_cancel_host_request"), DESC_CANCEL);
            this.setHostEventCallback = LINKER.downcallHandle(
                    requireSymbol(lookup, "nv_runtime_set_host_event_callback"), DESC_SET_EVENT_CB);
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
    private final long eventContext = NEXT_CONTEXT.getAndIncrement();

    /** Creates a transport targeting an already-loaded {@code libnv_runtime} / {@code libnv_android_shell}. */
    public FfmNvTransport(long rawRuntimeHandle) {
        this(RuntimeBindings.fromLoaderLookup(), rawRuntimeHandle, nextOwnerTag());
    }

    /** Creates a transport with explicit {@link RuntimeBindings} and a monotonic {@code ownerTag}. */
    public FfmNvTransport(RuntimeBindings bindings, long rawRuntimeHandle) {
        this(bindings, rawRuntimeHandle, nextOwnerTag());
    }

    /** Creates a transport with explicit {@link RuntimeBindings}, raw {@code NvRuntimeHandle}, and {@code ownerTag}. */
    public FfmNvTransport(RuntimeBindings bindings, long rawRuntimeHandle, long ownerTag) {
        super(ownerTag);
        this.bindings = Objects.requireNonNull(bindings, "bindings");
        if (rawRuntimeHandle == 0L) {
            throw new IllegalArgumentException("rawRuntimeHandle must be non-zero");
        }
        this.rawRuntimeHandle = MemorySegment.ofAddress(rawRuntimeHandle);
    }

    @Override
    Frame newFrame() {
        return new FfmFrame();
    }

    @Override
    int invoke(int serviceId, int methodId, Frame frame) {
        return callInvoke(
                serviceId, methodId, (FfmFrame) frame, MemorySegment.NULL, MemorySegment.NULL, MemorySegment.NULL);
    }

    @Override
    int invokeAsync(int serviceId, int methodId, Frame frame, NativeRuntime.HostInvokeCompletion onComplete) {
        final FfmFrame f = (FfmFrame) frame;
        f.requestId.set(ValueLayout.JAVA_LONG, 0L, 0L);
        final long context = NEXT_CONTEXT.getAndIncrement();
        PENDING.put(context, onComplete);
        int status = HybridRuntime.HostStatus.INTERNAL_ERROR.code;
        try {
            status = callInvoke(serviceId, methodId, f, f.requestId, ON_COMPLETE, MemorySegment.ofAddress(context));
        } finally {
            if (status != HybridRuntime.HostStatus.PENDING.code && PENDING.remove(context) == null) {
                status = HybridRuntime.HostStatus.PENDING.code; // Completed early: nothing is left to report.
            }
        }
        return status;
    }

    // An exception that leaves an upcall ends the JVM, so both upcalls report it like JNI does.

    @SuppressWarnings("unused") // Invoked via FFM upcall stub.
    private static void onNativeComplete(MemorySegment ctx, long reqId, int status, MemorySegment payload) {
        try {
            final NativeRuntime.HostInvokeCompletion onComplete = PENDING.remove(ctx.address());
            if (onComplete == null) return;
            final long length = getSizeT(payload, SLICE_LEN_OFFSET);
            if (length > Integer.MAX_VALUE) {
                onComplete.onComplete(reqId, HybridRuntime.HostStatus.INTERNAL_ERROR.code, null);
            } else {
                onComplete.onComplete(reqId, status, borrow(payload, length));
            }
        } catch (Throwable t) {
            t.printStackTrace();
        } finally {
            releaseOwnedBuf(payload);
        }
    }

    @SuppressWarnings("unused") // Invoked via FFM upcall stub.
    private static void onNativeEvent(MemorySegment ctx, int serviceId, int eventId, int flags, MemorySegment payload) {
        try {
            final FfmNvTransport receiver = LISTENING.get(ctx.address());
            final long length = getSizeT(payload, SLICE_LEN_OFFSET);
            if (receiver != null && length <= Integer.MAX_VALUE) receiver.dispatchEvent(serviceId, eventId, flags, borrow(payload, length));
        } catch (Throwable t) {
            t.printStackTrace();
        } finally {
            releaseOwnedBuf(payload);
        }
    }

    private static void releaseOwnedBuf(MemorySegment ownedBuf) {
        final MemorySegment release = ownedBuf.get(ValueLayout.ADDRESS, OWNED_RELEASE_OFFSET);
        if (release.address() == 0L) return;
        try {
            RELEASE.invokeExact(release, ownedBuf.get(ValueLayout.ADDRESS, OWNED_RELEASE_CTX_OFFSET));
        } catch (Throwable t) {
            t.printStackTrace();
        }
    }

    // `invokeExact` needs the static types of `DESC_INVOKE`: keep `(int)` and the segment types as they are.
    private int callInvoke(
            int serviceId, int methodId, FfmFrame f, MemorySegment outReqId, MemorySegment onComplete, MemorySegment ctx) {
        try {
            if (IS_64_BIT) {
                return (int) bindings.invokeHostService.invokeExact(
                        rawRuntimeHandle, ownerTag(), serviceId, methodId, f.requestSlice,
                        f.reply, f.reply.byteSize(), f.replyLength, outReqId, onComplete, ctx);
            }
            return (int) bindings.invokeHostService.invokeExact(
                    rawRuntimeHandle, ownerTag(), serviceId, methodId, f.requestSlice,
                    f.reply, (int) f.reply.byteSize(), f.replyLength, outReqId, onComplete, ctx);
        } catch (Throwable t) {
            throw new IllegalStateException("FFM invoke_host_service failed", t);
        }
    }

    @Override
    void cancel(long requestId) {
        try {
            final int ignored = (int) bindings.cancelHostRequest.invokeExact(rawRuntimeHandle, ownerTag(), requestId);
            if (ignored < 0) return;
        } catch (Throwable t) {
            throw new IllegalStateException("FFM cancel_host_request failed", t);
        }
    }

    @Override
    void setEventCallback(boolean installed) {
        final MemorySegment callback = installed ? ON_EVENT : MemorySegment.NULL;
        final MemorySegment context = MemorySegment.ofAddress(installed ? eventContext : 0L);
        if (installed) LISTENING.put(eventContext, this);
        try {
            final int ignored = (int) bindings.setHostEventCallback.invokeExact(rawRuntimeHandle, callback, context);
            if (ignored < 0) return;
        } catch (Throwable t) {
            throw new IllegalStateException("FFM set_host_event_callback failed", t);
        } finally {
            if (!installed) LISTENING.remove(eventContext);
        }
    }

    /** A borrowed view of an {@code NvOwnedBuf}'s bytes, {@code null} when it is empty. */
    @SuppressWarnings("restricted")
    private static ByteBuffer borrow(MemorySegment ownedBuf, long length) {
        final MemorySegment data = ownedBuf.get(ValueLayout.ADDRESS, 0L);
        return length <= 0L || data.address() == 0L ? null : data.reinterpret(length).asByteBuffer();
    }

    private static long getSizeT(MemorySegment seg, long offset) {
        return IS_64_BIT ? seg.get(ValueLayout.JAVA_LONG, offset) : Integer.toUnsignedLong(seg.get(ValueLayout.JAVA_INT, offset));
    }

    private static void setSizeT(MemorySegment seg, long offset, long value) {
        if (IS_64_BIT) seg.set(ValueLayout.JAVA_LONG, offset, value); else seg.set(ValueLayout.JAVA_INT, offset, (int) value);
    }
}
