package io.github.nativeview.host;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.function.Function;

/** The call policy of {@link NativeTransport}, over a binding that answers from a script. */
final class NativeTransportTest {
    private NativeTransportTest() {}

    private static final int OK = HybridRuntime.HostStatus.OK.code;
    private static final int PENDING = HybridRuntime.HostStatus.PENDING.code;
    private static final int TOO_SMALL = HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code;
    private static final int MISMATCH = HybridRuntime.HostStatus.SCHEMA_MISMATCH.code;
    private static final int INTERNAL = WireCodec.ModStatus.INTERNAL_ERROR.code;

    /** Heap memory in place of native memory. */
    private static final class Memory extends NativeTransport.Frame {
        byte[] request;
        ByteBuffer reply = ByteBuffer.allocate(NativeTransport.SCRATCH_BYTES);
        long length;
        long id;
        int recycled;

        @Override void putRequest(byte[] bytes) { request = bytes.clone(); }
        @Override void reserveReply(int bytes) { reply = ByteBuffer.allocate(bytes); }
        @Override int replyCapacity() { return reply.capacity(); }
        @Override long replyLength() { return length; }
        @Override long requestId() { return id; }
        @Override void recycle() { recycled++; reply = ByteBuffer.allocate(NativeTransport.SCRATCH_BYTES); }

        @Override
        ByteBuffer reply(int n) {
            reply.clear();
            reply.limit(n);
            return reply.order(ByteOrder.LITTLE_ENDIAN);
        }

        int answer(int status, byte[] bytes) {
            length = bytes.length;
            if (bytes.length > reply.capacity()) return TOO_SMALL;
            reply.clear();
            reply.put(bytes);
            return status;
        }

        int answer(int status, String text) { return answer(status, text.getBytes(StandardCharsets.UTF_8)); }
    }

    private static final class Scripted extends NativeTransport {
        final ArrayDeque<Function<Memory, Integer>> script = new ArrayDeque<>();
        final List<Memory> frames = new ArrayList<>();
        final List<Long> cancelled = new ArrayList<>();
        final List<Boolean> installs = new ArrayList<>();
        NativeRuntime.HostInvokeCompletion late;
        int calls;

        Scripted(long tag) { super(tag); }

        Scripted then(Function<Memory, Integer> step) { script.add(step); return this; }

        @Override Frame newFrame() { final Memory m = new Memory(); frames.add(m); return m; }
        @Override int invoke(int s, int m, Frame f) { calls++; return script.remove().apply((Memory) f); }
        @Override int invokeAsync(int s, int m, Frame f, NativeRuntime.HostInvokeCompletion done) { late = done; return invoke(s, m, f); }
        @Override void cancel(long id) { cancelled.add(id); }
        @Override void setEventCallback(boolean installed) { installs.add(installed); }
    }

    /** Records completions as {@code status:value:error}. */
    private static final class Seen implements NvTransport.DecodedCompletion<String> {
        final List<String> results = new ArrayList<>();
        RuntimeException thrown;

        @Override
        public void onComplete(int status, String value, Throwable error) {
            results.add(status + ":" + value + ":" + (error == null ? null : error.getMessage()));
            if (thrown != null) throw thrown;
        }
    }

    private static final NvTransport.BufferDecoder<String> TEXT = b -> new String(WireCodec.copyRemaining(b), StandardCharsets.UTF_8);

    static void run(Check c) {
        ownerTagsAreUniqueAcrossBindings(c);
        repliesResize(c);
        errorsMap(c);
        schemas(c);
        nesting(c);
        asyncCompletesOnce(c);
        cancelAndClose(c);
        events(c);
        byteArrayTransports(c);
        syncCallsAllocateNothing(c);
    }

    private static void ownerTagsAreUniqueAcrossBindings(Check c) {
        final long a = new JniNvTransport(0L).ownerTag();
        final long b = new Scripted(NativeTransport.nextOwnerTag()).ownerTag();
        c.that(a != 0L && b != 0L && a != b, "owner tags are unique: " + a + ", " + b);
    }

    private static void repliesResize(Check c) {
        final byte[] big = new byte[10_000];
        Arrays.fill(big, (byte) 7);
        final Scripted t = new Scripted(1L).then(m -> m.answer(OK, big)).then(m -> m.answer(OK, big));
        c.that(Arrays.equals(t.invokeSync(1, 1, null), big), "a reply above the scratch size resizes once");
        c.eq(t.calls, 2, "one call to learn the size, one to fetch");
        c.eq(t.frames.get(0).replyCapacity(), NativeTransport.SCRATCH_BYTES, "the large reply buffer is not kept");
        t.then(m -> m.answer(OK, "small"));
        c.eq(new String(t.invokeSync(1, 1, null), StandardCharsets.UTF_8), "small", "scratch works again after a resize");

        final Scripted growing = new Scripted(1L);
        for (int i = 1; i <= 4; i++) {
            final int need = 5000 * i;
            growing.then(m -> m.answer(OK, new byte[need]));
        }
        final DirectException e = c.throwsA(DirectException.class, () -> growing.invokeSync(1, 1, null), "ever-growing reply");
        c.eq(e.statusCode(), INTERNAL, "ever-growing reply is an internal error");
        c.eq(growing.calls, 4, "three resizes, then give up");

        for (long bad : new long[] {0L, -1L, 1L << 31}) {
            final Scripted s = new Scripted(1L).then(m -> { m.length = bad; return TOO_SMALL; });
            c.eq(c.throwsA(DirectException.class, () -> s.invokeSync(1, 1, null), "size " + bad).statusCode(), INTERNAL, "size " + bad);
        }
        final Scripted lying = new Scripted(1L).then(m -> { m.length = 5000L; return OK; });
        c.eq(c.throwsA(DirectException.class, () -> lying.invokeSync(1, 1, null), "OK beyond the buffer").statusCode(),
                INTERNAL, "OK with more bytes than the buffer holds");
        final Scripted order = new Scripted(1L).then(m -> m.answer(OK, new byte[] {1, 0, 0, 0}));
        c.eq(order.invokeSyncDecoded(1, 1, null, ByteBuffer::getInt), 1, "decoders read little-endian");
        final Scripted empty = new Scripted(1L).then(m -> m.answer(OK, ""));
        c.eq(empty.invokeSync(1, 1, null).length, 0, "empty reply");
    }

    private static void errorsMap(Check c) {
        final int denied = HybridRuntime.HostStatus.PERMISSION_DENIED.code;
        final Scripted t = new Scripted(1L).then(m -> denied).then(m -> PENDING).then(m -> m.answer(MISMATCH, "v1 != v2"));
        final DirectException d = c.throwsA(DirectException.class, () -> t.invokeSync(1, 1, null), "denied");
        c.eq(d.statusCode(), denied, "a host status passes through");
        c.eq(d.getMessage(), "service call failed: status=" + denied, "error text names the status");
        c.eq(c.throwsA(DirectException.class, () -> t.invokeSync(1, 1, null), "pending").statusCode(), INTERNAL,
                "a synchronous call cannot be pending");
        c.eq(c.throwsA(DirectException.class, () -> t.invokeSync(1, 1, null), "mismatch").getMessage(), "v1 != v2",
                "a schema mismatch carries the runtime's text");
        final Scripted retry = new Scripted(1L).then(m -> { m.length = 9000L; return TOO_SMALL; })
                .then(m -> m.answer(MISMATCH, "after resize"));
        c.eq(c.throwsA(DirectException.class, () -> retry.invokeSync(1, 1, null), "mismatch on retry").getMessage(),
                "after resize", "also when the retry reports it");
        final byte[] cut = "naïve".getBytes(StandardCharsets.UTF_8);
        final Scripted torn = new Scripted(1L).then(m -> m.answer(MISMATCH, Arrays.copyOf(cut, 3)));
        c.eq(c.throwsA(DirectException.class, () -> torn.invokeSync(1, 1, null), "torn text").statusCode(),
                WireCodec.ModStatus.SCHEMA_MISMATCH.code, "cut UTF-8 does not hide the mismatch");
        c.throwsA(NullPointerException.class, () -> torn.invokeSyncDecoded(1, 1, null, null), "a decoder is required");
        c.eq(torn.calls, 1, "a missing decoder is rejected before the call");
        final Scripted decode = new Scripted(1L).then(m -> OK).then(m -> m.answer(OK, "next"));
        c.throwsA(IllegalStateException.class,
                () -> decode.invokeSyncDecoded(1, 1, null, b -> { throw new IllegalStateException("bad"); }), "decoder error");
        c.eq(decode.invokeSyncDecoded(1, 1, null, TEXT), "next", "the frame is free again after a decoder error");
        c.eq(decode.frames.size(), 1, "and is reused");
    }

    private static void schemas(Check c) {
        final byte[][] sent = new byte[1][];
        final Scripted t = new Scripted(1L).then(m -> { sent[0] = m.request; return m.answer(OK, ""); });
        t.verifySchema(9, 0x0807060504030201L, "svc");
        c.that(Arrays.equals(sent[0], new byte[] {1, 2, 3, 4, 5, 6, 7, 8, 's', 'v', 'c'}), "hash little-endian, then the name");
        t.verifySchema(9, 0x0807060504030201L, "svc");
        c.eq(t.calls, 1, "a verified schema is not asked again");
        t.then(m -> m.answer(MISMATCH, "drift")).then(m -> m.answer(MISMATCH, ""));
        final DirectException e = c.throwsA(DirectException.class, () -> t.verifySchema(9, 2L, null), "another hash is asked");
        c.eq(e.getMessage(), "drift", "mismatch text");
        c.eq(e.statusCode(), WireCodec.ModStatus.SCHEMA_MISMATCH.code, "mismatch status");
        c.eq(c.throwsA(DirectException.class, () -> t.verifySchema(9, 2L, null), "a mismatch is not cached").getMessage(),
                "service schema mismatch: status=" + MISMATCH, "text without a runtime message");
        t.then(m -> HybridRuntime.HostStatus.UNSUPPORTED.code).then(m -> m.answer(OK, ""));
        t.verifySchema(10, 1L, "unregistered");
        t.verifySchema(10, 1L, "unregistered");
        c.eq(t.calls, 5, "an unknown service passes but is asked again");
    }

    private static void nesting(Check c) {
        final Scripted t = new Scripted(1L);
        t.then(m -> {
            t.then(inner -> m == inner ? INTERNAL : inner.answer(OK, "inner"));
            final String nested = new String(t.invokeSync(1, 2, new byte[5000]), StandardCharsets.UTF_8);
            return m.answer(OK, new String(m.request, StandardCharsets.UTF_8) + "+" + nested);
        });
        final byte[] outer = "outer".getBytes(StandardCharsets.UTF_8);
        c.eq(t.invokeSyncDecoded(1, 1, outer, TEXT), "outer+inner", "a nested call has its own memory");
        t.then(m -> m.answer(OK, "a"));
        final String both = t.invokeSyncDecoded(1, 1, null, b -> {
            t.then(m -> m.answer(OK, "b"));
            return t.invokeSyncDecoded(1, 1, null, TEXT) + TEXT.decode(b);
        });
        c.eq(both, "ba", "a decoder may call again while it reads its reply");
        c.eq(t.frames.size(), 2, "one frame per nesting depth, reused");
    }

    private static void asyncCompletesOnce(Check c) {
        final Scripted t = new Scripted(1L).then(m -> m.answer(OK, "now"));
        final Seen now = new Seen();
        t.invokeAsyncDecoded(1, 1, null, TEXT, now).cancel();
        c.eq(now.results.toString(), "[0:now:null]", "inline result");
        c.eq(t.cancelled.size(), 0, "nothing to cancel after an inline result");

        final Seen throwing = new Seen();
        throwing.thrown = new IllegalStateException("callback");
        t.then(m -> m.answer(OK, "x"));
        c.throwsA(IllegalStateException.class, () -> t.invokeAsyncDecoded(1, 1, null, TEXT, throwing), "callback error surfaces");
        c.eq(throwing.results.toString(), "[0:x:null]", "a throwing callback is not called again");

        final Seen badDecode = new Seen();
        t.then(m -> m.answer(OK, "x"));
        t.invokeAsyncDecoded(1, 1, null, b -> { throw new DirectException(WireCodec.ModStatus.CODEC.code, "codec"); }, badDecode);
        c.eq(badDecode.results.toString(), "[0:null:codec]", "a decoder error is reported as such");
        final Seen badBig = new Seen();
        t.then(m -> m.answer(OK, new byte[5000])).then(m -> m.answer(OK, new byte[5000]));
        t.invokeAsyncDecoded(1, 1, null, b -> { throw new DirectException(WireCodec.ModStatus.CODEC.code, "codec"); }, badBig);
        c.eq(badBig.results.toString(), "[0:null:codec]", "also after a resize");

        final Seen failed = new Seen();
        t.then(m -> { m.length = 0L; return TOO_SMALL; }).then(m -> HybridRuntime.HostStatus.IO_ERROR.code);
        t.invokeAsyncDecoded(1, 1, null, TEXT, failed);
        t.invokeAsyncDecoded(1, 1, null, TEXT, failed);
        c.eq(failed.results.toString(), "[" + INTERNAL + ":null:null, " + HybridRuntime.HostStatus.IO_ERROR.code + ":null:null]",
                "inline failures complete with a status");

        final Seen late = new Seen();
        t.then(m -> { m.id = 77L; return PENDING; });
        t.invokeAsyncDecoded(1, 1, null, TEXT, late);
        c.eq(late.results.size(), 0, "pending");
        t.late.onComplete(77L, OK, ByteBuffer.wrap("late".getBytes(StandardCharsets.UTF_8)));
        t.late.onComplete(77L, OK, null);
        t.late.onComplete(77L, TOO_SMALL, null);
        c.eq(late.results.toString(), "[0:late:null, 0::null, " + INTERNAL + ":null:null]", "late results and statuses");

        final List<String> bytes = new ArrayList<>();
        t.then(m -> PENDING);
        t.invokeAsync(1, 1, null, (status, payload) -> bytes.add(status + ":" + payload.length));
        t.late.onComplete(1L, HybridRuntime.HostStatus.CANCELLED.code, null);
        c.eq(bytes.toString(), "[" + HybridRuntime.HostStatus.CANCELLED.code + ":0]", "a failed byte[] call gets an empty payload");
    }

    private static void cancelAndClose(Check c) {
        final Scripted t = new Scripted(5L).then(m -> { m.id = 3L; return PENDING; }).then(m -> { m.id = 4L; return PENDING; });
        final NvTransport.CancelHandle first = t.invokeAsyncDecoded(1, 1, null, TEXT, new Seen());
        final NvTransport.CancelHandle second = t.invokeAsyncDecoded(1, 1, null, TEXT, new Seen());
        first.cancel();
        t.close();
        t.close();
        second.cancel();
        c.eq(t.cancelled.toString(), "[3, 0]", "cancel one, close cancels the rest once, later handles do nothing");
        final Seen closed = new Seen();
        t.invokeAsyncDecoded(1, 1, null, TEXT, closed);
        c.eq(closed.results.toString(), "[" + HybridRuntime.HostStatus.CANCELLED.code + ":null:null]", "async after close");
        c.eq(c.throwsA(DirectException.class, () -> t.invokeSync(1, 1, null), "sync after close").statusCode(),
                WireCodec.ModStatus.CANCELLED.code, "sync after close");
        t.verifySchema(1, 1L, "x");
        c.eq(t.calls, 2, "a closed transport calls nothing");

        final Scripted racing = new Scripted(6L);
        racing.then(m -> { racing.close(); m.id = 8L; return PENDING; });
        racing.invokeAsyncDecoded(1, 1, null, TEXT, new Seen());
        c.eq(racing.cancelled.toString(), "[0, 8]", "a request accepted while closing is cancelled too");
        final Scripted untagged = new Scripted(0L);
        untagged.close();
        c.eq(untagged.cancelled.size(), 0, "tag 0 owns nothing to cancel");
    }

    private static void events(Check c) {
        final Scripted t = new Scripted(1L);
        final List<String> seen = new ArrayList<>();
        final int retained = io.github.nativeview.host.generated.NvAbi.DIRECT_EVENT_FLAG_RETAINED;
        t.dispatchEvent(1, 5, retained, ByteBuffer.wrap(new byte[] {9}));
        final NvTransport.EventSubscription bad = t.subscribeEvents(1, (id, flags, p) -> { throw new IllegalStateException(); });
        final NvTransport.EventSubscription sub =
                t.subscribeEventsDecoded(1, (id, flags, p) -> seen.add(id + ":" + (p.remaining() == 4 ? p.getInt() : -p.remaining())));
        t.dispatchEvent(1, 7, 0, ByteBuffer.wrap(new byte[] {1, 0, 0, 0}));
        t.dispatchEvent(2, 8, 0, null);
        t.dispatchEvent(1, 9, 0, null);
        c.eq(seen.toString(), "[7:1, 9:0]", "little-endian, by service, nothing kept from before the first subscriber");
        t.dispatchEvent(1, 6, retained, ByteBuffer.wrap(new byte[] {2, 0, 0, 0}));
        t.subscribeEventsDecoded(1, (id, flags, p) -> seen.add("replay " + id + ":" + p.getInt()));
        c.eq(seen.toString(), "[7:1, 9:0, 6:2, replay 6:2]", "a retained event is replayed little-endian");
        bad.close();
        sub.close();
        t.close();
        c.eq(t.installs.toString(), "[true, false]", "the native callback is installed once and cleared on close");
    }

    /** A transport that only knows byte arrays (a test double) hands out little-endian views, too. */
    private static void byteArrayTransports(Check c) {
        final byte[] two = {2, 0, 0, 0};
        final NvTransport t = new NvTransport() {
            @Override public byte[] invokeSync(int serviceId, int methodId, byte[] request) { return two; }
            @Override public CancelHandle invokeAsync(int serviceId, int methodId, byte[] request, Completion onComplete) {
                onComplete.onComplete(OK, two);
                return () -> {};
            }
            @Override public EventSubscription subscribeEvents(int serviceId, EventListener listener) {
                listener.onEvent(1, 0, two);
                return () -> {};
            }
        };
        final List<Integer> seen = new ArrayList<>();
        seen.add(t.<Integer>invokeSyncDecoded(1, 1, null, ByteBuffer::getInt));
        t.<Integer>invokeAsyncDecoded(1, 1, null, ByteBuffer::getInt, (status, value, error) -> seen.add(value));
        t.subscribeEventsDecoded(1, (id, flags, p) -> seen.add(p.getInt()));
        c.eq(seen.toString(), "[2, 2, 2]", "replies, late results, and events are little-endian");
    }

    private static void syncCallsAllocateNothing(Check c) {
        if (!Alloc.supported()) return;
        final class Fixed extends NativeTransport {
            Fixed() { super(1L); }
            @Override Frame newFrame() {
                return new Frame() {
                    final ByteBuffer memory = ByteBuffer.allocateDirect(SCRATCH_BYTES).order(ByteOrder.LITTLE_ENDIAN);
                    @Override void putRequest(byte[] b) { memory.clear(); memory.put(b); }
                    @Override void reserveReply(int bytes) {}
                    @Override int replyCapacity() { return memory.capacity(); }
                    @Override long replyLength() { return 4L; }
                    @Override ByteBuffer reply(int n) { memory.clear(); memory.limit(n); return memory; }
                    @Override long requestId() { return 0L; }
                    @Override void recycle() {}
                };
            }
            @Override int invoke(int s, int m, Frame f) { return OK; }
            @Override int invokeAsync(int s, int m, Frame f, NativeRuntime.HostInvokeCompletion d) { return OK; }
            @Override void cancel(long id) {}
            @Override void setEventCallback(boolean installed) {}
        }
        final Fixed t = new Fixed();
        final byte[] request = {1, 2, 3, 4};
        final int[] sum = new int[1];
        final NvTransport.BufferDecoder<Boolean> read = b -> { sum[0] += b.getInt(0); return Boolean.TRUE; };
        final NvTransport.BufferDecoder<Boolean> nested = b -> t.invokeSyncDecoded(1, 1, request, read);
        for (int i = 0; i < 2000; i++) t.invokeSyncDecoded(1, 1, request, nested);
        final long bytes = Alloc.bytes(() -> {
            for (int i = 0; i < 1000; i++) t.invokeSyncDecoded(1, 1, request, nested);
        });
        c.eq(bytes, 0, "steady synchronous calls, nested ones too, allocate nothing");
        c.that(sum[0] != 0, "replies were read");
    }
}
