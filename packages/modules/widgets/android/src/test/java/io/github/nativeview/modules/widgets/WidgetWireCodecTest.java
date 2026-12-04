package io.github.nativeview.modules.widgets;

import static org.junit.jupiter.api.Assertions.*;

import java.util.Arrays;
import java.util.List;
import org.junit.jupiter.api.Test;

public final class WidgetWireCodecTest {

    @Test
    public void timelineMetaRoundtripsAllReloadPolicies() {
        final List<WidgetTypes.WidgetTimelineEntry> entries = Arrays.asList(
                new WidgetTypes.WidgetTimelineEntry(1700000000L, 1.0f, new byte[] {1, 2, 3}),
                new WidgetTypes.WidgetTimelineEntry(1700000900L, 0.25f, new byte[0]));
        for (WidgetTypes.WidgetReloadPolicy policy : Arrays.asList(
                WidgetTypes.WidgetReloadPolicy.atEnd(),
                WidgetTypes.WidgetReloadPolicy.afterEpochS(1700003600L),
                WidgetTypes.WidgetReloadPolicy.never())) {
            final WidgetTypes.WidgetTimelineMeta src = new WidgetTypes.WidgetTimelineMeta(entries, policy);
            final WidgetTypes.WidgetTimelineMeta dst =
                    WidgetWireCodec.decodeTimelineMeta(WidgetWireCodec.encodeTimelineMeta(src));
            assertEquals(2, dst.entries.size());
            assertEquals(1700000000L, dst.entries.get(0).effectiveEpochS);
            assertArrayEquals(new byte[] {1, 2, 3}, dst.entries.get(0).stateBytes());
            assertEquals(policy, dst.reloadPolicy);
        }
    }

    @Test
    public void actionRequestResultAndHttpCompletionRoundtrip() {
        for (Boolean toggle : Arrays.asList(null, Boolean.TRUE, Boolean.FALSE)) {
            final WidgetTypes.WidgetActionRequest req = new WidgetTypes.WidgetActionRequest(
                    0x1234_5678_9ABC_DEF0L, 0x0FED_CBA9_8765_4321L, new byte[] {9, 8, 7}, toggle, 42_000L);
            final WidgetTypes.WidgetActionRequest dec =
                    WidgetWireCodec.decodeActionRequest(WidgetWireCodec.encodeActionRequest(req));
            assertEquals(req.actionId, dec.actionId);
            assertEquals(req.schemaHash, dec.schemaHash);
            assertArrayEquals(new byte[] {9, 8, 7}, dec.payload());
            assertEquals(toggle, dec.toggleValue);
            assertEquals(42_000L, dec.nowNs);
        }

        final WidgetTypes.OpId opId = new WidgetTypes.OpId(123456789L, 7, 0xCAFEBABE);
        final WidgetTypes.WidgetActionResult httpRes = WidgetTypes.WidgetActionResult.performHttp(
                opId, "todos", "POST", "/rpc/complete", "application/cbor", new byte[] {(byte) 0xA1, 0x02}, true);
        final WidgetTypes.WidgetActionResult decHttp =
                WidgetWireCodec.decodeActionResult(WidgetWireCodec.encodeActionResult(httpRes));
        assertEquals(WidgetTypes.WidgetActionResult.Kind.PERFORM_HTTP, decHttp.kind);
        assertEquals(opId, decHttp.opId);
        assertEquals("todos", decHttp.reloadKind);
        assertEquals("POST", decHttp.method);
        assertEquals("/rpc/complete", decHttp.path);
        assertEquals("application/cbor", decHttp.contentType);
        assertArrayEquals(new byte[] {(byte) 0xA1, 0x02}, decHttp.body());
        assertTrue(decHttp.reloadOptimistic);

        final WidgetTypes.WidgetActionResult open = WidgetTypes.WidgetActionResult.openApp("nv://todos/42");
        final WidgetTypes.WidgetActionResult decOpen =
                WidgetWireCodec.decodeActionResult(WidgetWireCodec.encodeActionResult(open));
        assertEquals(WidgetTypes.WidgetActionResult.Kind.OPEN_APP, decOpen.kind);
        assertEquals("nv://todos/42", decOpen.route);

        final WidgetTypes.HttpActionCompletion comp = new WidgetTypes.HttpActionCompletion(
                opId, "todos", 503, WidgetTypes.HttpCompletionErrorKind.TIMEOUT, new byte[] {4, 5});
        final WidgetTypes.HttpActionCompletion decComp =
                WidgetWireCodec.decodeHttpActionCompletion(WidgetWireCodec.encodeHttpActionCompletion(comp));
        assertEquals(opId, decComp.opId);
        assertEquals(503, decComp.httpStatus);
        assertEquals(WidgetTypes.HttpCompletionErrorKind.TIMEOUT, decComp.errKind);
        assertArrayEquals(new byte[] {4, 5}, decComp.body());
    }

    @Test
    public void canonicalActionPayloadEnforcesZeroPaddingAndBounds() {
        for (int len : new int[] {0, 1, 2, 3, 4, 5, 17}) {
            final byte[] raw = new byte[len];
            for (int i = 0; i < len; i++) raw[i] = (byte) (i + 1);
            final byte[] encoded = WidgetWireCodec.encodeCanonicalActionPayload(raw);
            assertEquals(0, encoded.length % 4);
            assertArrayEquals(raw, WidgetWireCodec.decodeCanonicalActionPayload(encoded));
        }

        // Non-zero padding byte must be rejected.
        final byte[] badPad = WidgetWireCodec.encodeCanonicalActionPayload(new byte[] {0x11, 0x22, 0x33});
        badPad[badPad.length - 1] = 0x01;
        assertNull(WidgetWireCodec.decodeCanonicalActionPayload(badPad));

        // Non-4-byte-aligned or truncated buffers must be rejected.
        assertNull(WidgetWireCodec.decodeCanonicalActionPayload(new byte[] {1, 0, 0}));
        assertNull(WidgetWireCodec.decodeCanonicalActionPayload(new byte[] {4, 0, 0, 0}));

        // Oversized (> 4096) length prefix must be rejected.
        final byte[] tooBig = new byte[4104];
        tooBig[0] = (byte) (4097 & 0xFF);
        tooBig[1] = (byte) ((4097 >>> 8) & 0xFF);
        assertNull(WidgetWireCodec.decodeCanonicalActionPayload(tooBig));
    }

    @Test
    public void pendingIntentRequestCodesAndUrisAreUnique() {
        final int rc1 = WidgetWireCodec.requestCodeFor(10, 2, 0x1111L);
        final int rc2 = WidgetWireCodec.requestCodeFor(10, 3, 0x1111L);
        final int rc3 = WidgetWireCodec.requestCodeFor(11, 2, 0x1111L);
        final int rc4 = WidgetWireCodec.requestCodeFor(10, 2, 0x2222L);
        assertNotEquals(rc1, rc2);
        assertNotEquals(rc1, rc3);
        assertNotEquals(rc1, rc4);
        assertEquals("nv-widget://action/10/4369/2", WidgetWireCodec.actionDataUri(10, 0x1111L, 2));
        assertNotEquals(
                WidgetWireCodec.actionDataUri(10, 0x1111L, 2),
                WidgetWireCodec.actionDataUri(10, 0x1111L, 3));
    }

    @Test
    public void widgetFamilyFromSizeDpBucketsAccurately() {
        assertEquals(WidgetTypes.WidgetFamily.SYSTEM_SMALL, WidgetTypes.WidgetFamily.fromSizeDp(120f, 120f));
        assertEquals(WidgetTypes.WidgetFamily.SYSTEM_MEDIUM, WidgetTypes.WidgetFamily.fromSizeDp(250f, 120f));
        assertEquals(WidgetTypes.WidgetFamily.SYSTEM_LARGE, WidgetTypes.WidgetFamily.fromSizeDp(250f, 240f));
        assertEquals(WidgetTypes.WidgetFamily.SYSTEM_EXTRA_LARGE, WidgetTypes.WidgetFamily.fromSizeDp(340f, 280f));
        assertEquals(WidgetTypes.WidgetFamily.SYSTEM_MEDIUM, WidgetTypes.WidgetFamily.fromSizeDp(Float.NaN, 120f));
    }

    @Test
    public void truncatedHugeCountsAndInvalidErrorKindsAreRejected() {
        // 5-byte truncated buffer claiming 65,000 entries must be rejected BEFORE allocating 65k slots.
        final byte[] truncated = new byte[] {(byte) 0xE8, (byte) 0xFD, 0x00, 0x00, 0x00};
        assertThrows(io.github.nativeview.host.WireCodec.DirectException.class, () -> WidgetWireCodec.decodeTimelineMeta(truncated));
        assertThrows(io.github.nativeview.host.WireCodec.DirectException.class, () -> WidgetWireCodec.decodeConfigOptions(truncated));
        assertThrows(IllegalArgumentException.class, () -> new WidgetTypes.HttpActionCompletion(
                WidgetTypes.OpId.ZERO, "todos", 200, 99, new byte[0]));
    }
}
