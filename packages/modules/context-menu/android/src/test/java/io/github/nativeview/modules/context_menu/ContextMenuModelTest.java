package io.github.nativeview.modules.context_menu;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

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

    private static void putAction(ByteBuffer buf, int id, String label, int flags) {
        putAction(buf, id, label, flags, ContextMenuModel.STATE_OFF);
    }

    private static void putAction(ByteBuffer buf, int id, String label, int flags, int state) {
        buf.putInt(ContextMenuModel.KIND_ACTION).putInt(id).putInt(flags).putInt(state).putInt(0);
        putStr(buf, label);
        putStr(buf, "");
        putStr(buf, "");
    }

    static ByteBuffer nestedSpec(int depth, int flags, int... deferredIds) {
        return popupSpec(depth, flags, 0, 0, false, deferredIds);
    }

    static ByteBuffer popupSpec(int depth, int flags, int childFlags, int extraRows, boolean checked, int... deferredIds) {
        final ByteBuffer buf = ByteBuffer.allocate(512 + 64 * extraRows).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(ContextMenuModel.WIRE_VERSION);
        buf.position(ContextMenuModel.SPEC_HEADER_WORDS * Integer.BYTES);
        putStr(buf, "");
        // The extra placeholders deliberately live inside the deepest submenu of a live spec.
        final int nested = depth == 0 ? 0 : Math.max(0, deferredIds.length - 1);
        buf.putInt(2 + deferredIds.length - nested + extraRows);
        for (int i = 0; i < extraRows; i++) putAction(buf, 100 + i, "Row " + i, 0);
        for (int i = 0; i < depth; i++) {
            int children = i + 1 == depth ? 1 + nested : 1;
            buf.putInt(ContextMenuModel.KIND_SUBMENU).putInt(i + 1).putInt(0).putInt(children).putInt(0).putInt(0);
            putStr(buf, "More");
            putStr(buf, "");
            putStr(buf, "");
        }
        putAction(buf, 42, "Archive", childFlags);
        for (int id : deferredIds) buf.putInt(ContextMenuModel.KIND_DEFERRED).putInt(id);
        putAction(buf, 44, "Dark mode", flags, checked ? ContextMenuModel.STATE_ON : ContextMenuModel.STATE_OFF);
        buf.flip();
        return buf;
    }

    static ByteBuffer resolvedAction(int id) {
        return resolvedAction(id, "Save");
    }

    static ByteBuffer resolvedAction(int id, String label) {
        final ByteBuffer buf = ByteBuffer.allocate(512).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(ContextMenuModel.WIRE_VERSION).putInt(1).putInt(1).putInt(id).putInt(1);
        putAction(buf, 43, label, 0);
        buf.flip();
        return buf;
    }

    static ByteBuffer reactionStrip() {
        ByteBuffer buf = ByteBuffer.allocate(512).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(ContextMenuModel.WIRE_VERSION).putInt(ContextMenuModel.SPEC_FLAG_HAS_ACCESSORIES).putInt(1);
        buf.position(ContextMenuModel.SPEC_HEADER_WORDS * Integer.BYTES);
        buf.putInt(77).putInt(ContextMenuModel.ACCESSORY_LOCATION_PREVIEW
                | (ContextMenuModel.ACCESSORY_EDGE_TOP << 8) | (1 << 24));
        buf.putFloat(0).putFloat(-8).putInt(ContextMenuModel.ACCESSORY_TRANSITION_NONE);
        putStr(buf, "");
        buf.putInt(4);
        for (int i = 0; i < 3; i++) putAction(buf, i + 1, "Item " + i, 0);
        buf.putInt(ContextMenuModel.KIND_SUBMENU).putInt(4).putInt(0).putInt(1).putInt(0).putInt(0);
        putStr(buf, "More");
        putStr(buf, "");
        putStr(buf, "");
        putAction(buf, 5, "Move", 0);
        buf.flip();
        return buf;
    }

    static ByteBuffer specWithDestructiveAction() {
        final ByteBuffer buf = ByteBuffer.allocate(768).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(ContextMenuModel.WIRE_VERSION);
        buf.putInt(
                ContextMenuModel.SPEC_FLAG_HAS_PREVIEW
                        | ContextMenuModel.SPEC_FLAG_HAS_ACCESSORIES
                        | ContextMenuModel.SPEC_FLAG_HAS_PREVIEW_BG_COLOR);
        buf.putInt(2); // accessory count
        buf.putInt(ContextMenuModel.ELEMENT_SIZE_MEDIUM); // preferred_element_size
        buf.putInt(55); // pv custom node
        buf.putInt(56); // pv target node
        buf.putFloat(240f);
        buf.putFloat(160f);
        buf.putFloat(14f);
        buf.putInt(0xFF1E293B); // pv background color
        buf.putInt(ContextMenuModel.PREVIEW_COMMIT_POP | (ContextMenuModel.PREVIEW_SIZE_STRETCH << 8));

        // Accessory 0: preview auto stretch-target (0, -12), interactive=true, slide delay=120
        buf.putInt(77);
        buf.putInt(
                ContextMenuModel.ACCESSORY_LOCATION_PREVIEW
                        | (ContextMenuModel.ACCESSORY_EDGE_AUTO << 8)
                        | (ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_TARGET << 16)
                        | (1 << 24));
        buf.putFloat(0f);
        buf.putFloat(-12f);
        buf.putInt(ContextMenuModel.ACCESSORY_TRANSITION_SLIDE | (120 << 16));

        // Accessory 1: menu bottom stretch-screen (-4, 8), interactive=false, fade delay=1000
        buf.putInt(78);
        buf.putInt(
                ContextMenuModel.ACCESSORY_LOCATION_MENU
                        | (ContextMenuModel.ACCESSORY_EDGE_BOTTOM << 8)
                        | (ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_SCREEN << 16));
        buf.putFloat(-4f);
        buf.putFloat(8f);
        buf.putInt(ContextMenuModel.ACCESSORY_TRANSITION_FADE | (1000 << 16));

        putStr(buf, "Actions");
        buf.putInt(4); // 4 top items

        // Action 1 (destructive + on + icon color + hierarchical)
        buf.putInt(ContextMenuModel.KIND_ACTION);
        buf.putInt(42);
        buf.putInt(ContextMenuModel.ATTR_DESTRUCTIVE);
        buf.putInt(
                ContextMenuModel.STATE_ON
                        | (ContextMenuModel.ICON_RENDERING_HIERARCHICAL << 8)
                        | (1 << 16));
        buf.putInt(0xFFEB6325);
        putStr(buf, "Delete");
        putStr(buf, "Permanent");
        putStr(buf, "trash");

        // Submenu (inline + small + multicolor + explicit transparent iconColor)
        buf.putInt(ContextMenuModel.KIND_SUBMENU);
        buf.putInt(10);
        buf.putInt(ContextMenuModel.SUB_OPT_DISPLAY_INLINE);
        buf.putInt(0); // child count
        buf.putInt(
                ContextMenuModel.ELEMENT_SIZE_SMALL
                        | (ContextMenuModel.ICON_RENDERING_MULTICOLOR << 8)
                        | (1 << 16));
        buf.putInt(0);
        putStr(buf, "Quick");
        putStr(buf, "");
        putStr(buf, "sparkles");

        // Separator
        buf.putInt(ContextMenuModel.KIND_SEPARATOR);

        // Deferred 7
        buf.putInt(ContextMenuModel.KIND_DEFERRED);
        buf.putInt(7);

        buf.flip();
        return buf;
    }

    @Test
    void decodesSpecV3WithAccessoriesElementSizeIconStylingSubmenuSeparatorAndDeferred() {
        final ByteBuffer buf = specWithDestructiveAction();
        final ContextMenuModel.Spec spec = ContextMenuModel.decodeSpec(buf);
        assertNotNull(spec);
        assertEquals("Actions", spec.title);
        assertEquals(ContextMenuModel.ELEMENT_SIZE_MEDIUM, spec.preferredElementSize);
        assertNotNull(spec.preview);
        assertEquals(55, spec.preview.customNodeId);
        assertEquals(56, spec.preview.targetNodeId);
        assertEquals(240f, spec.preview.width);
        assertEquals(160f, spec.preview.height);
        assertEquals(14f, spec.preview.borderRadius);
        assertEquals(Integer.valueOf(0xFF1E293B), spec.preview.backgroundColor);
        assertEquals(ContextMenuModel.PREVIEW_COMMIT_POP, spec.preview.commitStyle);
        assertEquals(ContextMenuModel.PREVIEW_SIZE_STRETCH, spec.preview.sizeMode);

        assertEquals(2, spec.accessories.size());
        assertEquals(77, spec.accessories.get(0).nodeId);
        assertEquals(ContextMenuModel.ACCESSORY_EDGE_AUTO, spec.accessories.get(0).edge);
        assertEquals(ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_TARGET, spec.accessories.get(0).alignment);
        assertEquals(ContextMenuModel.ACCESSORY_TRANSITION_SLIDE, spec.accessories.get(0).transition);
        assertEquals(120, spec.accessories.get(0).transitionDelayMs);
        assertTrue(spec.accessories.get(0).interactive);
        assertEquals(78, spec.accessories.get(1).nodeId);
        assertEquals(ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_SCREEN, spec.accessories.get(1).alignment);
        assertEquals(ContextMenuModel.ACCESSORY_TRANSITION_FADE, spec.accessories.get(1).transition);
        assertEquals(1000, spec.accessories.get(1).transitionDelayMs);

        assertEquals(4, spec.items.size());
        assertEquals(42, spec.items.get(0).id);
        assertTrue(spec.items.get(0).isDestructive());
        assertEquals(ContextMenuModel.STATE_ON, spec.items.get(0).state);
        assertEquals(Integer.valueOf(0xFFEB6325), spec.items.get(0).iconColor);
        assertEquals(ContextMenuModel.ICON_RENDERING_HIERARCHICAL, spec.items.get(0).iconRendering);
        assertEquals(ContextMenuModel.ELEMENT_SIZE_SMALL, spec.items.get(1).preferredElementSize);
        assertEquals(Integer.valueOf(0), spec.items.get(1).iconColor);
        assertEquals(ContextMenuModel.ICON_RENDERING_MULTICOLOR, spec.items.get(1).iconRendering);
        assertEquals(ContextMenuModel.KIND_SEPARATOR, spec.items.get(2).kind);
        assertEquals(ContextMenuModel.KIND_DEFERRED, spec.items.get(3).kind);
        assertEquals(7, spec.items.get(3).id);

        // Reserved upper bit in packed accessory meta rejected.
        final int packedOffset = (ContextMenuModel.SPEC_HEADER_WORDS + 1) * 4;
        final int savedPacked = buf.getInt(packedOffset);
        buf.putInt(packedOffset, savedPacked | (1 << 25));
        assertNull(ContextMenuModel.decodeSpec(buf));
        buf.putInt(packedOffset, savedPacked);

        // Transition delay > 1000ms rejected.
        final int trOffset = (ContextMenuModel.SPEC_HEADER_WORDS + 4) * 4;
        final int savedTr = buf.getInt(trOffset);
        buf.putInt(trOffset, (ContextMenuModel.MAX_TRANSITION_DELAY_MS + 1) << 16);
        assertNull(ContextMenuModel.decodeSpec(buf));
        buf.putInt(trOffset, savedTr);

        // SPEC_FLAG_HAS_PREVIEW_BG_COLOR without SPEC_FLAG_HAS_PREVIEW rejected.
        final int savedFlags = buf.getInt(4);
        buf.putInt(4, ContextMenuModel.SPEC_FLAG_HAS_ACCESSORIES | ContextMenuModel.SPEC_FLAG_HAS_PREVIEW_BG_COLOR);
        assertNull(ContextMenuModel.decodeSpec(buf));

        // Without SPEC_FLAG_HAS_PREVIEW (and bg flag), spec.preview must decode as null.
        buf.putInt(4, ContextMenuModel.SPEC_FLAG_HAS_ACCESSORIES);
        final ContextMenuModel.Spec noPreviewSpec = ContextMenuModel.decodeSpec(buf);
        assertNotNull(noPreviewSpec);
        assertNull(noPreviewSpec.preview);
        buf.putInt(4, savedFlags);

        // Corrupt version rejected (including wire v2).
        buf.putInt(0, 2);
        assertNull(ContextMenuModel.decodeSpec(buf));
    }

    @Test
    void rejectsNestedDeferredMalformedUtf8AndKeepsFirstDuplicateDeferredId() {
        final ByteBuffer cyclic = ByteBuffer.allocate(28).order(ByteOrder.LITTLE_ENDIAN);
        cyclic.putInt(ContextMenuModel.WIRE_VERSION);
        cyclic.putInt(1);
        cyclic.putInt(1);
        cyclic.putInt(77);
        cyclic.putInt(1);
        cyclic.putInt(ContextMenuModel.KIND_DEFERRED);
        cyclic.putInt(77);
        cyclic.flip();
        assertNull(ContextMenuModel.decodeDeferred(cyclic));

        final ByteBuffer dup = ByteBuffer.allocate(32).order(ByteOrder.LITTLE_ENDIAN);
        dup.putInt(ContextMenuModel.WIRE_VERSION);
        dup.putInt(1);
        dup.putInt(2);
        dup.putInt(77);
        dup.putInt(1);
        dup.putInt(ContextMenuModel.KIND_SEPARATOR);
        dup.putInt(77);
        dup.putInt(0);
        dup.flip();
        final ContextMenuModel.Deferred decodedDup = ContextMenuModel.decodeDeferred(dup);
        assertNotNull(decodedDup);
        assertEquals(1, decodedDup.entries.get(77).size());

        final ByteBuffer badUtf8 = ByteBuffer.allocate(96).order(ByteOrder.LITTLE_ENDIAN);
        badUtf8.putInt(ContextMenuModel.WIRE_VERSION);
        badUtf8.putInt(0); // flags
        badUtf8.putInt(0); // acc_count
        badUtf8.putInt(0); // preferred_element_size
        badUtf8.putInt(0); // pv custom node
        badUtf8.putInt(0); // pv target node
        badUtf8.putFloat(0f);
        badUtf8.putFloat(0f);
        badUtf8.putFloat(-1f);
        badUtf8.putInt(0); // pv bg
        badUtf8.putInt(0); // pv meta
        badUtf8.putInt(2); // byteLen = 2
        badUtf8.put((byte) 0xFF);
        badUtf8.put((byte) 0xFE);
        badUtf8.put((byte) 0x00);
        badUtf8.put((byte) 0x00);
        badUtf8.putInt(0); // itemCount = 0
        badUtf8.flip();
        assertNull(ContextMenuModel.decodeSpec(badUtf8));
    }

    @Test
    void accessoryPlacementAnchorsAlignsAutoFlipsStretchesMirrorsRtlStacksAndClamps() {
        final AccessoryPlacement.Rect preview = new AccessoryPlacement.Rect(100f, 120f, 200f, 100f);
        final AccessoryPlacement.Rect menu = new AccessoryPlacement.Rect(100f, 240f, 220f, 180f);
        final AccessoryPlacement.Rect viewport = new AccessoryPlacement.Rect(0f, 0f, 400f, 500f);

        final List<ContextMenuModel.MenuAccessory> accs = Arrays.asList(
                new ContextMenuModel.MenuAccessory(
                        1, ContextMenuModel.ACCESSORY_LOCATION_PREVIEW, ContextMenuModel.ACCESSORY_EDGE_TOP,
                        ContextMenuModel.ACCESSORY_ALIGNMENT_CENTER, 0f, -12f, true,
                        ContextMenuModel.ACCESSORY_TRANSITION_FADE_SCALE, 0),
                new ContextMenuModel.MenuAccessory(
                        2, ContextMenuModel.ACCESSORY_LOCATION_PREVIEW, ContextMenuModel.ACCESSORY_EDGE_TOP,
                        ContextMenuModel.ACCESSORY_ALIGNMENT_START, 0f, -12f, true,
                        ContextMenuModel.ACCESSORY_TRANSITION_FADE_SCALE, 0),
                new ContextMenuModel.MenuAccessory(
                        3, ContextMenuModel.ACCESSORY_LOCATION_MENU, ContextMenuModel.ACCESSORY_EDGE_BOTTOM,
                        ContextMenuModel.ACCESSORY_ALIGNMENT_END, -4f, 8f, false,
                        ContextMenuModel.ACCESSORY_TRANSITION_FADE_SCALE, 0),
                new ContextMenuModel.MenuAccessory(
                        4, ContextMenuModel.ACCESSORY_LOCATION_PREVIEW, ContextMenuModel.ACCESSORY_EDGE_TRAILING,
                        ContextMenuModel.ACCESSORY_ALIGNMENT_CENTER, 10f, 0f, true,
                        ContextMenuModel.ACCESSORY_TRANSITION_FADE_SCALE, 0));
        final List<AccessoryPlacement.Size> sizes = Arrays.asList(
                new AccessoryPlacement.Size(120f, 36f),
                new AccessoryPlacement.Size(80f, 30f),
                new AccessoryPlacement.Size(100f, 32f),
                new AccessoryPlacement.Size(90f, 40f));

        final List<AccessoryPlacement.Rect> ltr =
                AccessoryPlacement.place(accs, sizes, preview, menu, viewport, 8f, false, 1f);
        assertEquals(4, ltr.size());
        assertEquals(new AccessoryPlacement.Rect(140f, 72f, 120f, 36f), ltr.get(0));
        assertEquals(new AccessoryPlacement.Rect(100f, 34f, 80f, 30f), ltr.get(1));
        assertEquals(new AccessoryPlacement.Rect(216f, 428f, 100f, 32f), ltr.get(2));
        assertEquals(new AccessoryPlacement.Rect(302f, 150f, 90f, 40f), ltr.get(3));

        // Auto edge flip + StretchTarget + StretchScreen.
        final List<AccessoryPlacement.Rect> autoOut = AccessoryPlacement.place(
                Arrays.asList(
                        new ContextMenuModel.MenuAccessory(
                                20, ContextMenuModel.ACCESSORY_LOCATION_PREVIEW, ContextMenuModel.ACCESSORY_EDGE_AUTO,
                                ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_TARGET, 0f, 8f, true,
                                ContextMenuModel.ACCESSORY_TRANSITION_SLIDE, 0),
                        new ContextMenuModel.MenuAccessory(
                                21, ContextMenuModel.ACCESSORY_LOCATION_MENU, ContextMenuModel.ACCESSORY_EDGE_AUTO,
                                ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_SCREEN, 0f, -8f, true,
                                ContextMenuModel.ACCESSORY_TRANSITION_FADE, 0),
                        new ContextMenuModel.MenuAccessory(
                                22, ContextMenuModel.ACCESSORY_LOCATION_PREVIEW, ContextMenuModel.ACCESSORY_EDGE_TRAILING,
                                ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_TARGET, 10f, 0f, true,
                                ContextMenuModel.ACCESSORY_TRANSITION_NONE, 0)),
                Arrays.asList(
                        new AccessoryPlacement.Size(80f, 30f),
                        new AccessoryPlacement.Size(80f, 32f),
                        new AccessoryPlacement.Size(40f, 20f)),
                new AccessoryPlacement.Rect(100f, 20f, 200f, 80f),
                new AccessoryPlacement.Rect(100f, 320f, 220f, 150f),
                viewport,
                8f,
                false,
                1f);
        assertEquals(new AccessoryPlacement.Rect(100f, 108f, 200f, 30f), autoOut.get(0));
        assertEquals(new AccessoryPlacement.Rect(8f, 280f, 384f, 32f), autoOut.get(1));
        assertEquals(new AccessoryPlacement.Rect(310f, 20f, 40f, 80f), autoOut.get(2));

        // RTL mirrors start/end on horizontal edges, leading/trailing edges, and leading/trailing offsetX.
        final List<AccessoryPlacement.Rect> rtl = AccessoryPlacement.place(
                Arrays.asList(
                        new ContextMenuModel.MenuAccessory(
                                10, ContextMenuModel.ACCESSORY_LOCATION_PREVIEW, ContextMenuModel.ACCESSORY_EDGE_TOP,
                                ContextMenuModel.ACCESSORY_ALIGNMENT_START, 0f, 0f, true,
                                ContextMenuModel.ACCESSORY_TRANSITION_FADE_SCALE, 0),
                        new ContextMenuModel.MenuAccessory(
                                11, ContextMenuModel.ACCESSORY_LOCATION_PREVIEW, ContextMenuModel.ACCESSORY_EDGE_LEADING,
                                ContextMenuModel.ACCESSORY_ALIGNMENT_END, -8f, 0f, true,
                                ContextMenuModel.ACCESSORY_TRANSITION_FADE_SCALE, 0),
                        new ContextMenuModel.MenuAccessory(
                                13, ContextMenuModel.ACCESSORY_LOCATION_PREVIEW, ContextMenuModel.ACCESSORY_EDGE_TRAILING,
                                ContextMenuModel.ACCESSORY_ALIGNMENT_CENTER, 10f, 0f, true,
                                ContextMenuModel.ACCESSORY_TRANSITION_FADE_SCALE, 0)),
                Arrays.asList(
                        new AccessoryPlacement.Size(60f, 24f),
                        new AccessoryPlacement.Size(50f, 30f),
                        new AccessoryPlacement.Size(40f, 20f)),
                preview, menu, viewport, 8f, true, 1f);
        assertEquals(new AccessoryPlacement.Rect(240f, 96f, 60f, 24f), rtl.get(0));
        assertEquals(new AccessoryPlacement.Rect(308f, 190f, 50f, 30f), rtl.get(1));
        assertEquals(new AccessoryPlacement.Rect(50f, 160f, 40f, 20f), rtl.get(2));

        // Preview falls back to menu when preview is null; scale=2 doubles dp offsets & margin.
        final List<AccessoryPlacement.Rect> scaled = AccessoryPlacement.place(
                Collections.singletonList(new ContextMenuModel.MenuAccessory(
                        12, ContextMenuModel.ACCESSORY_LOCATION_PREVIEW, ContextMenuModel.ACCESSORY_EDGE_TOP,
                        ContextMenuModel.ACCESSORY_ALIGNMENT_START, -500f, -500f, true,
                        ContextMenuModel.ACCESSORY_TRANSITION_FADE_SCALE, 0)),
                Collections.emptyList(),
                null,
                new AccessoryPlacement.Rect(200f, 240f, 400f, 300f),
                new AccessoryPlacement.Rect(0f, 0f, 800f, 1000f),
                12f,
                false,
                2f);
        assertEquals(new AccessoryPlacement.Rect(24f, 24f, 240f, 72f), scaled.get(0));
    }
}
