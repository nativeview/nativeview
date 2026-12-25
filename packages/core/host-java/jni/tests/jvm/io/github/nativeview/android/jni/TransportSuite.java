package io.github.nativeview.android.jni;

import io.github.nativeview.host.DirectException;
import io.github.nativeview.host.HybridRuntime;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.NvTransport;
import io.github.nativeview.host.WireCodec;

import java.io.Closeable;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.LongFunction;

/**
 * Live checks every native {@link NvTransport} binding passes against {@code libnv_runtime}: the JNI
 * one ({@link JniTransportTest}) and, on JDK 22+, the FFM one ({@code FfmNvTransportTest}).
 */
public final class TransportSuite<T extends NvTransport & Closeable> {
    private static final int SVC = 0x5210;
    private static final int ECHO = 1;
    private static final int PEND = 2;
    private static final int DENY = 3;
    private static final int CALL_BACK = 4;
    private static final int GROW = 5;
    private static final int UNKNOWN_SVC = 0x5299;
    private static final long TAG = 101L;

    private final long handle;
    private final LongFunction<T> open;
    private final AtomicLong pendingId = new AtomicLong();
    private final AtomicReference<NvTransport> nested = new AtomicReference<>();
    private final AtomicInteger growCalls = new AtomicInteger();

    /** {@code open} creates a transport of the runtime {@code handle} with the given owner tag. */
    public TransportSuite(long handle, LongFunction<T> open) {
        this.handle = handle;
        this.open = open;
    }

    private static void check(boolean ok, String what) {
        if (!ok) throw new AssertionError(what);
    }

    private static byte[] bytes(int n) {
        final byte[] out = new byte[n];
        for (int i = 0; i < n; i++) out[i] = (byte) (i * 31 + 7);
        return out;
    }

    private static byte[] utf8(String s) {
        return s.getBytes(StandardCharsets.UTF_8);
    }

    /** The app side: writes straight into the reply buffer, so it allocates nothing itself. */
    private final class Backend implements NativeRuntime.HostDirectCallbackBridge {
        @Override
        public int invokeDirect(int service, int method, long requestId, ByteBuffer request, ByteBuffer out, int[] outLen) {
            if (service != SVC) return HybridRuntime.HostStatus.UNSUPPORTED.code;
            switch (method) {
                case ECHO:
                    return echo(request, request.remaining(), out, outLen);
                case PEND:
                    pendingId.set(requestId);
                    return HybridRuntime.HostStatus.PENDING.code;
                case DENY:
                    return HybridRuntime.HostStatus.PERMISSION_DENIED.code;
                case CALL_BACK: {
                    // The outer request must survive a nested call that needs more than the scratch size.
                    final byte[] big = bytes(5000);
                    check(Arrays.equals(nested.get().invokeSync(SVC, ECHO, big), big), "nested 5000 byte echo");
                    return echo(request, request.remaining(), out, outLen);
                }
                case GROW:
                    outLen[0] = 5000 * growCalls.incrementAndGet();
                    return HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code;
                default:
                    return HybridRuntime.HostStatus.UNSUPPORTED.code;
            }
        }

        private int echo(ByteBuffer request, int n, ByteBuffer out, int[] outLen) {
            outLen[0] = n;
            if (n > out.capacity()) return HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code;
            for (int i = 0; i < n; i++) out.put(i, request.get(i));
            return HybridRuntime.HostStatus.OK.code;
        }

        @Override
        public int publishChannelDirect(int channelId, int flags, ByteBuffer payload) {
            return HybridRuntime.HostStatus.OK.code;
        }
    }

    /** Runs every check; throws on the first failure. */
    public void run() throws Exception {
        try (T tx = install()) {
            syncCalls(tx);
            asyncCalls(tx);
            ownerTags(tx);
            events(tx);
            eventStress(tx);
            cancelRaces(tx);
            droppedTransport();
            allocations(tx);
        } finally {
            NativeRuntime.setHostCallbackBridge(handle, null);
        }
        closed();
    }

    private T install() {
        check(NativeRuntime.setHostCallbackBridge(handle, new Backend()) == 0, "install the host bridge");
        final T tx = open.apply(TAG);
        nested.set(tx);
        return tx;
    }

    private static int statusOf(Runnable call) {
        try {
            call.run();
        } catch (DirectException e) {
            return e.statusCode();
        }
        throw new AssertionError("the call did not fail");
    }

    private void syncCalls(T tx) {
        // Around the 4096 byte scratch size, for the request and the reply.
        for (int n : new int[] {0, 1, 15, 1024, 4095, 4096, 4097, 16 * 1024, 1 << 20}) {
            check(Arrays.equals(tx.invokeSync(SVC, ECHO, bytes(n)), bytes(n)), "echo of " + n + " bytes");
        }
        check(tx.invokeSync(SVC, ECHO, null).length == 0, "a null request is empty");
        check(statusOf(() -> tx.invokeSync(SVC, DENY, bytes(3))) == HybridRuntime.HostStatus.PERMISSION_DENIED.code, "denied");
        check(statusOf(() -> tx.invokeSync(UNKNOWN_SVC, 1, null)) == HybridRuntime.HostStatus.UNSUPPORTED.code, "unknown service");
        check(statusOf(() -> tx.invokeSync(SVC, GROW, null)) == HybridRuntime.HostStatus.INTERNAL_ERROR.code, "growing reply");
        check(growCalls.get() == 4, "three resizes, got " + growCalls.get() + " calls");
        final byte[] outer = utf8("outer request survives");
        check(Arrays.equals(tx.invokeSync(SVC, CALL_BACK, outer), outer), "a nested call leaves the outer request alone");
        final byte[] one = {1, 0, 0, 0};
        check(tx.<Integer>invokeSyncDecoded(SVC, ECHO, one, ByteBuffer::getInt) == 1, "replies are little-endian");
        check("text".equals(tx.<String>invokeSyncDecoded(SVC, ECHO, utf8("text"), WireCodec::decodeRawStr)), "decoded in place");
        try {
            tx.verifySchema(UNKNOWN_SVC, 1L, "unregistered");
            throw new AssertionError("a service id that does not belong to its name is accepted");
        } catch (DirectException e) {
            check(e.statusCode() == HybridRuntime.HostStatus.SCHEMA_MISMATCH.code, "schema mismatch status");
            check(e.getMessage().contains("'unregistered'"), "the runtime's own text: " + e.getMessage());
        }
    }

    private void complete(long id, byte[] payload) throws InterruptedException {
        final Thread worker = new Thread(() -> NativeRuntime.completeHostRequest(handle, id, 0, payload));
        worker.start();
        worker.join(5_000);
    }

    private void asyncCalls(T tx) throws Exception {
        final CountDownLatch done = new CountDownLatch(1);
        final AtomicReference<byte[]> payload = new AtomicReference<>();
        final AtomicInteger status = new AtomicInteger(-999);
        final NvTransport.CancelHandle late = tx.invokeAsync(SVC, PEND, bytes(15), (st, p) -> {
            status.set(st);
            payload.set(p);
            done.countDown();
        });
        check(pendingId.get() != 0L, "a pending call has an id");
        complete(pendingId.get(), utf8("late"));
        check(done.await(5, TimeUnit.SECONDS), "completion arrives from another thread");
        check(status.get() == 0 && Arrays.equals(payload.get(), utf8("late")), "with its payload");
        late.cancel();

        final AtomicInteger order = new AtomicInteger();
        tx.<Integer>invokeAsyncDecoded(SVC, PEND, null, ByteBuffer::getInt, (st, value, error) -> order.set(value));
        complete(pendingId.get(), new byte[] {2, 0, 0, 0});
        check(order.get() == 2, "late results are little-endian");

        final AtomicInteger inline = new AtomicInteger();
        tx.<byte[]>invokeAsyncDecoded(SVC, ECHO, bytes(9000), WireCodec::copyRemaining, (st, value, error) -> {
            check(st == 0 && error == null && Arrays.equals(value, bytes(9000)), "inline async result above the scratch size");
            inline.incrementAndGet();
        });
        tx.invokeAsync(SVC, DENY, null, (st, p) -> {
            check(st == HybridRuntime.HostStatus.PERMISSION_DENIED.code && p.length == 0, "inline async failure");
            inline.incrementAndGet();
        });
        check(inline.get() == 2, "inline results complete before the call returns");

        // A callback that throws on a native thread is reported, not fatal, and not repeated.
        final AtomicInteger thrown = new AtomicInteger();
        final java.io.PrintStream err = System.err;
        System.setErr(new java.io.PrintStream(new java.io.ByteArrayOutputStream(), true));
        try {
            tx.invokeAsync(SVC, PEND, null, (st, p) -> {
                thrown.incrementAndGet();
                throw new IllegalStateException("expected: callback failure");
            });
            complete(pendingId.get(), utf8("x"));
        } finally {
            System.setErr(err);
        }
        check(thrown.get() == 1, "a throwing callback runs once, ran " + thrown.get());
        check(tx.invokeSync(SVC, ECHO, bytes(8)).length == 8, "and the transport still works");
    }

    private void ownerTags(T tx) throws Exception {
        final AtomicInteger mine = new AtomicInteger(-999);
        final AtomicInteger other = new AtomicInteger(-999);
        try (T second = open.apply(TAG + 1)) {
            final NvTransport.CancelHandle cancel = tx.invokeAsync(SVC, PEND, bytes(15), (st, p) -> mine.set(st));
            second.invokeAsync(SVC, PEND, bytes(15), (st, p) -> other.set(st));
            cancel.cancel();
            check(mine.get() == HybridRuntime.HostStatus.CANCELLED.code, "cancel one request");
            check(other.get() == -999, "another transport's request stays");
        }
        check(other.get() == HybridRuntime.HostStatus.CANCELLED.code, "close cancels the transport's own requests");
    }

    private void events(T tx) {
        final List<String> received = new ArrayList<>();
        final NvTransport.EventSubscription bad = tx.subscribeEvents(SVC, (id, flags, p) -> {
            throw new IllegalStateException("expected: listener failure");
        });
        final NvTransport.EventSubscription sub =
                tx.subscribeEvents(SVC, (id, flags, p) -> received.add(id + ":" + new String(p, StandardCharsets.UTF_8)));
        final NvTransport.EventSubscription view =
                tx.subscribeEventsDecoded(SVC, (id, flags, p) -> received.add("view " + id + ":" + WireCodec.decodeRawStr(p)));
        NativeRuntime.pushHostEvent(handle, SVC, 7, utf8("hello"));
        NativeRuntime.pushHostEvent(handle, SVC, 8, new byte[0]);
        NativeRuntime.pushHostEvent(handle, SVC + 1, 9, utf8("other service"));
        check(received.toString().equals("[7:hello, view 7:hello, 8:, view 8:]"), "events: " + received);
        bad.close();
        sub.close();
        view.close();
        NativeRuntime.pushHostEvent(handle, SVC, 10, utf8("after the last unsubscribe"));
        check(received.size() == 4, "no event after unsubscribe");
    }

    private void eventStress(T tx) throws Exception {
        final AtomicBoolean stop = new AtomicBoolean();
        final AtomicInteger hits = new AtomicInteger();
        final byte[] payload = utf8("stress");
        final NvTransport.EventSubscription steady = tx.subscribeEvents(SVC, (id, flags, p) -> hits.incrementAndGet());
        final Thread emitter = new Thread(() -> {
            while (!stop.get()) NativeRuntime.pushHostEvent(handle, SVC, 11, payload);
        });
        emitter.start();
        final Thread[] workers = new Thread[4];
        for (int w = 0; w < workers.length; w++) {
            workers[w] = new Thread(() -> {
                for (int i = 0; i < 60; i++) {
                    final NvTransport.EventSubscription s = tx.subscribeEvents(SVC, (id, flags, p) -> hits.incrementAndGet());
                    Thread.yield();
                    s.close();
                }
            });
            workers[w].start();
        }
        for (Thread w : workers) w.join(10_000);
        stop.set(true);
        emitter.join(10_000);
        steady.close();
        check(hits.get() > 0, "events arrive while others subscribe and unsubscribe");
    }

    private void cancelRaces(T tx) throws Exception {
        final byte[] reply = utf8("reply");
        for (int i = 0; i < 200; i++) {
            final AtomicInteger fires = new AtomicInteger();
            final CountDownLatch done = new CountDownLatch(1);
            final NvTransport.CancelHandle handleOfCall = tx.invokeAsync(SVC, PEND, bytes(15), (st, p) -> {
                fires.incrementAndGet();
                done.countDown();
            });
            final long id = pendingId.get();
            final Thread completer = new Thread(() -> NativeRuntime.completeHostRequest(handle, id, 0, reply));
            final Thread canceller = new Thread(handleOfCall::cancel);
            completer.start();
            canceller.start();
            completer.join(5_000);
            canceller.join(5_000);
            check(done.await(5, TimeUnit.SECONDS), "cancel or completion ends the call");
            check(fires.get() == 1, "exactly one completion, got " + fires.get());
        }
        final AtomicBoolean stop = new AtomicBoolean();
        final Thread bulk = new Thread(() -> {
            while (!stop.get()) NativeRuntime.cancelHostRequest(handle, TAG, 0L);
        });
        bulk.start();
        for (int i = 0; i < 200; i++) {
            check(Arrays.equals(tx.invokeSync(SVC, ECHO, bytes(15)), bytes(15)), "synchronous calls ignore a bulk cancel");
        }
        stop.set(true);
        bulk.join(5_000);
    }

    /** Calls and subscriptions that are due keep working after the app forgets the transport. */
    private void droppedTransport() throws Exception {
        final AtomicInteger status = new AtomicInteger(-999);
        final AtomicInteger seen = new AtomicInteger();
        final java.lang.ref.WeakReference<T> dropped = startAndForget(status, seen);
        for (int i = 0; i < 20; i++) {
            System.gc();
            System.runFinalization();
            // Reuses the memory a freed callback would have occupied.
            check(open.apply(TAG + 3 + i).invokeSync(SVC, ECHO, bytes(8)).length == 8, "another transport works");
        }
        complete(pendingId.get(), utf8("x"));
        check(status.get() == 0, "the pending call completes");
        NativeRuntime.pushHostEvent(handle, SVC, 12, utf8("still here"));
        check(seen.get() == 1, "the subscription still delivers");
        final T alive = dropped.get();
        check(alive != null, "a subscribed transport stays alive");
        alive.close();
    }

    private java.lang.ref.WeakReference<T> startAndForget(AtomicInteger status, AtomicInteger seen) {
        final T forgotten = open.apply(TAG + 2);
        forgotten.subscribeEvents(SVC, (id, flags, p) -> seen.incrementAndGet());
        forgotten.invokeAsync(SVC, PEND, bytes(15), (st, p) -> status.set(st));
        return new java.lang.ref.WeakReference<>(forgotten);
    }

    private void allocations(T tx) {
        final byte[] request = bytes(64);
        final NvTransport.BufferDecoder<Boolean> read = b -> b.remaining() == 64 && b.get(0) == 7 ? Boolean.TRUE : Boolean.FALSE;
        final Runnable calls = () -> {
            for (int i = 0; i < 200; i++) check(tx.invokeSyncDecoded(SVC, ECHO, request, read), "64 byte echo");
        };
        // Until the JIT has compiled the call: FFM's interpreted path boxes its arguments.
        for (int i = 0; i < 200; i++) calls.run();
        final long cpp = NativeAllocCounter.cppAllocs(calls);
        check(cpp == 0L, "200 synchronous calls allocate no C++ block, got " + cpp);
        if (NativeAllocCounter.jvmSupported()) {
            final long jvm = NativeAllocCounter.jvmBytes(calls);
            check(jvm == 0L, "200 synchronous calls allocate no JVM byte, got " + jvm);
        }
    }

    private void closed() throws Exception {
        final T tx = open.apply(TAG);
        tx.close();
        tx.close();
        check(statusOf(() -> tx.invokeSync(SVC, ECHO, null)) == HybridRuntime.HostStatus.CANCELLED.code, "sync after close");
        final AtomicInteger status = new AtomicInteger(-999);
        tx.invokeAsync(SVC, ECHO, null, (st, p) -> status.set(st));
        check(status.get() == HybridRuntime.HostStatus.CANCELLED.code, "async after close");
    }

    /** Prints the median latency and the JVM bytes of synchronous calls, for before/after comparisons. */
    public void bench(String name) throws Exception {
        try (T tx = install()) {
            for (int size : new int[] {0, 64, 4096, 65536}) {
                final byte[] request = bytes(size);
                final NvTransport.BufferDecoder<Boolean> read = b -> b.order() == ByteOrder.LITTLE_ENDIAN;
                final int batch = size > 4096 ? 200 : 5_000;
                final Runnable calls = () -> {
                    for (int i = 0; i < batch; i++) tx.invokeSyncDecoded(SVC, ECHO, request, read);
                };
                for (int i = 0; i < 20; i++) calls.run();
                final long[] ns = new long[31];
                for (int i = 0; i < ns.length; i++) {
                    final long t0 = System.nanoTime();
                    calls.run();
                    ns[i] = (System.nanoTime() - t0) / batch;
                }
                Arrays.sort(ns);
                System.out.printf("%s %d B: %d ns/call, %d JVM B/call%n",
                        name, size, ns[ns.length / 2], NativeAllocCounter.jvmBytes(calls) / batch);
            }
        } finally {
            NativeRuntime.setHostCallbackBridge(handle, null);
        }
    }
}
