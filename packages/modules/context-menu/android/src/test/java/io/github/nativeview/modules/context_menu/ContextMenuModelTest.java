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
}
