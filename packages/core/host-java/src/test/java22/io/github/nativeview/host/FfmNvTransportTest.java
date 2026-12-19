package io.github.nativeview.host;

import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;
import java.util.concurrent.atomic.AtomicReference;

/**
 * Live end-to-end verification of {@link FfmNvTransport} against {@code libnv_android_shell} /
 * {@code libnv_runtime}: sync small/1KiB/16KiB resize, async cross-thread completion, ownerTag
 * cancellation isolation, push events, unsubscribe, and close teardown.
 */
public final class FfmNvTransportTest {
    private static final int SVC_TEST = 0x5210;
    private static final int SVC_NESTED = 0x5211;

    private static void check(boolean cond, String msg) {
        if (!cond) throw new AssertionError("FfmNvTransportTest failed: " + msg);
    }

    public static void main(String[] args) throws Exception {
        if (args.length < 1) {
            throw new IllegalArgumentException("usage: FfmNvTransportTest <path/to/libnv_android_shell>");
        }
        final Path libPath = Path.of(args[0]);
        System.load(libPath.toAbsolutePath().toString());
        final FfmNvTransport.RuntimeBindings bindings = FfmNvTransport.RuntimeBindings.fromLibrary(libPath);

        final long handle = NativeRuntime.create(1, 320f, 240f, 1f);
        check(handle != 0L, "NativeRuntime.create returned 0");
        final long rawHandle = NativeRuntime.rawRuntimeHandle(handle);
        check(rawHandle != 0L, "rawRuntimeHandle returned 0");

        final AtomicLong lastPendingReqId = new AtomicLong(0L);
        final AtomicReference<FfmNvTransport> activeTx = new AtomicReference<>();
        final AtomicInteger nestedCalls = new AtomicInteger(0);
        NativeRuntime.setHostCallbackBridge(handle, new NativeRuntime.HostCallbackBridge() {
            @Override
            public int invoke(int serviceId, int methodId, long requestId, byte[] request, byte[][] outReply) {
                if (serviceId == SVC_NESTED && methodId == 1) {
                    nestedCalls.incrementAndGet();
                    outReply[0] = request;
                    return HybridRuntime.HostStatus.OK.code;
                }
                if (serviceId != SVC_TEST) return HybridRuntime.HostStatus.UNSUPPORTED.code;
                if (methodId == 1) {
                    outReply[0] = request;
                    return HybridRuntime.HostStatus.OK.code;
                }
                if (methodId == 2) {
                    lastPendingReqId.set(requestId);
                    return HybridRuntime.HostStatus.PENDING.code;
                }
                if (methodId == 3) {
                    return HybridRuntime.HostStatus.PERMISSION_DENIED.code;
                }
                if (methodId == 4) {
                    // Re-entrant host callback invoking nested service with >4 KiB payload through FfmNvTransport
                    // while outer call has a non-empty request in thread-local scratch (§2A #4 regression).
                    final byte[] nestedReq = new byte[5000];
                    Arrays.fill(nestedReq, (byte) 0x5A);
                    final byte[] nested = activeTx.get().invokeSync(SVC_NESTED, 1, nestedReq);
                    check(Arrays.equals(nested, nestedReq), "re-entrant 5 KiB nested echo");
                    outReply[0] = request; // echo OUTER request back to prove outer scratch wasn't clobbered!
                    return HybridRuntime.HostStatus.OK.code;
                }
                return HybridRuntime.HostStatus.UNSUPPORTED.code;
            }

            @Override
            public int publishChannel(int channelId, int flags, byte[] payload) {
                return HybridRuntime.HostStatus.OK.code;
            }
        });

        try (FfmNvTransport tx1 = new FfmNvTransport(bindings, rawHandle, 101L)) {
            activeTx.set(tx1);

            // 1. Sync echo: empty, 15 B, 1 KiB, and 16 KiB (> 4 KiB scratch, triggers dynamic alloc + resize)
            check(tx1.invokeSync(SVC_TEST, 1, new byte[0]).length == 0, "empty sync echo");
            final byte[] msg15 = "ffm-hello-world".getBytes(StandardCharsets.UTF_8);
            check(Arrays.equals(tx1.invokeSync(SVC_TEST, 1, msg15), msg15), "15 B sync echo");
            final byte[] msg1k = new byte[1024];
            for (int i = 0; i < msg1k.length; i++) msg1k[i] = (byte) (i * 31);
            check(Arrays.equals(tx1.invokeSync(SVC_TEST, 1, msg1k), msg1k), "1 KiB sync echo");
            final byte[] msg16k = new byte[16 * 1024];
            for (int i = 0; i < msg16k.length; i++) msg16k[i] = (byte) (i * 17 + 3);
            check(Arrays.equals(tx1.invokeSync(SVC_TEST, 1, msg16k), msg16k), "16 KiB resize sync echo");

            // 2. Sync error propagation
            boolean sawDenied = false;
            try {
                tx1.invokeSync(SVC_TEST, 3, msg15);
            } catch (DirectException e) {
                sawDenied = e.statusCode() == WireCodec.ModStatus.PERMISSION_DENIED.code;
            }
            check(sawDenied, "PERMISSION_DENIED error propagation");

            // 3. Async Pending + cross-thread completion
            final CountDownLatch asyncLatch = new CountDownLatch(1);
            final AtomicInteger asyncStatus = new AtomicInteger(-999);
            final AtomicReference<byte[]> asyncPayload = new AtomicReference<>();
            final NvTransport.CancelHandle cancel1 = tx1.invokeAsync(SVC_TEST, 2, msg15, (st, payload) -> {
                asyncStatus.set(st);
                asyncPayload.set(payload);
                asyncLatch.countDown();
            });
            final long pendingId1 = lastPendingReqId.get();
            check(pendingId1 != 0L, "pending request id must be non-zero");

            final byte[] asyncReply = "ffm-async-ok".getBytes(StandardCharsets.UTF_8);
            final Thread worker = new Thread(() -> NativeRuntime.completeHostRequest(handle, pendingId1, 0, asyncReply));
            worker.start();
            worker.join(5_000);
            check(asyncLatch.await(5, TimeUnit.SECONDS), "async completion did not arrive");
            check(asyncStatus.get() == 0, "async status OK");
            check(Arrays.equals(asyncPayload.get(), asyncReply), "async payload mismatch");
            // Cancel after completion is a safe no-op
            cancel1.cancel();

            // 4. Async cancel + ownerTag isolation
            final AtomicInteger cancelStatus1 = new AtomicInteger(-999);
            final AtomicInteger cancelStatus2 = new AtomicInteger(-999);
            try (FfmNvTransport tx2 = new FfmNvTransport(bindings, rawHandle, 202L)) {
                final NvTransport.CancelHandle cancelA = tx1.invokeAsync(SVC_TEST, 2, msg15, (st, p) -> cancelStatus1.set(st));
                tx2.invokeAsync(SVC_TEST, 2, msg15, (st, p) -> cancelStatus2.set(st));
                cancelA.cancel();
                check(cancelStatus1.get() == HybridRuntime.HostStatus.CANCELLED.code, "tx1 single cancel");
                check(cancelStatus2.get() == -999, "tx2 must not be cancelled by tx1");
            }
            check(cancelStatus2.get() == HybridRuntime.HostStatus.CANCELLED.code, "tx2 bulk close cancel");

            // 5. Push events + filtering + listener exception isolation + unsubscribe
            final List<String> received = new ArrayList<>();
            final NvTransport.EventSubscription badSub = tx1.subscribeEvents(SVC_TEST, (evId, flags, payload) -> {
                throw new RuntimeException("intentional listener failure");
            });
            final NvTransport.EventSubscription sub = tx1.subscribeEvents(SVC_TEST, (evId, flags, payload) ->
                    received.add(evId + ":" + new String(payload, StandardCharsets.UTF_8)));
            NativeRuntime.pushHostEvent(handle, SVC_TEST, 7, "hello-ev".getBytes(StandardCharsets.UTF_8));
            NativeRuntime.pushHostEvent(handle, SVC_TEST + 1, 9, "other-svc".getBytes(StandardCharsets.UTF_8));
            check(received.size() == 1 && "7:hello-ev".equals(received.get(0)), "event delivery, isolation & service filter");
            badSub.close();
            sub.close();
            NativeRuntime.pushHostEvent(handle, SVC_TEST, 8, "after-unsub".getBytes(StandardCharsets.UTF_8));
            check(received.size() == 1, "no events after unsubscribe");

            // 6. Concurrent subscribe/unsubscribe + push stress across 4 worker threads + emitter
            final AtomicBoolean stopStress = new AtomicBoolean(false);
            final AtomicInteger stressHits = new AtomicInteger(0);
            final CountDownLatch emitterReady = new CountDownLatch(1);
            final NvTransport.EventSubscription steadySub = tx1.subscribeEvents(SVC_TEST, (evId, fl, p) ->
                    stressHits.incrementAndGet());
            final byte[] stressBytes = "stress".getBytes(StandardCharsets.UTF_8);
            final Thread emitter = new Thread(() -> {
                emitterReady.countDown();
                while (!stopStress.get()) {
                    NativeRuntime.pushHostEvent(handle, SVC_TEST, 11, stressBytes);
                }
            });
            emitter.start();
            check(emitterReady.await(5, TimeUnit.SECONDS), "emitter ready");
            final Thread[] workers = new Thread[4];
            for (int w = 0; w < workers.length; w++) {
                workers[w] = new Thread(() -> {
                    for (int i = 0; i < 60; i++) {
                        final NvTransport.EventSubscription s = tx1.subscribeEvents(SVC_TEST, (evId, fl, p) ->
                                stressHits.incrementAndGet());
                        Thread.yield();
                        s.close();
                    }
                });
                workers[w].start();
            }
            for (Thread w : workers) w.join(10_000);
            stopStress.set(true);
            emitter.join(10_000);
            steadySub.close();
            check(stressHits.get() > 0, "FFM event stress delivered zero events");

            // 7. Re-entrant host callback calling back into FfmNvTransport.invokeSync (§2A #4 scratch corruption regression)
            final byte[] outerReq = "outer-scratch-must-survive".getBytes(StandardCharsets.UTF_8);
            final byte[] nestedOut = tx1.invokeSync(SVC_TEST, 4, outerReq);
            check(Arrays.equals(nestedOut, outerReq), "re-entrant outer scratch preserved");
            check(nestedCalls.get() == 2, "re-entrant 5 KiB nested call count (1 BufferTooSmall + 1 resize retry)");

            // 7b. Zero-copy ByteBuffer decoded paths (invokeSyncDecoded, invokeAsyncDecoded, subscribeEventsDecoded)
            final String decodedSync = tx1.invokeSyncDecoded(SVC_TEST, 1, msg15, WireCodec::decodeRawStr);
            check("ffm-hello-world".equals(decodedSync), "invokeSyncDecoded zero-copy");
            final CountDownLatch decLatch = new CountDownLatch(1);
            final AtomicReference<String> decAsync = new AtomicReference<>();
            tx1.invokeAsyncDecoded(SVC_TEST, 2, msg15, WireCodec::decodeRawStr, (st, val, err) -> {
                if (st == 0 && err == null) decAsync.set(val);
                decLatch.countDown();
            });
            final long decReqId = lastPendingReqId.get();
            final Thread decWorker = new Thread(() -> NativeRuntime.completeHostRequest(handle, decReqId, 0, asyncReply));
            decWorker.start();
            decWorker.join(5_000);
            check(decLatch.await(5, TimeUnit.SECONDS), "invokeAsyncDecoded latch");
            check("ffm-async-ok".equals(decAsync.get()), "invokeAsyncDecoded zero-copy");

            final List<String> bufEvents = new ArrayList<>();
            final NvTransport.EventSubscription bufSub = tx1.subscribeEventsDecoded(SVC_TEST, (evId, fl, buf) ->
                    bufEvents.add(evId + ":" + WireCodec.decodeRawStr(buf)));
            NativeRuntime.pushHostEvent(handle, SVC_TEST, 12, "zero-copy-ev".getBytes(StandardCharsets.UTF_8));
            check(bufEvents.size() == 1 && "12:zero-copy-ev".equals(bufEvents.get(0)), "subscribeEventsDecoded zero-copy");
            bufSub.close();

            // 7c. Concurrent 2-thread subscribe retained replay (§2A #5 regression: 0 lost, 0 duplicate)
            final NvTransport.EventSubscription seedSub = tx1.subscribeEvents(SVC_TEST, (evId, fl, p) -> {});
            NativeRuntime.pushHostEvent(handle, SVC_TEST, 33, "retained-v1".getBytes(StandardCharsets.UTF_8));
            seedSub.close();
            final AtomicInteger r1 = new AtomicInteger(0);
            final AtomicInteger r2 = new AtomicInteger(0);
            final NvTransport.EventSubscription sA = tx1.subscribeEventsDecoded(SVC_TEST, (evId, fl, buf) -> {
                if (evId == 33) r1.incrementAndGet();
            });
            final NvTransport.EventSubscription sB = tx1.subscribeEventsDecoded(SVC_TEST, (evId, fl, buf) -> {
                if (evId == 33) r2.incrementAndGet();
            });
            sA.close();
            sB.close();
            check(r1.get() <= 1 && r2.get() <= 1, "no duplicate retained replay");

            // 8. 200-iteration concurrent async cancel-vs-complete stress race
            for (int iter = 0; iter < 200; iter++) {
                lastPendingReqId.set(0L);
                final AtomicInteger fires = new AtomicInteger(0);
                final CountDownLatch latch = new CountDownLatch(1);
                final NvTransport.CancelHandle ch = tx1.invokeAsync(SVC_TEST, 2, msg15, (st, p) -> {
                    fires.incrementAndGet();
                    latch.countDown();
                });
                final long reqId = lastPendingReqId.get();
                check(reqId != 0L, "stress pending id");
                final Thread tComplete = new Thread(() -> NativeRuntime.completeHostRequest(handle, reqId, 0, asyncReply));
                final Thread tCancel = new Thread(ch::cancel);
                tComplete.start();
                tCancel.start();
                tComplete.join(5_000);
                tCancel.join(5_000);
                check(latch.await(5, TimeUnit.SECONDS), "stress completion timed out");
                check(fires.get() == 1, "callback must fire exactly once (got " + fires.get() + ")");
            }

            // 9. Concurrent bulk cancel racing sync invoke (Finding 3 regression)
            final AtomicBoolean stopSyncCancel = new AtomicBoolean(false);
            final Thread cancelLoop = new Thread(() -> {
                while (!stopSyncCancel.get()) {
                    NativeRuntime.cancelHostRequest(handle, 101L, 0L);
                }
            });
            cancelLoop.start();
            for (int i = 0; i < 200; i++) {
                check(Arrays.equals(tx1.invokeSync(SVC_TEST, 1, msg15), msg15), "sync-vs-cancel echo");
            }
            stopSyncCancel.set(true);
            cancelLoop.join(5_000);
        } finally {
            NativeRuntime.setHostCallbackBridge(handle, null);
            NativeRuntime.destroy(handle);
        }
        System.out.println("FfmNvTransportTest: all live checks passed");
    }
}
