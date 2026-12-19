package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** {@link WindowEvents} payloads and the host-environment report that follows a {@link SlotRegistry}. */
final class WindowEventsTest {
    private WindowEventsTest() {}

    static void run(Check c) {
        hostEnvironmentEncoding(c);
        insetEncoding(c);
        registryKeys(c);
        report(c);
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

    private static void insetEncoding(Check c) {
        final byte[] kb = new byte[NvAbi.WINDOW_KEYBOARD_INSETS_BYTES];
        WindowEvents.encodeKeyboardInsets(320.5f, 250, NvAbi.KEYBOARD_INSET_FLAG_VISIBLE, kb);
        c.eq(Float.intBitsToFloat((int) readLe(kb, 0, 4)) == 320.5f ? 1 : 0, 1, "keyboard height f32");
        c.eq(readLe(kb, 4, 2), 250, "keyboard duration u16");
        c.eq(readLe(kb, 6, 2), NvAbi.KEYBOARD_INSET_FLAG_VISIBLE, "keyboard flags u16");

        WindowEvents.encodeKeyboardInsets(0f, 99_999,
                NvAbi.KEYBOARD_INSET_FLAG_VISIBLE | NvAbi.KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE, kb);
        c.eq(readLe(kb, 0, 4), 0, "zero height");
        c.eq(readLe(kb, 4, 2), 0xFFFF, "duration clamps to u16");
        c.eq(readLe(kb, 6, 2), NvAbi.KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE, "zero height clears VISIBLE only");

        WindowEvents.encodeKeyboardInsets(Float.NaN, -5, NvAbi.KEYBOARD_INSET_FLAG_VISIBLE, kb);
        c.eq(readLe(kb, 0, 4), 0, "NaN height -> 0");
        c.eq(readLe(kb, 4, 2), 0, "negative duration -> 0");
        c.eq(readLe(kb, 6, 2), 0, "NaN height clears VISIBLE");

        final byte[] safe = new byte[NvAbi.WINDOW_SAFE_AREA_INSETS_BYTES];
        WindowEvents.encodeSafeAreaInsets(24f, -1f, Float.POSITIVE_INFINITY, 8.25f, safe);
        c.that(Float.intBitsToFloat((int) readLe(safe, 0, 4)) == 24f, "safe top");
        c.eq(readLe(safe, 4, 4), 0, "negative right -> 0");
        c.eq(readLe(safe, 8, 4), 0, "infinite bottom -> 0");
        c.that(Float.intBitsToFloat((int) readLe(safe, 12, 4)) == 8.25f, "safe left");

        // Display cutout classification + LE wire encoding.
        final int[] ke = new int[2];
        final float[] rad = new float[1];
        WindowEvents.classifyCutoutRect(184f, 8f, 24f, 24f, 392f, 852f, ke, rad);
        c.eq(ke[0], NvAbi.DISPLAY_CUTOUT_KIND_PUNCH_HOLE, "24x24 Android punch hole");
        c.eq(ke[1], NvAbi.DISPLAY_CUTOUT_EDGE_TOP, "punch hole on top edge");
        WindowEvents.classifyCutoutRect(133.5f, 11f, 126f, 37f, 393f, 852f, ke, rad);
        c.eq(ke[0], NvAbi.DISPLAY_CUTOUT_KIND_DYNAMIC_ISLAND, "detached pill classified as dynamic island");
        WindowEvents.classifyCutoutRect(110f, 0f, 170f, 32f, 390f, 844f, ke, rad);
        c.eq(ke[0], NvAbi.DISPLAY_CUTOUT_KIND_NOTCH, "edge-attached camera notch");
        final byte[] cutout = new byte[NvAbi.DISPLAY_CUTOUT_MAX_BYTES];
        final int cutoutLen = WindowEvents.encodeDisplayCutout(
                36f, 0f, 0f, 0f, NvAbi.DISPLAY_CUTOUT_KIND_NONE, 0, 1,
                new float[] {184f, 8f, 24f, 24f, 12f},
                new int[] {NvAbi.DISPLAY_CUTOUT_KIND_PUNCH_HOLE, NvAbi.DISPLAY_CUTOUT_EDGE_TOP},
                cutout);
        c.eq(cutoutLen, NvAbi.DISPLAY_CUTOUT_HEADER_BYTES + NvAbi.DISPLAY_CUTOUT_RECT_BYTES, "1-rect cutout bytes");
        c.eq(cutout[16] & 0xFF, NvAbi.DISPLAY_CUTOUT_KIND_PUNCH_HOLE, "inferred cutout kind from rect");
        c.eq(cutout[17] & 0xFF, 1, "cutout rect count");
        c.that(Float.intBitsToFloat((int) readLe(cutout, 0, 4)) == 36f, "cutout safeTop");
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
