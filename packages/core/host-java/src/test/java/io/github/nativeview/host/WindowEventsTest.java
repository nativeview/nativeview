package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** {@link WindowEvents} payloads and the host-environment report that follows a {@link SlotRegistry}. */
final class WindowEventsTest {
    private WindowEventsTest() {}

    static void run(Check c) {
        hostEnvironmentEncoding(c);
        appearance(c);
        insetEncoding(c);
        displayCornersEncoding(c);
        registryKeys(c);
        report(c);
    }

    private static void appearance(Check c) {
        final List<Integer> events = new ArrayList<>();
        final List<Long> words = new ArrayList<>();
        WindowEvents.AppearancePublisher out = new WindowEvents.AppearancePublisher((service, event, payload) -> {
            c.eq(service, NvAbi.SERVICE_WINDOW, "appearance window service");
            c.eq(payload.length, event == NvAbi.EVENT_WINDOW_COLOR_SCHEME
                    ? NvAbi.WINDOW_COLOR_SCHEME_BYTES : NvAbi.WINDOW_HIGH_CONTRAST_BYTES, "appearance word length");
            events.add(event);
            words.add(readLe(payload, 0, payload.length));
        });
        final int scheme = NvAbi.EVENT_WINDOW_COLOR_SCHEME, contrast = NvAbi.EVENT_WINDOW_HIGH_CONTRAST;
        final long light = NvRuntimeAbi.COLOR_SCHEME_LIGHT, dark = NvRuntimeAbi.COLOR_SCHEME_DARK;
        c.that(out.sync(false, false), "initial light, normal contrast is explicit");
        out.sourceStarted();
        c.that(!out.sync(false, false), "first app inherits seed with no extra frame");
        c.that(out.sync(true, false), "night mode changed");
        c.that(out.sync(true, true), "only contrast changed");
        c.that(out.sync(false, false), "two changes share one flush");
        c.that(events.equals(List.of(scheme, contrast, scheme, contrast, scheme, contrast)), "only changed events");
        c.that(words.equals(List.of(light, 0L, dark, 1L, light, 0L)), "little-endian appearance words");
        out.sourceStarted();
        c.eq(events.size(), 8, "replacement app receives both values");
        out.reset();
        out.replay();
        c.eq(events.size(), 8, "detached window cannot replay stale values");
        c.that(out.sync(false, false), "same appearance is sent again on reattach");
        c.eq(events.size(), 10, "reattach sends exactly two values");
    }

    private static void hostEnvironmentEncoding(Check c) {
        c.eq(NvAbi.HOST_TOOLKIT_ANDROID_COMPOSE, 5L, "HOST_TOOLKIT_ANDROID_COMPOSE == 5");
        c.eq(NvAbi.HOST_TOOLKIT_ANDROID_VIEWS, 6L, "HOST_TOOLKIT_ANDROID_VIEWS == 6");

        final byte[] empty = WindowEvents.encodeHostEnvironment(NvAbi.HOST_TOOLKIT_ANDROID_VIEWS, new long[0]);
        c.that(Arrays.equals(empty, new byte[] {6, 0, 0, 0, 0, 0, 0, 0}), "empty key list: header only");

        // Unsigned keys keep all 64 bits, little-endian, in the given order.
        final byte[] two = WindowEvents.encodeHostEnvironment(NvAbi.HOST_TOOLKIT_ANDROID_COMPOSE,
                new long[] {0x0102030405060708L, 0xF0E0D0C0B0A09080L});
        c.that(Arrays.equals(two, new byte[] {
                5, 0, 0, 0, 2, 0, 0, 0,
                8, 7, 6, 5, 4, 3, 2, 1,
                (byte) 0x80, (byte) 0x90, (byte) 0xA0, (byte) 0xB0, (byte) 0xC0, (byte) 0xD0, (byte) 0xE0, (byte) 0xF0,
        }), "two keys: LE header + LE u64 keys, high bit kept");

        final byte[] key = WindowEvents.encodeHostEnvironment(0, new long[] {Key64.of("nv.select").value()});
        c.eq(readLe(key, NvAbi.HOST_ENVIRONMENT_HEADER_BYTES, 8), Xxh64.constId("nv.select"), "key is the table's Key64");

        // Past the ABI maximum, keys are dropped and the count says so.
        final long[] many = new long[NvAbi.HOST_ENVIRONMENT_MAX_TABLES + 3];
        for (int i = 0; i < many.length; i++) many[i] = i + 1L;
        final byte[] capped = WindowEvents.encodeHostEnvironment(NvAbi.HOST_TOOLKIT_ANDROID_VIEWS, many);
        c.eq(capped.length, NvAbi.HOST_ENVIRONMENT_HEADER_BYTES + NvAbi.HOST_ENVIRONMENT_MAX_TABLES * 8L, "capped length");
        c.eq(readLe(capped, 4, 4), NvAbi.HOST_ENVIRONMENT_MAX_TABLES, "capped count");
        c.eq(readLe(capped, capped.length - 8, 8), NvAbi.HOST_ENVIRONMENT_MAX_TABLES, "last kept key is the 128th");
    }

    /** What the OS reports is copied into the generated records; the Rust runtime cleans and interprets it. */
    private static void insetEncoding(Check c) {
        final List<byte[]> payloads = new ArrayList<>();
        final List<Integer> events = new ArrayList<>();
        final WindowEvents.InsetsPublisher out = new WindowEvents.InsetsPublisher((service, event, payload) -> {
            c.eq(service, NvAbi.SERVICE_WINDOW, "window service");
            events.add(event);
            payloads.add(payload.clone());
        });

        out.keyboard(320.5f, true, 250, false);
        final byte[] kb = payloads.get(0);
        c.eq(events.get(0), NvAbi.EVENT_WINDOW_KEYBOARD_INSETS, "keyboard event");
        c.eq(kb.length, NvAbi.WINDOW_KEYBOARD_INSETS_BYTES, "keyboard payload length");
        c.that(f32(kb, 0) == 320.5f, "keyboard height f32");
        c.eq(readLe(kb, 4, 2), 250, "keyboard duration u16");
        c.eq(readLe(kb, 6, 2), NvAbi.KEYBOARD_INSET_FLAG_VISIBLE, "keyboard flags u16");
        out.keyboard(320.5f, true, 250, false);
        c.eq(payloads.size(), 1, "an identical record is not pushed again");
        out.keyboard(320.5f, false, 99_999, true);
        final byte[] hidden = payloads.get(1);
        c.eq(readLe(hidden, 0, 4), 0, "a hidden keyboard has no height");
        c.eq(readLe(hidden, 4, 2), 0xFFFF, "duration fits u16");
        c.eq(readLe(hidden, 6, 2), NvAbi.KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE, "resize flag without VISIBLE");
        out.keyboard(0f, false, -5, true);
        c.eq(readLe(payloads.get(2), 4, 2), 0, "negative duration -> 0");

        out.safeArea(24f, 1f, 2f, 8.25f);
        final byte[] safe = payloads.get(3);
        c.eq(events.get(3), NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS, "safe-area event");
        c.eq(safe.length, NvAbi.WINDOW_SAFE_AREA_INSETS_BYTES, "safe-area payload length");
        c.that(f32(safe, 0) == 24f && f32(safe, 4) == 1f && f32(safe, 8) == 2f && f32(safe, 12) == 8.25f, "edges in order");

        final float[] window = {36f, 1f, 2f, 3f, 392f, 852f, 4f, 5f, 380f, 840f};
        c.eq(window.length, WindowEvents.WINDOW_FIELDS, "window fields");
        final float[] rects = new float[5 * 4];
        for (int i = 0; i < rects.length; i++) rects[i] = i;
        out.displayCutout(window, NvAbi.DISPLAY_CUTOUT_FLAG_WATERFALL, 5, rects);
        final byte[] cutout = payloads.get(4);
        c.eq(events.get(4), NvAbi.EVENT_WINDOW_DISPLAY_CUTOUT_REPORT, "cutout report event");
        c.eq(cutout.length, NvAbi.DISPLAY_CUTOUT_REPORT_BYTES, "cutout report length");
        for (int i = 0; i < window.length; i++) c.that(f32(cutout, i * 4) == window[i], "window field " + i);
        c.eq(readLe(cutout, NvAbi.DISPLAY_CUTOUT_REPORT_OFFSET_FLAGS, 2), NvAbi.DISPLAY_CUTOUT_FLAG_WATERFALL, "flags");
        c.eq(readLe(cutout, NvAbi.DISPLAY_CUTOUT_REPORT_OFFSET_RECT_COUNT, 4), NvAbi.DISPLAY_CUTOUT_MAX_RECTS, "at most four rects");
        final int last = NvAbi.DISPLAY_CUTOUT_REPORT_OFFSET_RECTS + 3 * NvAbi.SIZEOF_DISPLAY_CUTOUT_RECT;
        c.that(f32(cutout, last) == 12f && f32(cutout, last + 12) == 15f, "last rect");
        c.eq(cutout[last + NvAbi.DISPLAY_CUTOUT_RECT_OFFSET_KIND], NvAbi.DISPLAY_CUTOUT_KIND_NONE, "the runtime classifies");
        out.displayCutout(window, 0, 0, rects);
        c.eq(readLe(payloads.get(5), NvAbi.DISPLAY_CUTOUT_REPORT_OFFSET_RECTS, 4), 0, "no rect of the last report stays");

        out.displayCutout(window, 0, -1, rects);
        c.eq(payloads.size(), 6, "a negative count is no rect, the same record");

        out.reset();
        out.displayCutout(window, 0, 0, rects);
        c.eq(payloads.size(), 7, "reset pushes the same record again");
    }

    private static void displayCornersEncoding(Check c) {
        c.eq(NvAbi.EVENT_WINDOW_DISPLAY_CORNERS, 8L, "EVENT_WINDOW_DISPLAY_CORNERS == 8");
        c.eq(NvAbi.WINDOW_DISPLAY_CORNERS_BYTES, 20L, "WINDOW_DISPLAY_CORNERS_BYTES == 20");

        final byte[] encoded = WindowEvents.encodeDisplayCorners(12.5f, 24f, 36.25f, 48f, true);
        c.eq(encoded.length, NvAbi.WINDOW_DISPLAY_CORNERS_BYTES, "encoded display corners length");
        c.that(f32(encoded, NvAbi.DISPLAY_CORNER_RADII_OFFSET_TOP_LEFT) == 12.5f, "tl");
        c.that(f32(encoded, NvAbi.DISPLAY_CORNER_RADII_OFFSET_TOP_RIGHT) == 24f, "tr");
        c.that(f32(encoded, NvAbi.DISPLAY_CORNER_RADII_OFFSET_BOTTOM_RIGHT) == 36.25f, "br");
        c.that(f32(encoded, NvAbi.DISPLAY_CORNER_RADII_OFFSET_BOTTOM_LEFT) == 48f, "bl");
        c.eq(readLe(encoded, NvAbi.DISPLAY_CORNER_RADII_OFFSET_CONTINUOUS, 4), 1L, "continuous true");

        final byte[] dirty = WindowEvents.encodeDisplayCorners(Float.NaN, -5f, Float.POSITIVE_INFINITY, -0.0f, false);
        for (int i = 0; i < 4; i++) {
            c.eq(readLe(dirty, i * 4, 4), 0L, "dirty corner " + i + " sanitized to +0.0f bits");
        }
        c.eq(readLe(dirty, NvAbi.DISPLAY_CORNER_RADII_OFFSET_CONTINUOUS, 4), 0L, "continuous false");

        // Surface masking: flush edges within 1.0dp tolerance keep corners; non-flush edges zero them.
        final float[] raw = {44f, 42f, 36f, 34f};
        final float[] out = new float[4];

        WindowEvents.maskDisplayCornersForSurface(raw, 400f, 800f, 0f, 0f, 400f, 800f, out);
        c.that(Arrays.equals(out, raw), "full-screen keeps all four corners");

        WindowEvents.maskDisplayCornersForSurface(raw, 400f, 800f, 0.5f, 1.0f, 399f, 798.5f, out);
        c.that(Arrays.equals(out, raw), "within 1.0dp tolerance keeps all four corners");

        WindowEvents.maskDisplayCornersForSurface(raw, 400f, 800f, 1.1f, 0f, 398.9f, 800f, out);
        c.that(Arrays.equals(out, new float[] {0f, 42f, 36f, 0f}), "left inset past 1.0dp masks tl/bl");

        WindowEvents.maskDisplayCornersForSurface(raw, 400f, 800f, 0f, 0f, 400f, 400f, out);
        c.that(Arrays.equals(out, new float[] {44f, 42f, 0f, 0f}), "top split keeps tl/tr");

        WindowEvents.maskDisplayCornersForSurface(raw, 400f, 800f, 0f, 400f, 400f, 400f, out);
        c.that(Arrays.equals(out, new float[] {0f, 0f, 36f, 34f}), "bottom split keeps br/bl");

        WindowEvents.maskDisplayCornersForSurface(raw, 400f, 800f, 20f, 80f, 360f, 640f, out);
        c.that(Arrays.equals(out, new float[] {0f, 0f, 0f, 0f}), "inset card zeroes all four corners");

        WindowEvents.maskDisplayCornersForSurface(raw, 400f, 800f, 0f, -50f, 400f, 800f, out);
        c.that(Arrays.equals(out, new float[] {0f, 0f, 0f, 0f}), "scrolled past top edge is not flush");

        WindowEvents.maskDisplayCornersForSurface(raw, 0f, 800f, 0f, 0f, 400f, 800f, out);
        c.that(Arrays.equals(out, new float[] {0f, 0f, 0f, 0f}), "zero window width zeroes corners");

        // Finite-sum overflow (`sx + sw` or `sy + sh` overflowing to Infinity) zeroes all corners.
        WindowEvents.maskDisplayCornersForSurface(raw, 400f, 800f, 0f, 0f, 400f, 800f, out);
        WindowEvents.maskDisplayCornersForSurface(raw, 400f, 800f, Float.MAX_VALUE, 0f, Float.MAX_VALUE, 800f, out);
        c.that(Arrays.equals(out, new float[] {0f, 0f, 0f, 0f}), "sx + sw overflow zeroes corners");
        WindowEvents.maskDisplayCornersForSurface(raw, 400f, 800f, 0f, 0f, 400f, 800f, out);
        WindowEvents.maskDisplayCornersForSurface(raw, 400f, 800f, 0f, Float.MAX_VALUE, 400f, Float.MAX_VALUE, out);
        c.that(Arrays.equals(out, new float[] {0f, 0f, 0f, 0f}), "sy + sh overflow zeroes corners");
        WindowEvents.maskDisplayCornersForSurface(raw, 400f, 800f, 0f, 0f, 400f, 800f, out);
        WindowEvents.maskDisplayCornersForSurface(raw, 400f, 800f, Float.MAX_VALUE, Float.MAX_VALUE, Float.MAX_VALUE, Float.MAX_VALUE, out);
        c.that(Arrays.equals(out, new float[] {0f, 0f, 0f, 0f}), "both edges overflow zeroes corners");

        final float[] alias = {44f, -3f, Float.NaN, 34f};
        WindowEvents.maskDisplayCornersForSurface(alias, 400f, 800f, 0f, 0f, 200f, 800f, alias);
        c.that(Arrays.equals(alias, new float[] {44f, 0f, 0f, 34f}), "in-place aliasing and sanitization");

        // InsetsPublisher deduplication, reset, and zero steady-state allocations.
        final List<byte[]> pushes = new ArrayList<>();
        final List<Integer> events = new ArrayList<>();
        final WindowEvents.InsetsPublisher pub = new WindowEvents.InsetsPublisher((service, event, payload) -> {
            c.eq(service, NvAbi.SERVICE_WINDOW, "displayCorners service");
            events.add(event);
            pushes.add(payload.clone());
        });
        pub.displayCorners(44f, 44f, 32f, 32f, false);
        c.eq(pushes.size(), 1, "initial display corners push");
        c.eq(events.get(0), NvAbi.EVENT_WINDOW_DISPLAY_CORNERS, "display corners event id");
        c.that(Arrays.equals(pushes.get(0), WindowEvents.encodeDisplayCorners(44f, 44f, 32f, 32f, false)), "exact bytes");

        pub.displayCorners(44f, 44f, 32f, 32f, false);
        c.eq(pushes.size(), 1, "identical display corners deduplicated");

        pub.displayCorners(44f, 44f, 32f, 32f, true);
        c.eq(pushes.size(), 2, "continuity flip pushes");

        pub.displayCorners(0f, -0f, Float.NaN, -1f, false);
        c.eq(pushes.size(), 3, "sanitized zero pushes");
        pub.displayCorners(0f, 0f, 0f, 0f, false);
        c.eq(pushes.size(), 3, "dirty equivalent deduplicates against clean zero");

        pub.reset();
        pub.displayCorners(0f, 0f, 0f, 0f, false);
        c.eq(pushes.size(), 4, "reset forces re-push");

        if (Alloc.supported()) {
            final WindowEvents.InsetsPublisher noopPub = new WindowEvents.InsetsPublisher((s, e, p) -> {});
            noopPub.displayCorners(44f, 44f, 32f, 32f, false);
            for (int i = 0; i < 64; i++) noopPub.displayCorners(44f, 44f, 32f, 32f, false);
            final long allocBytes = Alloc.bytes(() -> {
                for (int i = 0; i < 64; i++) {
                    noopPub.displayCorners(44f, 44f, 32f, 32f, false);
                }
            });
            c.eq(allocBytes, 0L, "steady-state displayCorners allocates 0 bytes");
        }
    }

    private static float f32(byte[] bytes, int off) {
        return Float.intBitsToFloat((int) readLe(bytes, off, 4));
    }

    private static void registryKeys(Check c) {
        final SlotRegistry<String> reg = new SlotRegistry<>();
        c.eq(reg.tableKeys().length, 0, "empty registry has no keys");
        final List<String> changes = new ArrayList<>();
        final SlotRegistry.Subscription sub = reg.onKeysChanged(() -> changes.add("changed"));
        reg.register(Key64.of("nv.select"), "select");
        reg.register(Key64.of("nv.toggle"), "toggle");
        c.that(Arrays.equals(reg.tableKeys(), new long[] {Key64.of("nv.select").value(), Key64.of("nv.toggle").value()}),
                "keys in registration order");
        c.eq(changes.size(), 2, "each new key notifies");
        reg.register(Key64.of("nv.select"), "select v2");
        c.eq(changes.size(), 2, "replacing a key's leaf does not change the key set");
        c.eq(reg.tableKeys().length, 2, "replaced key counted once");

        final SlotRegistry<String> other = new SlotRegistry<>();
        other.register(Key64.of("nv.slider"), "slider");
        other.register(Key64.of("nv.toggle"), "toggle");
        reg.registerAll(other);
        c.eq(changes.size(), 3, "registerAll notifies once per new key");

        sub.close();
        sub.close();
        reg.register(Key64.of("nv.stepper"), "stepper");
        c.eq(changes.size(), 3, "closed subscription stops (idempotent close)");
        c.eq(reg.tableKeys().length, 4, "keys still tracked after the subscription closes");
    }

    private static void report(Check c) {
        final SlotRegistry<String> reg = new SlotRegistry<>();
        reg.register(Key64.of("nv.select"), "select");
        final List<byte[]> payloads = new ArrayList<>();
        final SlotRegistry.Subscription sub = WindowEvents.reportHostEnvironment(NvAbi.HOST_TOOLKIT_ANDROID_VIEWS, reg,
                (service, event, payload) -> {
                    c.eq(service, NvAbi.SERVICE_WINDOW, "report service");
                    c.eq(event, NvAbi.EVENT_WINDOW_HOST_ENVIRONMENT, "report event");
                    payloads.add(payload);
                });
        c.eq(payloads.size(), 1, "reports at once");
        c.that(Arrays.equals(payloads.get(0),
                WindowEvents.encodeHostEnvironment(NvAbi.HOST_TOOLKIT_ANDROID_VIEWS, new long[] {Key64.of("nv.select").value()})),
                "initial report carries the registered key");
        reg.register(Key64.of("nv.segmented_control"), "segmented");
        c.eq(payloads.size(), 2, "reports again on a new key");
        c.eq(readLe(payloads.get(1), 4, 4), 2, "second report carries both keys");
        c.eq(readLe(payloads.get(1), NvAbi.HOST_ENVIRONMENT_HEADER_BYTES + 8, 8),
                Key64.of("nv.segmented_control").value(), "second report appends the new key");
        reg.register(Key64.of("nv.select"), "select v2");
        c.eq(payloads.size(), 2, "no report when the key set is unchanged");
        sub.close();
        reg.register(Key64.of("nv.slider"), "slider");
        c.eq(payloads.size(), 2, "no report after close");
    }

    private static long readLe(byte[] b, int off, int bytes) {
        long v = 0;
        for (int i = 0; i < bytes; i++) v |= (b[off + i] & 0xFFL) << (8 * i);
        return v;
    }
}
