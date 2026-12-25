package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import java.io.Closeable;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicLong;

/**
 * The one call policy of every {@link NvTransport} over a native runtime: schema checks, per-thread
 * call memory, replies that outgrow it, error mapping, single completion, cancel, and close. A
 * binding ({@link JniNvTransport}, {@code FfmNvTransport}) only crosses the language boundary.
 *
 * <p>A synchronous call allocates nothing in steady state beyond what the decoder allocates, also
 * when it is made from inside another call. Decoders borrow a little-endian view of the native
 * reply and must not keep it.
 */
abstract class NativeTransport implements NvTransport, Closeable {
    /** Request and reply bytes every {@link Frame} keeps across calls. */
    static final int SCRATCH_BYTES = 4096;

    private static final int MAX_REPLY_RESIZES = 3;
    private static final ByteBuffer NO_BYTES = ByteBuffer.allocate(0).asReadOnlyBuffer().order(ByteOrder.LITTLE_ENDIAN);
    private static final CancelHandle NOTHING_TO_CANCEL = () -> {};
    // One counter for every binding: two transports of one runtime never share a tag, so closing
    // one never cancels the requests of the other.
    private static final AtomicLong NEXT_OWNER_TAG = new AtomicLong(1L);

    /**
     * The native memory of one call: request, reply, reply length, and request id. Each thread
     * keeps one frame per nesting depth.
     */
    abstract static class Frame {
        private boolean busy;
        private Frame nested;

        /** Copies {@code request} into native memory. */
        abstract void putRequest(byte[] request);

        /** Gives this call room for a reply of {@code bytes}. */
        abstract void reserveReply(int bytes);

        abstract int replyCapacity();

        /** Bytes the runtime wrote, or needs when the reply did not fit. */
        abstract long replyLength();

        /** A borrowed little-endian view of the first {@code length} reply bytes. */
        abstract ByteBuffer reply(int length);

        /** Id of the pending request the runtime accepted. */
        abstract long requestId();

        /** Drops memory above {@link #SCRATCH_BYTES} that only this call needed. */
        abstract void recycle();
    }

    private final long ownerTag;
    private final ThreadLocal<Frame> frames = ThreadLocal.withInitial(this::newFrame);
    private final ConcurrentHashMap<Integer, Long> verifiedSchemas = new ConcurrentHashMap<>();
    private final AtomicBoolean closed = new AtomicBoolean(false);
    private final HostEventHub events = new HostEventHub(this::setEventCallback);

    NativeTransport(long ownerTag) {
        this.ownerTag = ownerTag;
    }

    static long nextOwnerTag() {
        long tag;
        do tag = NEXT_OWNER_TAG.getAndIncrement(); while (tag == 0L);
        return tag;
    }

    abstract Frame newFrame();

    /** Calls the runtime with {@code frame}'s request and returns the {@code NvHostStatus}. */
    abstract int invoke(int serviceId, int methodId, Frame frame);

    /**
     * Like {@link #invoke}. Only when it returns {@code PENDING} is {@code onComplete} called, once,
     * from any thread and possibly before this method returns.
     */
    abstract int invokeAsync(
            int serviceId, int methodId, Frame frame, NativeRuntime.HostInvokeCompletion onComplete);

    /** Cancels {@code requestId}, or every request of this transport's owner tag for {@code 0}. */
    abstract void cancel(long requestId);

    /** Installs or clears the runtime's callback to {@link #dispatchEvent}. */
    abstract void setEventCallback(boolean installed);

    /** Identifies this transport's requests in the runtime. */
    public final long ownerTag() {
        return ownerTag;
    }

    private Frame enter(byte[] request) {
        Frame frame = frames.get();
        while (frame.busy) {
            if (frame.nested == null) frame.nested = newFrame();
            frame = frame.nested;
        }
        frame.putRequest(request == null ? WireCodec.EMPTY_BYTES : request);
        frame.busy = true;
        return frame;
    }

    private static void exit(Frame frame) {
        frame.busy = false;
        frame.recycle();
    }

    /** Repeats a call whose reply outgrew its buffer; returns the first other status. */
    private int untilReplyFits(int serviceId, int methodId, Frame frame, int firstStatus) {
        int status = firstStatus;
        for (int resizes = 0; status == HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code; resizes++) {
            if (resizes == MAX_REPLY_RESIZES) {
                throw internalError("reply outgrew its buffer " + MAX_REPLY_RESIZES + " times");
            }
            final long need = frame.replyLength();
            if (need <= 0L || need > Integer.MAX_VALUE) throw internalError("invalid reply size: " + need);
            frame.reserveReply((int) need);
            status = invoke(serviceId, methodId, frame);
        }
        return status;
    }

    private static ByteBuffer replyOf(Frame frame) {
        final long length = frame.replyLength();
        if (length == 0L) return NO_BYTES;
        if (length < 0L || length > frame.replyCapacity()) throw internalError("invalid reply size: " + length);
        return frame.reply((int) length);
    }

    private static DirectException internalError(String message) {
        return new DirectException(WireCodec.ModStatus.INTERNAL_ERROR.code, message);
    }

    /** Status callers see: a status that means nothing outside this class is an internal error. */
    private static int callerStatus(int hostStatus) {
        return hostStatus >= 0 || hostStatus == HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code
                ? WireCodec.ModStatus.INTERNAL_ERROR.code
                : hostStatus;
    }

    /** The error of a failed call; the runtime explains a schema mismatch in the reply. */
    private static DirectException failure(Frame frame, int status, String what) {
        if (status == HybridRuntime.HostStatus.SCHEMA_MISMATCH.code) {
            final int length = (int) Math.max(0L, Math.min(frame.replyLength(), frame.replyCapacity()));
            if (length > 0) {
                // Lenient on purpose: a cut character must not hide the message.
                return new DirectException(
                        WireCodec.ModStatus.SCHEMA_MISMATCH.code,
                        new String(WireCodec.copyRemaining(frame.reply(length)), StandardCharsets.UTF_8));
            }
        }
        return new DirectException(callerStatus(status), what + ": status=" + status);
    }

    /**
     * Decodes once and completes once. An exception {@code onComplete} throws is its own failure and
     * never completes the call a second time.
     */
    static <T> void complete(BufferDecoder<T> decoder, ByteBuffer payload, DecodedCompletion<T> onComplete) {
        final T value;
        try {
            value = decoder.decode(payload);
        } catch (Throwable t) {
            onComplete.onComplete(HybridRuntime.HostStatus.OK.code, null, t);
            return;
        }
        onComplete.onComplete(HybridRuntime.HostStatus.OK.code, value, null);
    }

    @Override
    public final void verifySchema(int serviceId, long schemaHash, String serviceName) {
        if (closed.get()) return;
        final Long verified = verifiedSchemas.get(serviceId);
        if (verified != null && verified == schemaHash) return;
        final byte[] name = serviceName == null ? WireCodec.EMPTY_BYTES : serviceName.getBytes(StandardCharsets.UTF_8);
        final byte[] request = ByteBuffer.allocate(Long.BYTES + name.length)
                .order(ByteOrder.LITTLE_ENDIAN).putLong(schemaHash).put(name).array();
        final Frame frame = enter(request);
        try {
            final int method = NvAbi.HOST_METHOD_VERIFY_SCHEMA;
            final int status = untilReplyFits(serviceId, method, frame, invoke(serviceId, method, frame));
            if (status == HybridRuntime.HostStatus.SCHEMA_MISMATCH.code) {
                throw failure(frame, status, "service schema mismatch");
            }
            if (status == HybridRuntime.HostStatus.OK.code) verifiedSchemas.put(serviceId, schemaHash);
        } finally {
            exit(frame);
        }
    }

    @Override
    public final byte[] invokeSync(int serviceId, int methodId, byte[] request) {
        return invokeSyncDecoded(serviceId, methodId, request, WireCodec::copyRemaining);
    }

    @Override
    public final <T> T invokeSyncDecoded(int serviceId, int methodId, byte[] request, BufferDecoder<T> decoder) {
        Objects.requireNonNull(decoder, "decoder");
        if (closed.get()) {
            throw new DirectException(WireCodec.ModStatus.CANCELLED.code, "transport closed");
        }
        final Frame frame = enter(request);
        try {
            final int status = untilReplyFits(serviceId, methodId, frame, invoke(serviceId, methodId, frame));
            if (status != HybridRuntime.HostStatus.OK.code) throw failure(frame, status, "service call failed");
            return decoder.decode(replyOf(frame));
        } finally {
            exit(frame);
        }
    }

    @Override
    public final CancelHandle invokeAsync(int serviceId, int methodId, byte[] request, Completion onComplete) {
        Objects.requireNonNull(onComplete, "onComplete");
        return invokeAsyncDecoded(serviceId, methodId, request, WireCodec::copyRemaining, (status, value, error) ->
                onComplete.onComplete(
                        error == null ? status : WireCodec.ModStatus.CODEC.code,
                        value == null ? WireCodec.EMPTY_BYTES : value));
    }

    @Override
    public final <T> CancelHandle invokeAsyncDecoded(
            int serviceId, int methodId, byte[] request, BufferDecoder<T> decoder, DecodedCompletion<T> onComplete) {
        Objects.requireNonNull(decoder, "decoder");
        Objects.requireNonNull(onComplete, "onComplete");
        if (closed.get()) {
            onComplete.onComplete(HybridRuntime.HostStatus.CANCELLED.code, null, null);
            return NOTHING_TO_CANCEL;
        }
        final Frame frame = enter(request);
        try {
            int status = invokeAsync(serviceId, methodId, frame, (id, late, payload) -> {
                if (late == HybridRuntime.HostStatus.OK.code) {
                    complete(decoder, payload == null ? NO_BYTES : payload.order(ByteOrder.LITTLE_ENDIAN), onComplete);
                } else {
                    onComplete.onComplete(callerStatus(late), null, null);
                }
            });
            if (status == HybridRuntime.HostStatus.PENDING.code) return pendingRequest(frame.requestId());
            final ByteBuffer reply;
            try {
                status = untilReplyFits(serviceId, methodId, frame, status);
                reply = status == HybridRuntime.HostStatus.OK.code ? replyOf(frame) : null;
            } catch (DirectException e) {
                onComplete.onComplete(e.statusCode(), null, null);
                return NOTHING_TO_CANCEL;
            }
            if (reply != null) complete(decoder, reply, onComplete);
            else onComplete.onComplete(callerStatus(status), null, null);
            return NOTHING_TO_CANCEL;
        } finally {
            exit(frame);
        }
    }

    private CancelHandle pendingRequest(long requestId) {
        if (requestId == 0L) return NOTHING_TO_CANCEL;
        // `close()` on another thread may have cancelled everything before this request existed.
        if (closed.get()) {
            cancel(requestId);
            return NOTHING_TO_CANCEL;
        }
        return () -> {
            if (!closed.get()) cancel(requestId);
        };
    }

    @Override
    public final EventSubscription subscribeEvents(int serviceId, EventListener listener) {
        return events.subscribe(serviceId, listener);
    }

    @Override
    public final EventSubscription subscribeEventsDecoded(int serviceId, BufferEventListener listener) {
        return events.subscribeBuffer(serviceId, listener);
    }

    /** Delivers one runtime event; {@code payload} is borrowed and {@code null} when empty. */
    final void dispatchEvent(int serviceId, int eventId, int flags, ByteBuffer payload) {
        events.dispatch(serviceId, eventId, flags, payload == null ? NO_BYTES : payload);
    }

    @Override
    public final void close() {
        if (!closed.compareAndSet(false, true)) return;
        events.close();
        if (ownerTag != 0L) cancel(0L);
    }
}
