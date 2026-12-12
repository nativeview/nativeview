package io.github.nativeview.modules.context_menu;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;

final class ContextMenuModelTest {
    private static void putStr(ByteBuffer buf, String s) {
        final byte[] utf8 = s.getBytes(StandardCharsets.UTF_8);
        buf.putInt(utf8.length);
        buf.put(utf8);
        final int rem = utf8.length % 4;
        if (rem != 0) {
            for (int i = 0; i < 4 - rem; i++) buf.put((byte) 0);
        }
    }

    @Test
    void decodesSpecWithActionSubmenuSeparatorAndDeferred() {
        final ByteBuffer buf = ByteBuffer.allocate(512).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(ContextMenuModel.WIRE_VERSION);
        buf.putInt(0); // flags
        buf.putInt(0); // aux
        buf.putInt(0); // pv node
        buf.putFloat(0f);
        buf.putFloat(0f);
        buf.putFloat(-1f);
        buf.putInt(0); // dismiss
        putStr(buf, "Actions");
        buf.putInt(3); // 3 top items

        // Action 1 (destructive + on)
        buf.putInt(ContextMenuModel.KIND_ACTION);
        buf.putInt(42);
        buf.putInt(ContextMenuModel.ATTR_DESTRUCTIVE);
        buf.putInt(ContextMenuModel.STATE_ON);
        putStr(buf, "Delete");
        putStr(buf, "Permanent");
        putStr(buf, "trash");

        // Separator
        buf.putInt(ContextMenuModel.KIND_SEPARATOR);

        // Deferred 7
        buf.putInt(ContextMenuModel.KIND_DEFERRED);
        buf.putInt(7);

        buf.flip();
        final ContextMenuModel.Spec spec = ContextMenuModel.decodeSpec(buf);
        assertNotNull(spec);
        assertEquals("Actions", spec.title);
        assertEquals(3, spec.items.size());
        assertEquals(42, spec.items.get(0).id);
        assertTrue(spec.items.get(0).isDestructive());
        assertEquals(ContextMenuModel.STATE_ON, spec.items.get(0).state);
        assertEquals(ContextMenuModel.KIND_SEPARATOR, spec.items.get(1).kind);
        assertEquals(ContextMenuModel.KIND_DEFERRED, spec.items.get(2).kind);
        assertEquals(7, spec.items.get(2).id);

        // Corrupt version rejected.
        buf.putInt(0, 99);
        assertNull(ContextMenuModel.decodeSpec(buf));
    }

    @Test
    void rejectsNestedDeferredMalformedUtf8AndKeepsFirstDuplicateDeferredId() {
        // Nested KIND_DEFERRED inside ContextMenuDeferred must be rejected.
        final ByteBuffer cyclic = ByteBuffer.allocate(28).order(ByteOrder.LITTLE_ENDIAN);
        cyclic.putInt(ContextMenuModel.WIRE_VERSION);
        cyclic.putInt(1); // revision
        cyclic.putInt(1); // entryCount
        cyclic.putInt(77); // deferred_id
        cyclic.putInt(1); // itemCount
        cyclic.putInt(ContextMenuModel.KIND_DEFERRED);
        cyclic.putInt(77);
        cyclic.flip();
        assertNull(ContextMenuModel.decodeDeferred(cyclic));

        // Duplicate deferred_id must keep the first entry (matching Rust & C++).
        final ByteBuffer dup = ByteBuffer.allocate(32).order(ByteOrder.LITTLE_ENDIAN);
        dup.putInt(ContextMenuModel.WIRE_VERSION);
        dup.putInt(1);
        dup.putInt(2); // 2 entries with same id 77
        dup.putInt(77);
        dup.putInt(1);
        dup.putInt(ContextMenuModel.KIND_SEPARATOR);
        dup.putInt(77);
        dup.putInt(0);
        dup.flip();
        final ContextMenuModel.Deferred decodedDup = ContextMenuModel.decodeDeferred(dup);
        assertNotNull(decodedDup);
        assertEquals(1, decodedDup.entries.get(77).size());

        // Malformed UTF-8 bytes in spec title must return null.
        final ByteBuffer badUtf8 = ByteBuffer.allocate(64).order(ByteOrder.LITTLE_ENDIAN);
        badUtf8.putInt(ContextMenuModel.WIRE_VERSION);
        badUtf8.putInt(0);
        badUtf8.putInt(0);
        badUtf8.putInt(0);
        badUtf8.putFloat(0f);
        badUtf8.putFloat(0f);
        badUtf8.putFloat(-1f);
        badUtf8.putInt(0);
        badUtf8.putInt(2); // byteLen = 2
        badUtf8.put((byte) 0xFF);
        badUtf8.put((byte) 0xFE);
        badUtf8.put((byte) 0x00);
        badUtf8.put((byte) 0x00);
        badUtf8.putInt(0); // itemCount = 0
        badUtf8.flip();
        assertNull(ContextMenuModel.decodeSpec(badUtf8));
    }
}
