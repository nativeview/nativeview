package io.github.nativeview.android.jni;

import io.github.nativeview.host.BinReader;
import io.github.nativeview.host.BinTag;
import io.github.nativeview.host.BinWriter;
import io.github.nativeview.host.EventRingReader;
import io.github.nativeview.host.EventRingWriter;
import io.github.nativeview.host.HybridRuntime;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.RuntimeSurface;
import io.github.nativeview.host.SurfaceMeasure;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;

/**
 * `EventRingWriter` `NV0V` v2 frames dispatched through `libnv_android_shell` into a real
 * attached app (`mock_app`, which logs every `NvEvent` to `$NV_MOCK_EVENT_LOG` and re-renders
 * the next fixture frame after the first batch).
 *
 * <p>Args: fixture dir, showcase app, event log path.
 */
public final class EventsJniTest {
    private EventsJniTest() {}

    public static void main(String[] args) throws Exception {
        System.loadLibrary("nv_android_shell");
        final Expect c = new Expect();
        final Fixtures fx = new Fixtures(Path.of(args[0]));
        final Path log = Path.of(args[2]);
        Files.deleteIfExists(log);
        final long h = NativeRuntime.create(5, 360f, 800f, 1f);
        final Fixtures.Scene scene = new Fixtures.Scene(h);
        c.eq(NativeRuntime.attachApp(h, args[1], false), 0, "attach showcase app");
        final int[] out = new int[1];
        c.eq(NativeRuntime.tick(h, 0f, out), 0, "first render");
        c.eq(title(scene, fx), "Hello NV", "first frame");
        // Clear the synthetic initial root-viewport Layout event before asserting the dispatched batch.
        Files.deleteIfExists(log);

        final long testTextTable = 0x2233_4455_6677_8899L;
        final int testTextEvent = 0;
        final int keyFlags = NvAbi.EVENT_FLAG_MOD_CTRL | NvAbi.EVENT_FLAG_COMPOSING;
        final int ptrFlags = NvAbi.EVENT_FLAG_MOD_SHIFT | EventRingWriter.pointerButtonFlag(2) | NvAbi.EVENT_FLAG_CAPTURE;
        final EventRingWriter ring = new EventRingWriter(ByteBuffer.allocateDirect(4096), 0);
        ring.press(fx.id("button"), 11L, 60f, 22f)
                .tableEventText(testTextTable, testTextEvent, fx.id("input"), 12L, 0, 0, 0, 0, 0, 0, 0, "h\u00e9llo \ud83d\ude80")
                .custom(fx.id("button"), 13L, "submit", new byte[] {1, 2, 3})
                .keyDown(fx.id("input"), 14L, "\u00e9", "KeyE", keyFlags, 69)
                .keyUp(fx.id("input"), 15L, "VeryLongCustomKeyName", "CodeX", NvAbi.EVENT_FLAG_MOD_SHIFT, 70)
                .pointer(NvAbi.INTERACTION_EVENT_POINTER_DOWN, fx.id("button"), 16L, 3f, 4f, 7, ptrFlags)
                .wheel(fx.id("scroll"), 17L, 0f, 12f, NvAbi.EVENT_FLAG_MOD_META)
                .scroll(fx.id("scroll"), 18L, 0f, 30f, 300f, 150f)
                .focus(fx.id("input"), 19L)
                .tableEvent(0x1122_3344_5566_7788L, 42, fx.id("canvas"), 20L, 0, 100, 200, 0, 0, 0, 0, new byte[] {1, 2})
                .layout(fx.id("button"), 21L, 1f, 2f, 3f, 4f);
        out[0] = -1;
        c.eq(NativeRuntime.dispatchEvents(h, ring.buffer(), ring.length(), out), 0, "dispatch status");
        c.eq(out[0], 1, "dispatch reports the app's change");
        // Runtime scroll-chain consumes wheel events on scroll containers when no ancestor subscribes
        // to InteractionEvent::Wheel; verify the container scrolled and the 10 remaining events reached the app.
        final float[] wheelScroll = new float[] {-1f, -1f};
        c.eq(NativeRuntime.scrollBy(h, fx.id("scroll"), 0f, 0f, wheelScroll), 0, "query wheel scroll offset");
        c.that(wheelScroll[0] == 0f && wheelScroll[1] == 12f,
                "wheel event advanced scroll offset to (0, 12): (" + wheelScroll[0] + ", " + wheelScroll[1] + ")");
        final List<String> lines = Files.readAllLines(log, java.nio.charset.StandardCharsets.UTF_8);
        c.eq(lines.size(), 10, "non-wheel events reached the app (wheel consumed by runtime scroll chain)");
        if (lines.size() == 10) {
            final String interaction = String.format("%016x", NvAbi.TABLE_INTERACTION.value());
            final String textTable = String.format("%016x", testTextTable);
            final String scroll = String.format("%016x", NvAbi.TABLE_SCROLL.value());
            final String layout = String.format("%016x", NvAbi.TABLE_LAYOUT.value());
            final String custom = String.format("%016x", NvAbi.TABLE_CUSTOM.value());
            c.that(lines.get(0).startsWith("surface=5 node=" + fx.id("button") + " ts=11 table=" + interaction
                    + " event=" + NvAbi.INTERACTION_EVENT_PRESS) && lines.get(0).contains("f0=60 f1=22"), "press: " + lines.get(0));
            c.that(lines.get(1).contains("table=" + textTable + " event=" + testTextEvent)
                    && lines.get(1).contains("text=h\u00e9llo \ud83d\ude80 "), "table text event keeps UTF-8: " + lines.get(1));
            c.that(lines.get(2).contains("table=" + custom + " event=0")
                    && lines.get(2).contains("cname=submit cdata=3"), "custom name + bytes: " + lines.get(2));
            final int expectedInlineFlags = keyFlags | NvAbi.EVENT_FLAG_INLINE_KEY_UTF8 | NvAbi.EVENT_FLAG_UTF8_BYTES;
            c.that(lines.get(3).contains("table=" + interaction + " event=" + NvAbi.INTERACTION_EVENT_KEY_DOWN
                    + " flags=" + expectedInlineFlags + " p0=69")
                    && lines.get(3).contains("key=\u00e9 code=KeyE "), "inline key: " + lines.get(3));
            final int expectedSplitFlags = NvAbi.EVENT_FLAG_MOD_SHIFT | NvAbi.EVENT_FLAG_KEY_SPLIT_BYTES | NvAbi.EVENT_FLAG_UTF8_BYTES;
            c.that(lines.get(4).contains("table=" + interaction + " event=" + NvAbi.INTERACTION_EVENT_KEY_UP
                    + " flags=" + expectedSplitFlags + " p0=70")
                    && lines.get(4).contains("key=VeryLongCustomKeyName code=CodeX "), "split key: " + lines.get(4));
            c.that(lines.get(5).contains("table=" + interaction + " event=" + NvAbi.INTERACTION_EVENT_POINTER_DOWN
                    + " flags=" + (ptrFlags | NvAbi.EVENT_FLAG_TARGET_LOCAL_NORM)) && lines.get(5).contains("p2=7 f0=3 f1=4"),
                    "pointer (the runtime stamps target-local norms on dispatch): " + lines.get(5));
            c.that(lines.get(6).contains("table=" + scroll + " event=" + NvAbi.SCROLL_EVENT_SCROLL)
                    && lines.get(6).contains("f1=30 f2=300 f3=150"), "scroll: " + lines.get(6));
            c.that(lines.get(7).contains("table=" + interaction + " event=" + NvAbi.INTERACTION_EVENT_FOCUS), "focus: " + lines.get(7));
            c.that(lines.get(8).contains("table=1122334455667788 event=42")
                    && lines.get(8).contains("p0=100 p1=200")
                    && lines.get(8).endsWith("bytes=\\x01\\x02"), "table event: " + lines.get(8));
            c.that(lines.get(9).contains("table=" + layout + " event=" + NvAbi.LAYOUT_EVENT_LAYOUT)
                    && lines.get(9).contains("f0=1 f1=2 f2=3 f3=4"), "layout: " + lines.get(9));
        }
        c.eq(NativeRuntime.tick(h, 0f, out), 0, "render after events");
        c.eq(title(scene, fx), "Hello again", "app re-rendered after the batch");

        // Malformed NV0V v2 rings are rejected before anything reaches the app.
        final long before = Files.size(log);
        final ByteBuffer raw = ring.buffer();
        c.eq(NativeRuntime.dispatchEvents(h, raw, ring.length() - 1, out), NvRuntimeAbi.STATUS_INVALID_ARG, "truncated ring");
        c.eq(NativeRuntime.dispatchEvents(h, raw, raw.capacity() + 4, out), NvRuntimeAbi.STATUS_INVALID_ARG, "length past capacity");
        c.eq(NativeRuntime.dispatchEvents(h, raw, EventRingWriter.HEADER_SIZE - 1, out), NvRuntimeAbi.STATUS_INVALID_ARG, "shorter than header");
        c.eq(NativeRuntime.dispatchEvents(h, ByteBuffer.allocate(64), EventRingWriter.HEADER_SIZE, out), NvRuntimeAbi.STATUS_INVALID_ARG, "heap buffer");

        final ByteBuffer bad = ByteBuffer.allocateDirect(128).order(java.nio.ByteOrder.LITTLE_ENDIAN);
        // Bad magic.
        bad.putInt(0, 0x5830564E).putShort(4, (short) 2).putInt(6, 0).putInt(10, 0);
        c.eq(NativeRuntime.dispatchEvents(h, bad, EventRingWriter.HEADER_SIZE, out), NvRuntimeAbi.STATUS_INVALID_ARG, "bad magic");
        // Wrong version (v1).
        bad.putInt(0, EventRingWriter.WIRE_MAGIC).putShort(4, (short) 1).putInt(6, 0).putInt(10, 0);
        c.eq(NativeRuntime.dispatchEvents(h, bad, EventRingWriter.HEADER_SIZE, out), NvRuntimeAbi.STATUS_INVALID_ARG, "wrong version");
        // Count past the ring.
        bad.putShort(4, (short) 2).putInt(6, 0x7FFFFFFF).putInt(10, 0);
        c.eq(NativeRuntime.dispatchEvents(h, bad, EventRingWriter.HEADER_SIZE + NvAbi.SIZEOF_EVENT, out), NvRuntimeAbi.STATUS_INVALID_ARG, "count past ring");

        // Single-event hostile cases (header 14 + 64-byte event + 2-byte arena = 80 bytes).
        final int ev0 = EventRingWriter.HEADER_SIZE;
        final int arena0 = ev0 + NvAbi.SIZEOF_EVENT;
        for (int i = 0; i < 80; i++) bad.put(i, (byte) 0);
        bad.putInt(0, EventRingWriter.WIRE_MAGIC).putShort(4, (short) 2).putInt(6, 1).putInt(10, 2);
        // Out-of-bounds arena span.
        bad.putInt(ev0 + NvAbi.EVENT_OFFSET_BYTES + NvAbi.RAW_EVENT_BYTES_OFFSET_OFFSET, 1);
        bad.putInt(ev0 + NvAbi.EVENT_OFFSET_BYTES + NvAbi.RAW_EVENT_BYTES_OFFSET_LEN, 2);
        c.eq(NativeRuntime.dispatchEvents(h, bad, 80, out), NvRuntimeAbi.STATUS_INVALID_ARG, "out-of-bounds arena span");
        // Conflicting framing flags.
        bad.putInt(ev0 + NvAbi.EVENT_OFFSET_BYTES + NvAbi.RAW_EVENT_BYTES_OFFSET_OFFSET, 0);
        bad.putInt(ev0 + NvAbi.EVENT_OFFSET_BYTES + NvAbi.RAW_EVENT_BYTES_OFFSET_LEN, 2);
        bad.putInt(ev0 + NvAbi.EVENT_OFFSET_FLAGS, NvAbi.EVENT_FLAG_INLINE_KEY_UTF8 | NvAbi.EVENT_FLAG_KEY_SPLIT_BYTES);
        c.eq(NativeRuntime.dispatchEvents(h, bad, 80, out), NvRuntimeAbi.STATUS_INVALID_ARG, "conflicting framing flags");
        // Invalid UTF-8 in text arena slice (0xC3 0x28).
        bad.putLong(ev0 + NvAbi.EVENT_OFFSET_TABLE, testTextTable);
        bad.putInt(ev0 + NvAbi.EVENT_OFFSET_FLAGS, NvAbi.EVENT_FLAG_UTF8_BYTES);
        bad.put(arena0, (byte) 0xC3).put(arena0 + 1, (byte) 0x28);
        c.eq(NativeRuntime.dispatchEvents(h, bad, 80, out), NvRuntimeAbi.STATUS_INVALID_ARG, "malformed UTF-8 text");
        // Invalid UTF-8 in inline key.
        bad.putLong(ev0 + NvAbi.EVENT_OFFSET_TABLE, NvAbi.TABLE_INTERACTION.value());
        bad.putInt(ev0 + NvAbi.EVENT_OFFSET_FLAGS, NvAbi.EVENT_FLAG_INLINE_KEY_UTF8);
        bad.putInt(ev0 + NvAbi.EVENT_OFFSET_PAYLOAD + 4, 1);
        bad.put(ev0 + NvAbi.EVENT_OFFSET_PAYLOAD + 8, (byte) 0xFF);
        c.eq(NativeRuntime.dispatchEvents(h, bad, 80, out), NvRuntimeAbi.STATUS_INVALID_ARG, "malformed UTF-8 inline key");
        // Invalid UTF-8 in custom event name.
        bad.putLong(ev0 + NvAbi.EVENT_OFFSET_TABLE, NvAbi.TABLE_CUSTOM.value());
        bad.putInt(ev0 + NvAbi.EVENT_OFFSET_FLAGS, NvAbi.EVENT_FLAG_CUSTOM_NAMED);
        bad.putInt(ev0 + NvAbi.EVENT_OFFSET_PAYLOAD, 1);
        bad.putInt(ev0 + NvAbi.EVENT_OFFSET_BYTES + NvAbi.RAW_EVENT_BYTES_OFFSET_LEN, 1);
        bad.putInt(10, 1);
        bad.put(arena0, (byte) 0xFF);
        c.eq(NativeRuntime.dispatchEvents(h, bad, 79, out), NvRuntimeAbi.STATUS_INVALID_ARG, "malformed UTF-8 custom name");
        // Trailing byte.
        ring.reset().blur(fx.id("input"), 1L);
        c.eq(NativeRuntime.dispatchEvents(h, ring.buffer(), ring.length() + 1, out), NvRuntimeAbi.STATUS_INVALID_ARG, "trailing byte");
        c.eq(Files.size(log), before, "rejected rings never reach the app");

        // Repair the custom name byte and inject non-canonical `0x01000000` handles -> canonicalized
        // (surface -> 0 -> default_surface_id=5, node -> 0) and delivered.
        bad.put(arena0, (byte) 'x');
        bad.putInt(ev0 + NvAbi.EVENT_OFFSET_SURFACE, 0x01000000);
        bad.putInt(ev0 + NvAbi.EVENT_OFFSET_NODE, 0x01000000);
        c.eq(NativeRuntime.dispatchEvents(h, bad, 79, out), 0, "the same custom event with a UTF-8 name is accepted");
        final long accepted = Files.size(log);
        c.that(accepted > before, "the accepted custom event reached the app");
        final List<String> allLines = Files.readAllLines(log, java.nio.charset.StandardCharsets.UTF_8);
        c.that(allLines.get(allLines.size() - 1).startsWith("surface=5 node=0 "),
                "non-canonical 0x01000000 handles canonicalize (surface->default 5, node->0): " + allLines.get(allLines.size() - 1));
        ring.reset();
        c.eq(NativeRuntime.dispatchEvents(h, ring.buffer(), ring.length(), out), 0, "empty ring is valid");
        c.eq(out[0], 0, "empty ring changes nothing");
        c.eq(NativeRuntime.dispatchEvents(h, ring.buffer(), ring.length(), null), 0, "null out array is allowed");
        final int[] tickOut = new int[] {99, 99, 99};
        c.eq(NativeRuntime.tickEx(h, 0.016f, 1000L, tickOut), NvRuntimeAbi.STATUS_OK, "tickEx ok");
        c.eq(tickOut[1], NvRuntimeAbi.TICK_DEMAND_IDLE, "tickEx idle demand");
        c.eq(tickOut[2], 0, "tickEx idle nextTickMs == 0");
        c.eq(NativeRuntime.tickEx(h, 0.016f, 1016L, null), NvRuntimeAbi.STATUS_OK, "tickEx null out array ok");
        c.eq(NativeRuntime.tickEx(0L, 0.016f, 1016L, tickOut), NvRuntimeAbi.STATUS_INVALID_ARG, "tickEx null handle rejected");
        NativeRuntime.destroy(h);

        abiV6EndToEnd(c, fx, Path.of(args[1]), Path.of(args[3]));
        sendExSurfaceEndToEnd(c, fx, Path.of(args[1]));
        attachAppSymbolEndToEnd(c, Path.of(args[1]));
        closeDeadlockRegression(c, Path.of(args[1]));
        c.finish("android_events_jni_test");
    }

    static void sendExSurfaceEndToEnd(Expect c, Fixtures fx, Path showcaseApp) throws Exception {
        final ConcurrentLinkedQueue<Runnable> ownerQueue = new ConcurrentLinkedQueue<>();
        final AtomicInteger frames = new AtomicInteger();
        final AtomicBoolean deferSendInsideFrame = new AtomicBoolean(false);
        final int[] inFrameDisp = new int[] {99};
        final int[] inFrameStatus = new int[] {-1};

        try (RuntimeSurface sf = new RuntimeSurface(9, 360f, 800f, 1f, ownerQueue::add)) {
            sf.setFrameConsumer((scene, host) -> {
                frames.incrementAndGet();
                if (deferSendInsideFrame.compareAndSet(true, false)) {
                    inFrameStatus[0] = host.sendEx(
                            r -> r.press(fx.id("button"), 500L, 10f, 10f), inFrameDisp);
                }
            });
            c.eq(sf.attachApp(showcaseApp.toString(), false), NvRuntimeAbi.STATUS_OK, "sendEx attach");
            sf.render();
            final int framesBefore = frames.get();

            // 1. Normal sendEx dispatches, populates outDisposition, and triggers render() on change.
            final int[] disp = new int[] {99};
            c.eq(sf.sendEx(r -> r.press(fx.id("button"), 100L, 10f, 10f), disp),
                    NvRuntimeAbi.STATUS_OK, "sendEx press status");
            c.eq(disp[0], NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH, "sendEx press disposition");
            c.that(frames.get() > framesBefore, "sendEx triggers render() when app changes");

            // 2. Null outDisposition is accepted and still renders.
            final int framesNullBefore = frames.get();
            c.eq(sf.sendEx(r -> r.press(fx.id("button"), 101L, 10f, 10f), null),
                    NvRuntimeAbi.STATUS_OK, "sendEx null outDisposition status");
            c.that(frames.get() > framesNullBefore, "sendEx null outDisposition triggers render()");

            // 3. Oversized payload (> initial 4 KiB ring) exercises BufferOverflowException -> growAndRetry!
            final byte[] big = new byte[6 * 1024];
            Arrays.fill(big, (byte) 0x42);
            final int framesBigBefore = frames.get();
            disp[0] = 99;
            c.eq(sf.sendEx(r -> r.custom(fx.id("button"), 102L, "big_send_ex", big), disp),
                    NvRuntimeAbi.STATUS_OK, "sendEx grows ring past 4 KiB");
            c.eq(disp[0], NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH, "sendEx grown batch disposition");
            c.that(frames.get() > framesBigBefore, "sendEx grown batch renders");

            // 4. sendEx inside onFrame (inFrame == true) defers dispatch and leaves PASS_THROUGH.
            deferSendInsideFrame.set(true);
            c.eq(sf.sendEx(r -> r.press(fx.id("button"), 103L, 10f, 10f), disp),
                    NvRuntimeAbi.STATUS_OK, "trigger onFrame for deferred sendEx");
            c.eq(inFrameStatus[0], NvRuntimeAbi.STATUS_OK, "deferred inFrame sendEx returns OK");
            c.eq(inFrameDisp[0], NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH,
                    "deferred inFrame sendEx leaves outDisposition at PASS_THROUGH");

            // 5. Null writer is rejected with STATUS_INVALID_ARG.
            c.eq(sf.sendEx(null, disp), NvRuntimeAbi.STATUS_INVALID_ARG, "sendEx null writer rejected");
        }
    }

    static void drainQueue(ConcurrentLinkedQueue<Runnable> queue) {
        Runnable r;
        while ((r = queue.poll()) != null) r.run();
    }

    static void abiV6EndToEnd(Expect c, Fixtures fx, Path showcaseApp, Path layoutOnlyApp) throws Exception {
        final Path tmp = Files.createTempDirectory("nv_android_jni_v6");
        try {
            final List<String> seenCustom = new ArrayList<>();
            final List<byte[]> seenPayloads = new ArrayList<>();
            final AtomicInteger intrinsicInvalidations = new AtomicInteger();
            // Queued owner-thread executor (NOT `Runnable::run`!): background wakes never execute
            // `render()` on worker threads and never mask owner-thread guard tests.
            final ConcurrentLinkedQueue<Runnable> ownerQueue = new ConcurrentLinkedQueue<>();

            final RuntimeSurface closedSurface;
            try (RuntimeSurface sf = new RuntimeSurface(7, 360f, 800f, 2f, ownerQueue::add)) {
                closedSurface = sf;
                sf.setFrameConsumer((s, surface) -> { /* consumed */ });
                sf.setEmittedEventConsumer(nv0v -> {
                    final EventRingReader r = new EventRingReader().attach(nv0v);
                    for (int i = 0; i < r.count(); i++) {
                        seenCustom.add(r.customName(i));
                        seenPayloads.add(r.customData(i));
                    }
                });
                c.eq(sf.setIntrinsicSizeInvalidatedListener(intrinsicInvalidations::incrementAndGet),
                        NvRuntimeAbi.STATUS_OK, "install intrinsic size listener");
                c.eq(sf.attachApp(showcaseApp.toString(), false), NvRuntimeAbi.STATUS_OK, "attach v6 showcase app");
                c.that(sf.render(), "initial v6 render");
                c.that(intrinsicInvalidations.get() >= 1, "initial layout invalidated intrinsic size");

                // Replacing a text measurer triggers only ONE invalidation (no clear + set double relayout).
                final int invBeforeMeasurer = intrinsicInvalidations.get();
                c.eq(sf.setTextMeasurer((text, sz, weight, maxW, outWh) -> {
                    outWh[0] = 40f;
                    outWh[1] = 16f;
                }), NvRuntimeAbi.STATUS_OK, "install measurer 1");
                c.eq(intrinsicInvalidations.get(), invBeforeMeasurer + 1, "first measurer fires 1 invalidation");
                c.eq(sf.setTextMeasurer((text, sz, weight, maxW, outWh) -> {
                    outWh[0] = 50f;
                    outWh[1] = 18f;
                }), NvRuntimeAbi.STATUS_OK, "replace measurer 2");
                c.eq(intrinsicInvalidations.get(), invBeforeMeasurer + 2, "replacing measurer fires 1 invalidation (not 2)");
                c.eq(sf.setTextMeasurer(null), NvRuntimeAbi.STATUS_OK, "clear measurer");
                c.eq(intrinsicInvalidations.get(), invBeforeMeasurer + 3, "clearing measurer fires 1 invalidation (not 2)");
                drainQueue(ownerQueue);

                // 1. setProps + drainEmittedEvents round-trip
                final BinWriter pw = new BinWriter();
                final long pm = pw.beginMap(4);
                pw.writeMapKey("initialCount");
                pw.writeI64(42L);
                pw.writeMapKey("label");
                pw.writeStr("caf\u00e9");
                pw.writeMapKey("enabled");
                pw.writeBool(true);
                pw.writeMapKey("tags");
                final long am = pw.beginArray(2);
                pw.writeStr("a");
                pw.writeStr("b");
                pw.end(am);
                pw.end(pm);
                final boolean[] propsChanged = new boolean[1];
                c.eq(sf.setProps(pw.toByteArray(), propsChanged), NvRuntimeAbi.STATUS_OK, "setProps valid binary map");
                c.that(propsChanged[0], "setProps outChanged reported true");
                c.eq(seenCustom.size(), 1, "setProps drained onPropsEcho");
                if (seenCustom.size() == 1) {
                    c.eq(seenCustom.get(0), "onPropsEcho", "echo custom event name");
                    final BinReader br = new BinReader(seenPayloads.get(0));
                    c.eq(br.peekTag(), BinTag.MAP, "echo payload is map");
                    final BinReader.ReadMark rm = br.beginMap();
                    c.eq(rm.count, 4, "echo map count");
                    c.eq(br.readMapKey(), "initialCount", "k0");
                    c.eq(br.readI64(), 42L, "v0");
                    c.eq(br.readMapKey(), "label", "k1");
                    c.eq(br.readStr(), "caf\u00e9", "v1");
                    c.eq(br.readMapKey(), "enabled", "k2");
                    c.that(br.readBool(), "v2");
                    c.eq(br.readMapKey(), "tags", "k3");
                    final BinReader.ReadMark arm = br.beginArray();
                    c.eq(arm.count, 2, "array count");
                    c.eq(br.readStr(), "a", "a0");
                    c.eq(br.readStr(), "b", "a1");
                    br.end(arm);
                    br.end(rm);
                    br.expectEnd();
                }

                // Oversized spike > 64 KiB works via one-shot direct buffer and subsequent small calls still work.
                final byte[] bigStr = new byte[70 * 1024];
                Arrays.fill(bigStr, (byte) 'z');
                final BinWriter bigProps = new BinWriter();
                final long bpm = bigProps.beginMap(1);
                bigProps.writeMapKey("blob");
                bigProps.writeStr(new String(bigStr, StandardCharsets.US_ASCII));
                bigProps.end(bpm);
                c.eq(sf.setProps(bigProps.toByteArray()), NvRuntimeAbi.STATUS_OK, "oversized >64KiB setProps succeeds");

                // Malformed & hostile BinCodec payloads rejected cleanly (truncated, invalid UTF-8, depth > 64, trailing).
                final BinWriter nonMap = new BinWriter();
                nonMap.writeI64(5L);
                c.eq(sf.setProps(nonMap.toByteArray()), NvRuntimeAbi.STATUS_INVALID_ARG, "non-map rejected");
                c.eq(NativeRuntime.setProps(sf.handle(), ByteBuffer.allocate(8), 8, null),
                        NvRuntimeAbi.STATUS_INVALID_ARG, "heap buffer setProps rejected");
                // Truncated map claiming 10 payload bytes
                c.eq(sf.setProps(new byte[] {7, 10, 0, 0, 0, 1, 0, 0, 0}),
                        NvRuntimeAbi.STATUS_INVALID_ARG, "truncated BinCodec map rejected");
                c.that(!sf.lastError().isEmpty(), "truncated BinCodec sets lastError");
                // Invalid UTF-8 in map key (tag=7, payload=10, count=1, klen=2, 0xC3 0x28, val=Null)
                c.eq(sf.setProps(new byte[] {7, 11, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, (byte) 0xC3, 0x28, 0}),
                        NvRuntimeAbi.STATUS_INVALID_ARG, "invalid UTF-8 BinCodec map key rejected");
                // Depth > 64 (map -> 65 nested arrays -> null = depth 66)
                final BinWriter deep = new BinWriter();
                final long[] marks = new long[66];
                marks[0] = deep.beginMap(1);
                deep.writeMapKey("d");
                for (int d = 1; d < 66; d++) marks[d] = deep.beginArray(1);
                deep.writeNull();
                for (int d = 65; d >= 0; d--) deep.end(marks[d]);
                c.eq(sf.setProps(deep.toByteArray()), NvRuntimeAbi.STATUS_INVALID_ARG, "depth > 64 BinCodec rejected");
                // Trailing bytes after valid empty map
                final BinWriter emptyMap = new BinWriter();
                final long em = emptyMap.beginMap(0);
                emptyMap.end(em);
                final byte[] validEmptyMap = emptyMap.toByteArray();
                final byte[] withTrailing = Arrays.copyOf(validEmptyMap, validEmptyMap.length + 1);
                withTrailing[validEmptyMap.length] = 0;
                c.eq(sf.setProps(withTrailing), NvRuntimeAbi.STATUS_INVALID_ARG, "trailing byte BinCodec rejected");

                // 0-capacity DirectByteBuffer accepted across direct_buffer_span entry points!
                final ByteBuffer zeroCap = ByteBuffer.allocateDirect(0);
                c.eq(NativeRuntime.setProps(sf.handle(), zeroCap, 0, null), NvRuntimeAbi.STATUS_OK, "0-cap direct setProps");
                c.eq(NativeRuntime.restoreState(sf.handle(), zeroCap, 0), NvRuntimeAbi.STATUS_OK, "0-cap direct restoreState");
                c.eq(NativeRuntime.completeHostRequest(sf.handle(), 1L, 0, zeroCap, 0),
                        NvRuntimeAbi.STATUS_OK, "0-cap direct completeHostRequest");
                c.eq(NativeRuntime.pushHostEvent(sf.handle(), 1, 1, zeroCap, 0),
                        NvRuntimeAbi.STATUS_OK, "0-cap direct pushHostEvent");
                c.eq(NativeRuntime.publishHostChannel(sf.handle(), 1, 0, zeroCap, 0),
                        NvRuntimeAbi.STATUS_OK, "0-cap direct publishHostChannel");
                c.eq(NativeRuntime.setProps(sf.handle(), null, 0, null), NvRuntimeAbi.STATUS_OK, "empty props ok");
                // Drain the two onPropsEcho events queued by the direct NativeRuntime.setProps probes above.
                final byte[] manualDrained = sf.drainEmittedEvents();
                c.that(manualDrained != null && manualDrained.length > 0, "manual drainEmittedEvents returns pending batch");
                if (manualDrained != null) {
                    final EventRingReader mr = new EventRingReader().attach(manualDrained);
                    c.eq(mr.count(), 2, "manual drainEmittedEvents returned both direct setProps echoes");
                    c.eq(mr.customName(0), "onPropsEcho", "manual drain[0]");
                    c.eq(mr.customName(1), "onPropsEcho", "manual drain[1]");
                }
                c.that(sf.drainEmittedEvents() == null, "second manual drainEmittedEvents is empty");
                // Flush the 0-cap host ingress batch via tick/render so app->emitted is clean before applyHotPatch.
                drainQueue(ownerQueue);
                sf.render();
                c.that(seenCustom.contains("onHostEvents"), "0-cap host ingress batch reached app");

                // 2. snapshotState / restoreState + StateFile persistence + null path lastError checks
                c.eq(sf.restoreState("init".getBytes(StandardCharsets.UTF_8)), NvRuntimeAbi.STATUS_OK, "reset state to init");
                c.eq(new String(sf.snapshotState(), StandardCharsets.UTF_8), "init", "initial snapshot");
                c.eq(sf.restoreState("restored-42".getBytes(StandardCharsets.UTF_8)), NvRuntimeAbi.STATUS_OK, "restoreState");
                c.eq(new String(sf.snapshotState(), StandardCharsets.UTF_8), "restored-42", "snapshot after restore");
                final Path stateFile = tmp.resolve("app.nv");
                c.eq(sf.saveStateFile(stateFile.toString(), 3), NvRuntimeAbi.STATUS_OK, "saveStateFile");
                c.eq(sf.restoreState("overwritten".getBytes(StandardCharsets.UTF_8)), NvRuntimeAbi.STATUS_OK, "overwrite state");
                c.eq(sf.restoreStateFile(stateFile.toString(), 3), NvRuntimeAbi.STATUS_OK, "restoreStateFile");
                c.eq(new String(sf.snapshotState(), StandardCharsets.UTF_8), "restored-42", "state file round-trip");
                c.eq(sf.clearStateFile(stateFile.toString()), NvRuntimeAbi.STATUS_OK, "clearStateFile");
                c.eq(sf.restoreStateFile(stateFile.toString(), 3), NvRuntimeAbi.STATUS_NOT_FOUND, "cleared state file absent");

                // Null paths must return INVALID_ARG AND update lastError()
                c.eq(NativeRuntime.tick(sf.handle(), 0f, null), NvRuntimeAbi.STATUS_OK, "clear lastError before null saveStateFile");
                c.eq(sf.saveStateFile(null, 1), NvRuntimeAbi.STATUS_INVALID_ARG, "null saveStateFile path");
                c.that(sf.lastError().contains("saveStateFile"), "null saveStateFile updates lastError");
                c.eq(NativeRuntime.tick(sf.handle(), 0f, null), NvRuntimeAbi.STATUS_OK, "clear lastError before null restoreStateFile");
                c.eq(sf.restoreStateFile(null, 1), NvRuntimeAbi.STATUS_INVALID_ARG, "null restoreStateFile path");
                c.that(sf.lastError().contains("restoreStateFile"), "null restoreStateFile updates lastError");
                c.eq(NativeRuntime.tick(sf.handle(), 0f, null), NvRuntimeAbi.STATUS_OK, "clear lastError before null clearStateFile");
                c.eq(sf.clearStateFile(null), NvRuntimeAbi.STATUS_INVALID_ARG, "null clearStateFile path");
                c.that(sf.lastError().contains("clearStateFile"), "null clearStateFile updates lastError");
                c.eq(NativeRuntime.tick(sf.handle(), 0f, null), NvRuntimeAbi.STATUS_OK, "clear lastError before null saveFrame0File");
                c.eq(sf.saveFrame0File(null, 0L, 0L), NvRuntimeAbi.STATUS_INVALID_ARG, "null saveFrame0File path");
                c.that(sf.lastError().contains("saveFrame0File"), "null saveFrame0File updates lastError");
                c.eq(NativeRuntime.tick(sf.handle(), 0f, null), NvRuntimeAbi.STATUS_OK, "clear lastError before null bootFrame0File");
                c.eq(sf.bootFrame0File(null, 0L, 0L), NvRuntimeAbi.STATUS_INVALID_ARG, "null bootFrame0File path");
                c.that(sf.lastError().contains("bootFrame0File"), "null bootFrame0File updates lastError");

                // 3. applyHotPatch (valid hot-patch DevStatus frame + malformed rejection)
                final BinWriter hotPatch = new BinWriter();
                final byte[] hotPatchMagic = "NV_HOT_PATCH\0\0\0\0".getBytes(StandardCharsets.US_ASCII);
                hotPatch.raw(hotPatchMagic, 0, hotPatchMagic.length);
                hotPatch.u8(4); // HOT_PATCH_VERSION v4
                hotPatch.u8(3); // DevStatus variant
                hotPatch.u32(2);
                hotPatch.raw("ok".getBytes(StandardCharsets.US_ASCII), 0, 2);
                hotPatch.u64(12L);
                final int beforePatch = seenCustom.size();
                final boolean[] patchChanged = new boolean[1];
                c.eq(sf.applyHotPatch(hotPatch.toByteArray(), patchChanged), NvRuntimeAbi.STATUS_OK, "applyHotPatch valid frame");
                c.that(patchChanged[0], "applyHotPatch outChanged reported true");
                c.that(seenCustom.size() == beforePatch + 1 && "onHotPatch".equals(seenCustom.get(beforePatch)),
                        "hot patch reached app");
                c.eq(sf.applyHotPatch(new byte[] {1, 2, 3}), NvRuntimeAbi.STATUS_INVALID_ARG, "bad hot patch rejected");

                // 4. measureSurface: error paths + finite baselines (showcase via Taffy) vs NaN baselines (NV_IFACE_LAYOUT)
                c.eq(NativeRuntime.tick(sf.handle(), 0f, null), NvRuntimeAbi.STATUS_OK, "clear lastError before null measure");
                c.eq(sf.measureSurface(0f, 0f, 200f, 400f, 0, null), NvRuntimeAbi.STATUS_INVALID_ARG, "null outMeasure rejected");
                c.that(sf.lastError().contains("measureSurface"), "null outMeasure sets lastError");
                c.eq(NativeRuntime.tick(sf.handle(), 0f, null), NvRuntimeAbi.STATUS_OK, "clear lastError before short measure");
                c.eq(sf.measureSurface(0f, 0f, 200f, 400f, 0, new float[3]), NvRuntimeAbi.STATUS_INVALID_ARG, "short outMeasure rejected");
                c.that(sf.lastError().contains("measureSurface"), "short outMeasure sets lastError");

                final float[] rawMeasure = new float[] {-1f, -1f, 999f, 999f};
                c.eq(sf.measureSurface(0f, 0f, 200f, 400f, NvRuntimeAbi.MEASURE_FLAG_DRY_RUN, rawMeasure),
                        NvRuntimeAbi.STATUS_OK, "measureSurface 4-float overwrite");
                c.that(Float.isFinite(rawMeasure[0]) && rawMeasure[0] > 0f && rawMeasure[0] <= 200f
                        && Float.isFinite(rawMeasure[1]) && rawMeasure[1] > 0f && rawMeasure[1] <= 400f,
                        "measureSurface respects [min,max] bounds");
                c.that(rawMeasure[2] != 999f && rawMeasure[3] != 999f,
                        "measureSurface overwrites baseline slots");
                final SurfaceMeasure dry = sf.measureSurface(
                        0f, 0f, 200f, 400f, NvRuntimeAbi.MEASURE_FLAG_DRY_RUN);
                c.that(dry != null && dry.width == rawMeasure[0] && dry.height == rawMeasure[1]
                        && Float.floatToIntBits(dry.firstBaseline) == Float.floatToIntBits(rawMeasure[2])
                        && Float.floatToIntBits(dry.lastBaseline) == Float.floatToIntBits(rawMeasure[3]),
                        "SurfaceMeasure wrapper mirrors JNI measureSurface output");
                final SurfaceMeasure finiteBase = new SurfaceMeasure(100f, 40f, 12f, 34f);
                c.that(finiteBase.hasFirstBaseline() && finiteBase.hasLastBaseline(),
                        "SurfaceMeasure finite baselines report true");
                final SurfaceMeasure ideal = sf.measureSurface(
                        0f, 0f, Float.POSITIVE_INFINITY, Float.POSITIVE_INFINITY,
                        NvRuntimeAbi.MEASURE_FLAG_DRY_RUN | NvRuntimeAbi.MEASURE_FLAG_IDEAL);
                c.that(ideal != null && Float.isFinite(ideal.width) && Float.isFinite(ideal.height),
                        "measureSurface ideal finite");

                // Separate surface with NV_IFACE_LAYOUT + NO NV_IFACE_COMPONENT:
                // proves NaN baselines from NV_IFACE_LAYOUT AND lastError() staying empty after render()!
                try (RuntimeSurface layoutSf = new RuntimeSurface(19, 360f, 800f, 1f, ownerQueue::add)) {
                    layoutSf.setFrameConsumer((s, surface) -> { /* consumed */ });
                    layoutSf.setEmittedEventConsumer(nv0v -> { /* listener active */ });
                    c.eq(layoutSf.attachApp(layoutOnlyApp.toString(), false), NvRuntimeAbi.STATUS_OK, "attach layout-only app");
                    c.that(layoutSf.render(), "render layout-only app (1st)");
                    c.eq(layoutSf.lastError(), "", "lastError stays empty after render without NV_IFACE_COMPONENT (1st)");
                    c.eq(layoutSf.setViewport(300f, 600f, 1f), NvRuntimeAbi.STATUS_OK, "resize layout-only app");
                    c.that(layoutSf.render(), "render layout-only app (2nd, cached unsupported)");
                    c.eq(layoutSf.lastError(), "", "lastError stays empty after render without NV_IFACE_COMPONENT (2nd)");
                    final SurfaceMeasure custom = layoutSf.measureSurface(
                            0f, 0f, 500f, 500f, NvRuntimeAbi.MEASURE_FLAG_DRY_RUN);
                    c.that(custom != null && custom.width == 123.5f && custom.height == 45.25f,
                            "NV_IFACE_LAYOUT measureSurface returns app dimensions");
                    c.that(custom != null && !custom.hasFirstBaseline() && !custom.hasLastBaseline()
                            && Float.isNaN(custom.firstBaseline) && Float.isNaN(custom.lastBaseline),
                            "NV_IFACE_LAYOUT measureSurface reports NaN baselines");
                }

                // 5. Frame-0 save / boot file & boot bytes
                // 5a. A surface carrying optional module tables (`nv.canvas`) encodes their schema hash
                //     so a core-only cold boot refuses it (`STATUS_NOT_FOUND`) instead of misreading rows.
                final Path modF0Path = tmp.resolve("frame0_mod.nv02");
                c.eq(sf.saveFrame0File(modF0Path.toString(), 0x1234L, 0x5678L), NvRuntimeAbi.STATUS_OK, "saveFrame0File (module tables)");
                try (RuntimeSurface modBooter = new RuntimeSurface(9, 360f, 800f, 2f, Runnable::run)) {
                    c.eq(modBooter.bootFrame0File(modF0Path.toString(), 0x1234L, 0x5678L),
                            NvRuntimeAbi.STATUS_NOT_FOUND, "bootFrame0File rejects non-core module schema hash");
                }
                // 5b. A core-only surface (`hot_v1.nv02`) round-trips through file and in-memory bytes.
                final Path f0Path = tmp.resolve("frame0.nv02");
                final ByteBuffer hotV1 = fx.frame("hot_v1.nv02");
                try (RuntimeSurface coreSf = new RuntimeSurface(10, 360f, 800f, 2f, Runnable::run)) {
                    c.eq(coreSf.submitFrame(hotV1, hotV1.remaining()), NvRuntimeAbi.STATUS_OK, "submit core-only frame");
                    c.eq(coreSf.saveFrame0File(f0Path.toString(), 0x1234L, 0x5678L), NvRuntimeAbi.STATUS_OK, "saveFrame0File");
                }
                final byte[] f0Bytes = Files.readAllBytes(f0Path);
                c.that(f0Bytes.length > 0, "frame0.nv02 non-empty");
                try (RuntimeSurface booter = new RuntimeSurface(8, 360f, 800f, 2f, ownerQueue::add)) {
                    final String[] bootedTitle = new String[1];
                    booter.setFrameConsumer((s, surface) -> {
                        final TableReader text = s.findTable(NvTables.Text.KEY);
                        if (text != null) {
                            for (int i = 1; i < s.nodeCapacity(); i++) {
                                if (!s.isLive(i)) continue;
                                final int r = s.rowOf(text, i);
                                if (r >= 0) {
                                    bootedTitle[0] = s.text(text, r, NvTables.Text.TEXT);
                                    break;
                                }
                            }
                        }
                    });
                    booter.setEmittedEventConsumer(nv0v -> { /* listener active on Frame-0 surface */ });
                    c.eq(booter.bootFrame0File(f0Path.toString(), 0x1234L, 0x5678L),
                            NvRuntimeAbi.STATUS_OK, "bootFrame0File matching metadata");
                    c.that(booter.render(), "render booted Frame-0 file");
                    c.eq(booter.lastError(), "", "Frame-0 render leaves lastError empty");
                    c.eq(bootedTitle[0], "generation one", "Frame-0 file scene live");
                    c.eq(booter.bootFrame0Bytes(f0Bytes, 0x9999L, 0x5678L),
                            NvRuntimeAbi.STATUS_NOT_FOUND, "bootFrame0Bytes rejects mismatched buildId");
                    c.eq(booter.bootFrame0Bytes(f0Bytes, 0x1234L, 0x5678L),
                            NvRuntimeAbi.STATUS_OK, "bootFrame0Bytes matching metadata");
                    c.that(booter.render(), "render booted Frame-0 bytes");
                }

                // 6. NV_IFACE_HOST = 5 thin bridge (sync OK, async PENDING + cross-thread complete, push, channel, + error paths)
                final AtomicLong pendingReqId = new AtomicLong();
                final AtomicInteger publishedChannel = new AtomicInteger();
                final AtomicInteger javaInvocations = new AtomicInteger();
                final byte[][] publishedPayload = new byte[1][];
                c.eq(sf.setHostCallbackBridge(new NativeRuntime.HostCallbackBridge() {
                    @Override
                    public int invoke(int serviceId, int methodId, long requestId, byte[] request, byte[][] outPayload) {
                        javaInvocations.incrementAndGet();
                        if (serviceId == 0x0010 && methodId == 1) {
                            outPayload[0] = "pong".getBytes(StandardCharsets.UTF_8);
                            return HybridRuntime.HostStatus.OK.code;
                        }
                        if (serviceId == 0x0010 && methodId == 2) {
                            pendingReqId.set(requestId);
                            return HybridRuntime.HostStatus.PENDING.code;
                        }
                        if (serviceId == 0x0010 && methodId == 3) {
                            outPayload[0] = "0123456789ABCDEF".getBytes(StandardCharsets.US_ASCII); // 16 bytes > 4-byte out_buf
                            return HybridRuntime.HostStatus.OK.code;
                        }
                        if (serviceId == 0x0010 && methodId == 4) {
                            outPayload[0] = null; // empty OK reply
                            return HybridRuntime.HostStatus.OK.code;
                        }
                        if (serviceId == 0x0010 && methodId == 5) {
                            throw new IllegalStateException("simulated host invoke failure");
                        }
                        return HybridRuntime.HostStatus.UNSUPPORTED.code;
                    }

                    @Override
                    public int publishChannel(int channelId, int flags, byte[] payload) {
                        javaInvocations.incrementAndGet();
                        if (channelId == 99) {
                            throw new IllegalStateException("simulated host publish failure");
                        }
                        publishedChannel.set(channelId);
                        publishedPayload[0] = payload;
                        return HybridRuntime.HostStatus.OK.code;
                    }
                }), NvRuntimeAbi.STATUS_OK, "install HostCallbackBridge");

                seenCustom.clear();
                seenPayloads.clear();
                c.eq(sf.send(r -> r.custom(0, 200L, "host_call_sync", "ping".getBytes(StandardCharsets.UTF_8))),
                        NvRuntimeAbi.STATUS_OK, "trigger sync host invoke");
                c.that(seenCustom.contains("onHostSyncReply"), "sync host reply emitted");
                final int syncIdx = seenCustom.indexOf("onHostSyncReply");
                if (syncIdx >= 0) {
                    final BinReader sr = new BinReader(seenPayloads.get(syncIdx));
                    final BinReader.ReadMark sm = sr.beginMap();
                    c.eq(sr.readMapKey(), "status", "sync status key");
                    c.eq(sr.readI64(), 0L, "sync status OK");
                    c.eq(sr.readMapKey(), "reply", "sync reply key");
                    c.eq(new String(sr.readBytes(), StandardCharsets.UTF_8), "pong", "sync reply payload");
                    sr.end(sm);
                }

                // HostCallbackBridge error & edge cases: BUFFER_TOO_SMALL, null outPayload[0], Java exceptions, null ptr+len>0
                seenCustom.clear();
                seenPayloads.clear();
                c.eq(sf.send(r -> r.custom(0, 205L, "host_call_small_buf", new byte[] {1})),
                        NvRuntimeAbi.STATUS_OK, "trigger BUFFER_TOO_SMALL host invoke");
                final int smallIdx = seenCustom.indexOf("onHostSmallBuf");
                c.that(smallIdx >= 0, "onHostSmallBuf emitted");
                if (smallIdx >= 0) {
                    final BinReader sr = new BinReader(seenPayloads.get(smallIdx));
                    final BinReader.ReadMark sm = sr.beginMap();
                    c.eq(sr.readMapKey(), "status", "small status key");
                    c.eq(sr.readI64(), HybridRuntime.HostStatus.BUFFER_TOO_SMALL.code, "BUFFER_TOO_SMALL status");
                    c.eq(sr.readMapKey(), "outLen", "small outLen key");
                    c.eq(sr.readI64(), 16L, "BUFFER_TOO_SMALL reports required 16 bytes");
                    sr.end(sm);
                }

                seenCustom.clear();
                seenPayloads.clear();
                c.eq(sf.send(r -> r.custom(0, 206L, "host_call_null_reply", new byte[] {1})),
                        NvRuntimeAbi.STATUS_OK, "trigger null outPayload[0] host invoke");
                final int nullRepIdx = seenCustom.indexOf("onHostNullReply");
                c.that(nullRepIdx >= 0, "onHostNullReply emitted");
                if (nullRepIdx >= 0) {
                    final BinReader sr = new BinReader(seenPayloads.get(nullRepIdx));
                    final BinReader.ReadMark sm = sr.beginMap();
                    c.eq(sr.readMapKey(), "status", "null reply status key");
                    c.eq(sr.readI64(), HybridRuntime.HostStatus.OK.code, "null outPayload[0] returns OK");
                    c.eq(sr.readMapKey(), "outLen", "null reply outLen key");
                    c.eq(sr.readI64(), 0L, "null outPayload[0] reports outLen 0");
                    sr.end(sm);
                }

                seenCustom.clear();
                seenPayloads.clear();
                c.eq(sf.send(r -> r.custom(0, 207L, "host_call_throw", new byte[] {1})),
                        NvRuntimeAbi.STATUS_OK, "trigger Java exception in invoke");
                final int throwIdx = seenCustom.indexOf("onHostThrow");
                c.that(throwIdx >= 0, "onHostThrow emitted");
                if (throwIdx >= 0) {
                    final BinReader sr = new BinReader(seenPayloads.get(throwIdx));
                    final BinReader.ReadMark sm = sr.beginMap();
                    c.eq(sr.readMapKey(), "status", "throw status key");
                    c.eq(sr.readI64(), HybridRuntime.HostStatus.INTERNAL_ERROR.code, "Java exception maps to INTERNAL_ERROR");
                    sr.end(sm);
                }

                seenCustom.clear();
                seenPayloads.clear();
                c.eq(sf.send(r -> r.custom(0, 208L, "host_publish_throw", new byte[] {1})),
                        NvRuntimeAbi.STATUS_OK, "trigger Java exception in publishChannel");
                final int pubThrowIdx = seenCustom.indexOf("onHostPublishThrow");
                c.that(pubThrowIdx >= 0, "onHostPublishThrow emitted");
                if (pubThrowIdx >= 0) {
                    final BinReader sr = new BinReader(seenPayloads.get(pubThrowIdx));
                    final BinReader.ReadMark sm = sr.beginMap();
                    c.eq(sr.readMapKey(), "status", "publish throw status key");
                    c.eq(sr.readI64(), HybridRuntime.HostStatus.INTERNAL_ERROR.code, "publishChannel exception maps to INTERNAL_ERROR");
                    sr.end(sm);
                }

                // Invalid slice (ptr == null, len > 0) rejected with NV_HOST_INVALID_ARG without calling Java!
                seenCustom.clear();
                seenPayloads.clear();
                final int invokesBeforeNullPtr = javaInvocations.get();
                c.eq(sf.send(r -> {
                    r.custom(0, 209L, "host_call_null_ptr", null);
                    r.custom(0, 210L, "host_publish_null_ptr", null);
                }), NvRuntimeAbi.STATUS_OK, "trigger null-ptr slice host calls");
                c.eq(javaInvocations.get(), invokesBeforeNullPtr, "null-ptr+len>0 never invokes Java");
                final int nullPtrIdx = seenCustom.indexOf("onHostNullPtr");
                if (nullPtrIdx >= 0) {
                    final BinReader sr = new BinReader(seenPayloads.get(nullPtrIdx));
                    final BinReader.ReadMark sm = sr.beginMap();
                    c.eq(sr.readMapKey(), "status", "null-ptr invoke status key");
                    c.eq(sr.readI64(), HybridRuntime.HostStatus.INVALID_ARG.code, "null-ptr invoke returns INVALID_ARG");
                    sr.end(sm);
                } else {
                    c.that(false, "onHostNullPtr emitted");
                }
                final int pubNullPtrIdx = seenCustom.indexOf("onHostPublishNullPtr");
                if (pubNullPtrIdx >= 0) {
                    final BinReader sr = new BinReader(seenPayloads.get(pubNullPtrIdx));
                    final BinReader.ReadMark sm = sr.beginMap();
                    c.eq(sr.readMapKey(), "status", "null-ptr publish status key");
                    c.eq(sr.readI64(), HybridRuntime.HostStatus.INVALID_ARG.code, "null-ptr publish returns INVALID_ARG");
                    sr.end(sm);
                } else {
                    c.that(false, "onHostPublishNullPtr emitted");
                }

                c.eq(sf.send(r -> r.custom(0, 201L, "host_publish", "msg".getBytes(StandardCharsets.UTF_8))),
                        NvRuntimeAbi.STATUS_OK, "trigger outbound channel publish");
                c.eq(publishedChannel.get(), 42, "outbound channel id");
                c.eq(new String(publishedPayload[0], StandardCharsets.UTF_8), "msg", "outbound channel payload");

                seenCustom.clear();
                seenPayloads.clear();
                c.eq(sf.send(r -> r.custom(0, 202L, "host_call_async", new byte[] {1})),
                        NvRuntimeAbi.STATUS_OK, "trigger async PENDING host invoke");
                c.that(pendingReqId.get() != 0L, "PENDING captured host requestId");

                // Complete from a background thread (small stack-buffer + large >512B heap-fallback + null byte[])
                final byte[] largePayload = new byte[1024];
                Arrays.fill(largePayload, (byte) 0x5A);
                final int[] workerStatuses = new int[5];
                final Thread worker = new Thread(() -> {
                    workerStatuses[0] = sf.hostIngress().completeHostRequest(
                            pendingReqId.get(), HybridRuntime.HostStatus.OK.code, "async-ok".getBytes(StandardCharsets.UTF_8));
                    workerStatuses[1] = sf.hostIngress().pushHostEvent(0x0014, 7, new byte[] {9, 9});
                    workerStatuses[2] = sf.hostIngress().publishHostChannel(42, 1, largePayload);
                    workerStatuses[3] = sf.hostIngress().pushHostEvent(0x0014, 8, (byte[]) null);
                    workerStatuses[4] = sf.hostIngress().publishHostChannel(43, 0, new byte[0]);
                });
                worker.start();
                worker.join();
                for (int i = 0; i < workerStatuses.length; i++) {
                    c.eq(workerStatuses[i], NvRuntimeAbi.STATUS_OK, "cross-thread byte[] host ingress #" + i);
                }

                seenCustom.clear();
                seenPayloads.clear();
                drainQueue(ownerQueue);
                sf.render();
                c.that(seenCustom.contains("onHostEvents"), "tick drained NVHB host event batch into app");

                // Honest off-thread owner-thread guards: verify lastError is EMPTY before EACH individual
                // off-thread probe so no earlier refusal can mask a missing guard!
                final long h = sf.handle();
                final Runnable[] probes = new Runnable[] {
                    () -> c.eq(NativeRuntime.setProps(h, null, 0, null), NvRuntimeAbi.STATUS_INVALID_ARG, "off-thread setProps"),
                    () -> c.eq(NativeRuntime.measureSurface(h, 0f, 0f, 100f, 100f, 0, new float[4]),
                            NvRuntimeAbi.STATUS_INVALID_ARG, "off-thread measureSurface"),
                    () -> c.eq(NativeRuntime.applyHotPatch(h, null, 0, null),
                            NvRuntimeAbi.STATUS_INVALID_ARG, "off-thread applyHotPatch"),
                    () -> c.eq(NativeRuntime.setHostCallbackBridge(h, null),
                            NvRuntimeAbi.STATUS_INVALID_ARG, "off-thread setHostCallbackBridge"),
                    () -> c.eq(NativeRuntime.setIntrinsicSizeInvalidatedListener(h, null),
                            NvRuntimeAbi.STATUS_INVALID_ARG, "off-thread setIntrinsicSizeInvalidatedListener"),
                };
                for (int p = 0; p < probes.length; p++) {
                    c.eq(NativeRuntime.tick(h, 0f, null), NvRuntimeAbi.STATUS_OK, "clear error before off-thread probe " + p);
                    c.eq(sf.lastError(), "", "lastError clean before off-thread probe " + p);
                    final int idx = p;
                    final Thread badThread = new Thread(() -> probes[idx].run());
                    badThread.start();
                    badThread.join();
                    c.that(sf.lastError().contains("owner thread"), "owner sees off-thread refusal for probe " + p);
                }

                c.eq(sf.setHostCallbackBridge(null), NvRuntimeAbi.STATUS_OK, "clear HostCallbackBridge");
                c.eq(sf.setIntrinsicSizeInvalidatedListener(null), NvRuntimeAbi.STATUS_OK, "clear intrinsic listener");
            }

            // Closed RuntimeSurface.directEventEmit must return NvModStatus::InvalidArg (-4), not +1 (OkNone).
            c.eq(closedSurface.hostIngress().directEventEmit(0, 0, 1, 1, 0, null), io.github.nativeview.host.generated.NvAbi.MOD_INVALID_ARG,
                    "closed directEventEmit returns MOD_INVALID_ARG (-4)");
            // Null-clearing teardown calls on a closed RuntimeSurface must be idempotent no-ops, while non-null throws.
            c.eq(closedSurface.setTextMeasurer(null), NvRuntimeAbi.STATUS_OK, "closed setTextMeasurer(null) is no-op");
            c.eq(closedSurface.setHostCallbackBridge(null), NvRuntimeAbi.STATUS_OK, "closed setHostCallbackBridge(null) is no-op");
            c.eq(closedSurface.setIntrinsicSizeInvalidatedListener(null), NvRuntimeAbi.STATUS_OK,
                    "closed setIntrinsicSizeInvalidatedListener(null) is no-op");
            c.throwsAny(() -> closedSurface.setTextMeasurer((t, s, w, m, o) -> {}), "closed non-null setTextMeasurer throws");
            c.throwsAny(() -> closedSurface.setIntrinsicSizeInvalidatedListener(() -> {}),
                    "closed non-null setIntrinsicSizeInvalidatedListener throws");
        } finally {
            Files.walk(tmp).sorted((a, b) -> b.compareTo(a)).forEach(p -> p.toFile().delete());
        }
    }

    /**
     * Proves `RuntimeSurface.close()` has no AB-BA deadlock with in-flight cross-thread callbacks:
     * a worker thread triggers `WakeBridge` -> `onWake` (holding `WakeBridge`'s read lock) and
     * calls `isPaired()` / `completeHostRequest()` / `pushHostEvent()` / `publishHostChannel()`
     * (all acquiring `handleLock`) while the owner thread concurrently runs `close()`.
     */
    static void closeDeadlockRegression(Expect c, Path showcaseApp) throws Exception {
        final CountDownLatch inWakeCallback = new CountDownLatch(1);
        final AtomicBoolean callbackSawHandleLockCalls = new AtomicBoolean(false);
        final RuntimeSurface[] holder = new RuntimeSurface[1];

        final RuntimeSurface sf = new RuntimeSurface(21, 360f, 800f, 1f, task -> {
            if (holder[0] == null) return;
            if (inWakeCallback.getCount() == 0) return;
            inWakeCallback.countDown();
            try {
                // Give owner thread time to enter `close()` and block on draining `WakeBridge`.
                Thread.sleep(40);
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            }
            // If `close()` held `handleLock` while clearing callbacks, these would AB-BA deadlock!
            holder[0].isPaired();
            holder[0].hostIngress().completeHostRequest(1L, HybridRuntime.HostStatus.OK.code, new byte[] {1});
            holder[0].hostIngress().pushHostEvent(0x0010, 1, new byte[] {2});
            holder[0].hostIngress().publishHostChannel(1, 0, new byte[] {3});
            callbackSawHandleLockCalls.set(true);
        });
        holder[0] = sf;
        c.eq(sf.attachApp(showcaseApp.toString(), false), NvRuntimeAbi.STATUS_OK, "deadlock test attach");

        final long h = sf.handle();
        final Thread worker = new Thread(() -> {
            // Bypass `RuntimeSurface.pushHostEvent`'s `handleLock` (matching a native/pairing
            // background thread) so `worker` acquires `WakeBridge.read -> handleLock` while the
            // owner thread runs `close()`, honestly exercising AB-BA lock inversion.
            NativeRuntime.pushHostEvent(h, 0x0010, 99, new byte[] {7});
        });
        worker.start();

        c.that(inWakeCallback.await(5, TimeUnit.SECONDS), "worker entered wake callback");
        sf.close();
        worker.join(5000);
        c.that(!worker.isAlive(), "worker exited without AB-BA deadlock during close()");
        c.that(callbackSawHandleLockCalls.get(), "in-flight wake callback completed handleLock calls cleanly");
        c.eq(sf.handle(), 0L, "surface closed cleanly");
    }

    static void attachAppSymbolEndToEnd(Expect c, Path showcaseApp) {
        final ConcurrentLinkedQueue<Runnable> queue = new ConcurrentLinkedQueue<>();
        try (RuntimeSurface sf = new RuntimeSurface(23, 360f, 800f, 1f, queue::add)) {
            sf.setFrameConsumer((s, surface) -> { /* consumed */ });
            c.eq(sf.attachAppSymbol(showcaseApp.toString(), "nv_get_interface_mock_alt", false),
                    NvRuntimeAbi.STATUS_OK, "attachAppSymbol custom exported symbol");
            c.that(sf.render(), "render after attachAppSymbol");
            c.eq(sf.restoreState("carry-sym".getBytes(StandardCharsets.UTF_8)),
                    NvRuntimeAbi.STATUS_OK, "seed state before symbol reload");
            c.eq(sf.attachAppSymbol(showcaseApp.toString(), "nv_get_interface_mock_alt", true),
                    NvRuntimeAbi.STATUS_OK, "reload same symbol with carryState=true");
            c.eq(new String(sf.snapshotState(), StandardCharsets.UTF_8),
                    "carry-sym", "attachAppSymbol preserved state across reload");
            // Strict symbol validation rejects non-nv_get_interface*, empty suffix, and embedded NULs.
            c.eq(sf.attachAppSymbol(showcaseApp.toString(), "exit", false),
                    NvRuntimeAbi.STATUS_INVALID_ARG, "arbitrary libc symbol rejected");
            c.eq(sf.attachAppSymbol(showcaseApp.toString(), "nv_get_interface_", false),
                    NvRuntimeAbi.STATUS_INVALID_ARG, "empty suffix rejected");
            c.eq(sf.attachAppSymbol(showcaseApp.toString(), "nv_get_interface_mock_alt\u0000evil", false),
                    NvRuntimeAbi.STATUS_INVALID_ARG, "embedded NUL symbol rejected");
            c.eq(sf.attachAppSymbol("", "exit", false),
                    NvRuntimeAbi.STATUS_INVALID_ARG, "in-process arbitrary symbol rejected");
            // Valid format but absent symbol returns NOT_FOUND; live app & state remain intact.
            c.eq(sf.attachAppSymbol(showcaseApp.toString(), "nv_get_interface_missing_xyz", false),
                    NvRuntimeAbi.STATUS_NOT_FOUND, "missing valid-format symbol returns NOT_FOUND");
            c.eq(new String(sf.snapshotState(), StandardCharsets.UTF_8),
                    "carry-sym", "failed symbol lookup leaves live app untouched");
            // Failing interface (returns NULL for NV_IFACE_SURFACE) returns UNSUPPORTED and preserves live app.
            c.eq(sf.attachAppSymbol(showcaseApp.toString(), "nv_get_interface_mock_null", true),
                    NvRuntimeAbi.STATUS_UNSUPPORTED, "null-surface symbol returns UNSUPPORTED");
            c.eq(new String(sf.snapshotState(), StandardCharsets.UTF_8),
                    "carry-sym", "failing interface preserves live app state");
            c.eq(sf.attachAppSymbol("/nonexistent/libmissing.so", "nv_get_interface_mock_alt", false),
                    NvRuntimeAbi.STATUS_IO, "missing library returns STATUS_IO");
            c.eq(sf.attachAppSymbol(showcaseApp.toString(), null, true),
                    NvRuntimeAbi.STATUS_OK, "null symbol defaults to nv_get_interface via load_app_module_symbol");
            c.eq(new String(sf.snapshotState(), StandardCharsets.UTF_8),
                    "carry-sym", "default symbol reload carried state");
            // Detach + re-attach custom symbol cleanly.
            c.eq(sf.detachApp(), NvRuntimeAbi.STATUS_OK, "detach after custom symbol");
            c.eq(sf.attachAppSymbol(showcaseApp.toString(), "nv_get_interface_mock_alt", false),
                    NvRuntimeAbi.STATUS_OK, "re-attach custom symbol after detach");
            c.that(sf.render(), "render after re-attach");
            // Cross-thread memory pressure JNI path + invalid level rejection.
            final long[] report = new long[] {-1L, -1L, -1L};
            c.eq(sf.notifyMemoryPressure(NvAbi.MEMORY_PRESSURE_MODERATE, report),
                    NvRuntimeAbi.STATUS_OK, "notifyMemoryPressure MODERATE");
            c.that(report[0] >= 0L && report[1] >= 0L && report[2] >= 0L, "notifyMemoryPressure populates report");
            c.eq(sf.notifyMemoryPressure(NvAbi.MEMORY_PRESSURE_CRITICAL),
                    NvRuntimeAbi.STATUS_OK, "notifyMemoryPressure CRITICAL without report");
            c.eq(sf.notifyMemoryPressure(0), NvRuntimeAbi.STATUS_INVALID_ARG, "notifyMemoryPressure invalid 0");
            c.eq(sf.notifyMemoryPressure(256), NvRuntimeAbi.STATUS_INVALID_ARG, "notifyMemoryPressure out-of-u8");
        }
    }

    static String title(Fixtures.Scene scene, Fixtures fx) {
        final SceneReader s = scene.acquire();
        final TableReader text = s.findTable(NvTables.Text.KEY);
        final int r = text == null ? -1 : s.rowOf(text, s.resolve(fx.id("title")));
        final String out = r < 0 ? null : s.text(text, r, NvTables.Text.TEXT);
        scene.release();
        return out;
    }
}
