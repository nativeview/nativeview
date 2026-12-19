package io.github.nativeview.android.jni;

import io.github.nativeview.host.BinReader;
import io.github.nativeview.host.BinWriter;
import io.github.nativeview.host.EventRingReader;
import io.github.nativeview.host.EventRingWriter;
import io.github.nativeview.host.HybridRuntime;
import io.github.nativeview.host.JniNvTransport;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.RuntimeSurface;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;

/**
 * Live `-Xcheck:jni` zero-cost boundary guards for findings #11 and #24:
 * - `HostDirectCallbackBridge` (`invokeDirect` / `publishChannelDirect` + re-entrancy + 0 JVM/C++ allocs)
 * - 64-byte-aligned split-slab event dispatch (`dispatchEventSlabs` / `dispatchEventSlabsEx`)
 * - Cached direct-buffer outbound event drain (`drainEmittedEventsDirect` / `setEmittedEventReaderConsumer`)
 * - `directEventEmit` direct-buffer & stack-buffer (`<= 512 B`) fast paths
 * - `setLeafMeasurer` steady-state 0 JVM / 0 C++ alloc guard
 */
public final class ZeroCostJniTest {
    private ZeroCostJniTest() {}

    public static void main(String[] args) throws Exception {
        System.loadLibrary("nv_android_shell");
        final Expect c = new Expect();
        final Fixtures fx = new Fixtures(Path.of(args[0]));
        final Path showcaseApp = Path.of(args[1]);

        testDirectHostBridge(c, showcaseApp);
        testAlignedEventSlabsAndDirectDrain(c, fx, showcaseApp);
        testDirectEventEmitAndLeafMeasurer(c, fx);
        c.finish("android_zero_cost_jni_test");
    }

    static void testDirectHostBridge(Expect c, Path showcaseApp) {
        final ConcurrentLinkedQueue<Runnable> queue = new ConcurrentLinkedQueue<>();
        final AtomicInteger calls = new AtomicInteger();
        final AtomicInteger published = new AtomicInteger();
        final AtomicLong pendingId = new AtomicLong();
        final JniNvTransport[] txRef = new JniNvTransport[1];
        final byte[] pong = "pong".getBytes(StandardCharsets.UTF_8);

        try (RuntimeSurface sf = new RuntimeSurface(31, 360f, 800f, 1f, queue::add)) {
            sf.setFrameConsumer((s, surface) -> { });
            c.eq(sf.attachApp(showcaseApp.toString(), false), NvRuntimeAbi.STATUS_OK, "attach app");
            c.eq(sf.setHostCallbackBridge(new NativeRuntime.HostDirectCallbackBridge() {
                @Override
                public int invokeDirect(int serviceId, int methodId, long requestId,
                                        ByteBuffer request, ByteBuffer outBuf, int[] outLen) {
                    calls.incrementAndGet();
                    if (serviceId == 0x0010 && methodId == 1) {
                        final int n = request.remaining();
                        if (n > outBuf.capacity()) {
                            outLen[0] = n;
                            return HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code;
                        }
                        for (int i = 0; i < n; i++) outBuf.put(i, request.get(i));
                        outLen[0] = n;
                        return HybridRuntime.HostStatus.OK.code;
                    }
                    if (serviceId == 0x0010 && methodId == 2) {
                        pendingId.set(requestId);
                        return HybridRuntime.HostStatus.PENDING.code;
                    }
                    if (serviceId == 0x0010 && methodId == 3) {
                        outLen[0] = 16;
                        return HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code;
                    }
                    if (serviceId == 0x0010 && methodId == 4) {
                        outLen[0] = 0;
                        return HybridRuntime.HostStatus.OK.code;
                    }
                    if (serviceId == 0x0010 && methodId == 5) {
                        throw new IllegalStateException("direct invoke throw");
                    }
                    if (serviceId == 0x0010 && methodId == 6) {
                        // Re-entrant nested direct invoke exercises the non-claimed local-ref fallback safely.
                        final byte[] nested = txRef[0].invokeSync(0x0010, 1, pong);
                        outBuf.put(nested);
                        outLen[0] = nested.length;
                        return HybridRuntime.HostStatus.OK.code;
                    }
                    return HybridRuntime.HostStatus.UNSUPPORTED.code;
                }

                @Override
                public int publishChannelDirect(int channelId, int flags, ByteBuffer payload) {
                    if (channelId == 99) throw new IllegalStateException("direct publish throw");
                    published.addAndGet(payload.remaining());
                    return HybridRuntime.HostStatus.OK.code;
                }
            }), NvRuntimeAbi.STATUS_OK, "install HostDirectCallbackBridge");

            // Exercise all paths via mock_app custom triggers + JniNvTransport direct calls.
            final AtomicInteger emittedCount = new AtomicInteger();
            sf.setEmittedEventReaderConsumer(reader -> {
                for (int i = 0; i < reader.count(); i++) {
                    emittedCount.incrementAndGet();
                    if ("onHostSyncReply".equals(reader.customName(i))) {
                        final BinReader br = new BinReader(reader.customData(i));
                        final BinReader.ReadMark m = br.beginMap();
                        c.eq(br.readMapKey(), "status", "direct sync key0");
                        c.eq(br.readI64(), 0L, "direct sync ok");
                        c.eq(br.readMapKey(), "reply", "direct sync key1");
                        c.eq(new String(br.readBytes(), StandardCharsets.UTF_8), "ping", "direct sync echo");
                        br.end(m);
                    }
                }
            });
            c.eq(sf.send(r -> r.custom(0, 1L, "host_call_sync", "ping".getBytes(StandardCharsets.UTF_8))),
                    NvRuntimeAbi.STATUS_OK, "direct host_call_sync");
            c.eq(sf.send(r -> r.custom(0, 2L, "host_publish", "hello-pub".getBytes(StandardCharsets.UTF_8))),
                    NvRuntimeAbi.STATUS_OK, "direct host_publish");
            c.eq(sf.send(r -> r.custom(0, 3L, "host_call_small_buf", null)),
                    NvRuntimeAbi.STATUS_OK, "direct host_call_small_buf");
            c.eq(sf.send(r -> r.custom(0, 4L, "host_call_null_reply", null)),
                    NvRuntimeAbi.STATUS_OK, "direct host_call_null_reply");
            c.eq(sf.send(r -> r.custom(0, 5L, "host_call_throw", null)),
                    NvRuntimeAbi.STATUS_OK, "direct host_call_throw handled cleanly");
            c.eq(sf.send(r -> r.custom(0, 6L, "host_publish_throw", null)),
                    NvRuntimeAbi.STATUS_OK, "direct host_publish_throw handled cleanly");
            c.eq(published.get(), 9, "publishChannelDirect received 9 bytes");
            c.that(emittedCount.get() >= 6, "EmittedEventReaderConsumer saw all 6 direct replies: " + emittedCount.get());

            // Live JniNvTransport.invokeSyncDirect -> Rust -> Direct.cpp on_host_invoke_direct -> Java!
            try (JniNvTransport tx = new JniNvTransport(sf.handle(), 404L)) {
                txRef[0] = tx;
                final byte[] nestedReply = tx.invokeSync(0x0010, 6, new byte[0]);
                c.eq(new String(nestedReply, StandardCharsets.UTF_8), "pong", "re-entrant HostDirectCallbackBridge works");

                final ByteBuffer reqBuf = ByteBuffer.allocateDirect(64).order(ByteOrder.LITTLE_ENDIAN);
                final ByteBuffer outBuf = ByteBuffer.allocateDirect(64).order(ByteOrder.LITTLE_ENDIAN);
                final int[] outLen = new int[1];
                for (int i = 0; i < 64; i++) reqBuf.put(i, (byte) (i + 1));

                // Warmup
                for (int i = 0; i < 128; i++) {
                    final int rc = tx.invokeSyncDirect(0x0010, 1, reqBuf, 64, outBuf, 64, outLen);
                    if (rc != 0 || outLen[0] != 64) throw new AssertionError("warm invokeSyncDirect failed: " + rc);
                }
                final long cppAllocs = NativeAllocCounter.cppAllocs(() -> {
                    for (int i = 0; i < 200; i++) {
                        final int rc = tx.invokeSyncDirect(0x0010, 1, reqBuf, 64, outBuf, 64, outLen);
                        if (rc != 0 || outLen[0] != 64 || outBuf.get(0) != 1 || outBuf.get(63) != 64) {
                            throw new AssertionError("invokeSyncDirect mismatch");
                        }
                    }
                });
                c.eq(cppAllocs, 0L, "steady-state HostDirectCallbackBridge.invokeDirect allocates 0 C++ heap blocks");
                if (NativeAllocCounter.jvmSupported()) {
                    final long jvmBytes = NativeAllocCounter.jvmBytes(() -> {
                        for (int i = 0; i < 200; i++) {
                            tx.invokeSyncDirect(0x0010, 1, reqBuf, 64, outBuf, 64, outLen);
                        }
                    });
                    c.eq(jvmBytes, 0L, "steady-state HostDirectCallbackBridge.invokeDirect allocates 0 JVM bytes");
                }
            }
            c.eq(sf.setHostCallbackBridge(null), NvRuntimeAbi.STATUS_OK, "clear direct bridge");
        }
    }

    static void testAlignedEventSlabsAndDirectDrain(Expect c, Fixtures fx, Path showcaseApp) {
        final ByteBuffer raw = ByteBuffer.allocateDirect(4096 + NvAbi.EVENT_ALIGN);
        final int alignOff = NativeRuntime.directBufferAlignOffset(raw, NvAbi.EVENT_ALIGN);
        c.that(alignOff >= 0 && alignOff < NvAbi.EVENT_ALIGN, "directBufferAlignOffset in [0, 64): " + alignOff);
        c.eq(NativeRuntime.directBufferAlignOffset(ByteBuffer.allocate(128), 64), -1, "heap buffer rejected");
        c.eq(NativeRuntime.directBufferAlignOffset(raw, 48), -1, "non-power-of-two alignment rejected");

        final long h = NativeRuntime.create(5, 360f, 800f, 1f);
        try {
            c.eq(NativeRuntime.attachApp(h, showcaseApp.toString(), false), 0, "attach showcase");
            c.eq(NativeRuntime.tick(h, 0f, null), 0, "initial tick");

            // 1. Aligned direct slabs with canonical non-zero surfaceId -> zero-copy in-place borrow.
            final EventRingWriter alignedW = EventRingWriter.forDirectSlabs(raw, alignOff, 5);
            final int[] outChanged = new int[1];
            final int[] outDisp = new int[1];
            for (int i = 0; i < 64; i++) {
                alignedW.reset().press(fx.id("button"), i + 1L, 10f, 20f);
                c.eq(NativeRuntime.dispatchEventSlabsEx(
                        h, alignedW.eventsBuffer(), alignedW.eventsByteOffset(), alignedW.count(),
                        alignedW.arenaBuffer(), alignedW.arenaLength(), outChanged, outDisp),
                        NvRuntimeAbi.STATUS_OK, "aligned dispatch warmup");
            }
            final long slabCppAllocs = NativeAllocCounter.cppAllocs(() -> {
                for (int i = 0; i < 200; i++) {
                    alignedW.reset().press(fx.id("button"), 100L + i, 10f, 20f);
                    final int st = NativeRuntime.dispatchEventSlabsEx(
                            h, alignedW.eventsBuffer(), alignedW.eventsByteOffset(), alignedW.count(),
                            alignedW.arenaBuffer(), alignedW.arenaLength(), outChanged, outDisp);
                    if (st != NvRuntimeAbi.STATUS_OK) throw new AssertionError("slab dispatch failed: " + st);
                }
            });
            c.eq(slabCppAllocs, 0L, "steady-state aligned dispatchEventSlabsEx allocates 0 C++ heap blocks");
            if (NativeAllocCounter.jvmSupported()) {
                final long slabJvmBytes = NativeAllocCounter.jvmBytes(() -> {
                    for (int i = 0; i < 200; i++) {
                        alignedW.reset().press(fx.id("button"), 500L + i, 10f, 20f);
                        NativeRuntime.dispatchEventSlabsEx(
                                h, alignedW.eventsBuffer(), alignedW.eventsByteOffset(), alignedW.count(),
                                alignedW.arenaBuffer(), alignedW.arenaLength(), outChanged, outDisp);
                    }
                });
                c.eq(slabJvmBytes, 0L, "steady-state aligned dispatchEventSlabsEx allocates 0 JVM bytes");
            }

            // 2. Unaligned offset & surfaceId == 0 fallback + malformed rejection.
            final EventRingWriter unalignedW = EventRingWriter.forDirectSlabs(raw, alignOff + 2, 0);
            unalignedW.press(fx.id("button"), 999L, 1f, 2f);
            c.eq(NativeRuntime.dispatchEventSlabs(
                    h, unalignedW.eventsBuffer(), unalignedW.eventsByteOffset(), unalignedW.count(),
                    unalignedW.arenaBuffer(), unalignedW.arenaLength(), outChanged),
                    NvRuntimeAbi.STATUS_OK, "unaligned + surfaceId=0 fallback succeeds");
            // Hostile out-of-bounds arena offset rejected.
            final ByteBuffer badEv = ByteBuffer.allocateDirect(128).order(ByteOrder.LITTLE_ENDIAN);
            final int badOff = NativeRuntime.directBufferAlignOffset(badEv, NvAbi.EVENT_ALIGN);
            badEv.putInt(badOff + NvAbi.EVENT_OFFSET_BYTES + NvAbi.RAW_EVENT_BYTES_OFFSET_LEN, 99);
            c.eq(NativeRuntime.dispatchEventSlabs(h, badEv, badOff, 1, null, 0, outChanged),
                    NvRuntimeAbi.STATUS_INVALID_ARG, "oob arena span in direct slab rejected");

            // 3. Zero-copy drainEmittedEventsDirect steady-state 0 C++ & 0 JVM allocs!
            final BinWriter pw = new BinWriter();
            final long pm = pw.beginMap(1);
            pw.writeMapKey("k");
            pw.writeI64(7L);
            pw.end(pm);
            final ByteBuffer propsDirect = pw.toDirectBuffer();
            final ByteBuffer[] slabs2 = new ByteBuffer[2];
            final int[] counts3 = new int[3];
            final EventRingReader reader = new EventRingReader();
            // Warmup: trigger onPropsEcho + drain directly.
            for (int i = 0; i < 32; i++) {
                NativeRuntime.setProps(h, propsDirect, propsDirect.capacity(), outChanged);
                final int st = NativeRuntime.drainEmittedEventsDirect(h, slabs2, counts3);
                if (st != NvRuntimeAbi.STATUS_OK || counts3[1] != 1) throw new AssertionError("direct drain warmup failed");
                reader.attachSlabs(slabs2[0].order(ByteOrder.LITTLE_ENDIAN), counts3[1],
                        slabs2[1].order(ByteOrder.LITTLE_ENDIAN), counts3[2]);
                reader.detach();
            }
            if (NativeAllocCounter.jvmSupported()) {
                final int[] sink = new int[1];
                final long drainJvmBytes = NativeAllocCounter.jvmBytes(() -> {
                    for (int i = 0; i < 128; i++) {
                        NativeRuntime.setProps(h, propsDirect, propsDirect.capacity(), outChanged);
                        NativeRuntime.drainEmittedEventsDirect(h, slabs2, counts3);
                        reader.attachSlabs(slabs2[0].order(ByteOrder.LITTLE_ENDIAN), counts3[1],
                                slabs2[1].order(ByteOrder.LITTLE_ENDIAN), counts3[2]);
                        sink[0] += reader.customDataLen(0) + reader.arenaBuffer().get(reader.customDataOffset(0));
                        reader.detach();
                    }
                });
                c.eq(drainJvmBytes, 0L, "steady-state drainEmittedEventsDirect + attachSlabs allocates 0 JVM bytes");
            }
            // Empty drain returns OK with 0 events and null slabs.
            c.eq(NativeRuntime.drainEmittedEventsDirect(h, slabs2, counts3), NvRuntimeAbi.STATUS_OK, "empty direct drain ok");
            c.that(counts3[1] == 0 && slabs2[0] == null && slabs2[1] == null, "empty direct drain clears outputs");
        } finally {
            NativeRuntime.destroy(h);
        }
    }

    static void testDirectEventEmitAndLeafMeasurer(Expect c, Fixtures fx) throws Exception {
        final long h = NativeRuntime.create(7, 360f, 800f, 1f);
        try {
            // 1. directEventEmit DirectByteBuffer & <=512B stack byte[] paths: 0 C++ heap allocs!
            final ByteBuffer directPay = ByteBuffer.allocateDirect(1024);
            final byte[] smallPay = new byte[128];
            // Warmup (returns UNSUPPORTED or OK depending on direct sink; exercises JNI marshaling path).
            NativeRuntime.directEventEmit(h, 7, 1, 0x10, 1, 0, directPay, 1024);
            NativeRuntime.directEventEmit(h, 7, 1, 0x10, 1, 0, smallPay);
            c.eq(NativeRuntime.directEventEmit(h, 7, 1, 0x10, 1, 0, ByteBuffer.allocate(16), 16),
                    NvAbi.MOD_INVALID_ARG, "heap buffer directEventEmit rejected");
            final long emitCppAllocs = NativeAllocCounter.cppAllocs(() -> {
                for (int i = 0; i < 200; i++) {
                    NativeRuntime.directEventEmit(h, 7, 1, 0x10, 1, 0, directPay, 1024);
                    NativeRuntime.directEventEmit(h, 7, 1, 0x10, 1, 0, smallPay);
                }
            });
            c.eq(emitCppAllocs, 0L, "directEventEmit DirectByteBuffer (1KiB) + stack byte[] (128B) allocates 0 C++ heap blocks");

            // 2. setLeafMeasurer steady-state 0 C++ & 0 JVM alloc guard (#24).
            // `top_layer_press.nv02` contains an auto-width non-text leaf (`spacer`) carrying `nv.layout`,
            // so varying the viewport width + `tick` invokes `LeafMeasurer.cpp` (`on_leaf_measure`) every pass.
            final ByteBuffer f1 = fx.frame("top_layer_press.nv02");
            c.eq(NativeRuntime.submitFrame(h, f1, f1.remaining()), 0, "submit top_layer_press for leaf measurer");
            final int[] leafCalls = new int[1];
            final int[] leafSink = new int[1];
            c.eq(NativeRuntime.setLeafMeasurer(h, NvTables.Layout.KEY.value(),
                    (nodeId, flags, kw, kh, aw, ah, awk, ahk, px, py, bw, ar, fs, fw, rowWords, textSlab, outWh) -> {
                        leafCalls[0]++;
                        if (rowWords != null && rowWords.length > 0) leafSink[0] += rowWords[0];
                        if (textSlab != null && textSlab.capacity() > 0) leafSink[0] += textSlab.get(0);
                        outWh[0] = 60f;
                        outWh[1] = 20f;
                        return true;
                    }), NvRuntimeAbi.STATUS_OK, "install leaf measurer");
            for (int i = 0; i < 32; i++) {
                NativeRuntime.setViewport(h, 300f + (i & 7), 800f, 1f);
                NativeRuntime.tick(h, 0f, null);
            }
            leafCalls[0] = 0;
            final long leafCppAllocs = NativeAllocCounter.cppAllocs(() -> {
                for (int i = 0; i < 64; i++) {
                    NativeRuntime.setViewport(h, 300f + (i & 7), 800f, 1f);
                    NativeRuntime.tick(h, 0f, null);
                }
            });
            c.that(leafCalls[0] >= 64, "leaf measurer invoked >=64 times: " + leafCalls[0]);
            c.eq(leafCppAllocs, 0L, "steady-state LeafMeasurer JNI allocates 0 C++ heap blocks");
            if (NativeAllocCounter.jvmSupported()) {
                leafCalls[0] = 0;
                final long leafJvmBytes = NativeAllocCounter.jvmBytes(() -> {
                    for (int i = 0; i < 64; i++) {
                        NativeRuntime.setViewport(h, 300f + (i & 7), 800f, 1f);
                        NativeRuntime.tick(h, 0f, null);
                    }
                });
                c.that(leafCalls[0] >= 64, "leaf measurer JVM guard invoked >=64 times: " + leafCalls[0]);
                c.eq(leafJvmBytes, 0L, "steady-state LeafMeasurer JNI allocates 0 JVM bytes across " + leafCalls[0] + " calls");
            }
            c.eq(NativeRuntime.setLeafMeasurer(h, NvTables.Layout.KEY.value(), null), NvRuntimeAbi.STATUS_OK, "clear leaf measurer");
        } finally {
            NativeRuntime.destroy(h);
        }
    }
}
