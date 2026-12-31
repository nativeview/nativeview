package io.github.nativeview.host;

import static io.github.nativeview.host.generated.NvJniFrame.*;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvSceneFacts;
import io.github.nativeview.host.generated.NvTables;
import java.nio.ByteBuffer;
import java.util.function.IntConsumer;

/** {@link SceneReader} over packed frames from {@link PackedSceneBuilder} (the JNI layout). */
final class RuntimeSceneTest {
    private RuntimeSceneTest() {}

    static final int CAP = 4;
    static final int VISUAL_SLOT = 0;
    static final int TEXT_SLOT = 33;            // second `table_set` word
    static final FieldSpec BG = FieldSpec.word(0, FieldKind.COLOR);
    static final Key64 VISUAL_KEY = Key64.of("nv.visual");
    static final Key64 TEXT_KEY = Key64.of("nv.text");
    static final FieldSpec TEXT_FIELD = FieldSpec.word(0, FieldKind.STR);

    /** Index 1 root (visual), 2 text child of generation 3 (visual + text, primary = text), 3 free. */
    static PackedSceneBuilder builder() {
        final PackedSceneBuilder b = new PackedSceneBuilder(CAP, 9L, 3)
                .generation(2, 3)
                .node(2, 1, 4f, 4.5f, 5f, 5.5f)
                .primary(2, TEXT_SLOT)
                .effects(2, 5)
                .dirty(1, 2)
                .moved()
                .removed(0x77);
        b.table(VISUAL_KEY, VISUAL_SLOT, 1, true).set(1, BG, 0x11).set(2, BG, 0x22).dirtyOwners(b.nodeId(2)).detachedOwners(b.nodeId(1));
        b.table(TEXT_KEY, TEXT_SLOT, 2, false).set(2, TEXT_FIELD, "h\u00e9");
        b.appendText("\ud83d\ude80");
        return b;
    }

    static int child(PackedSceneBuilder b) {
        return b.nodeId(2);
    }

    static void run(Check c) {
        nodes(c);
        tablesAndText(c);
        paramOverrides(c);
        paragraphs(c);
        overlays(c);
        semantics(c);
        deltasAndScroll(c);
        rejects(c);
        detach(c);
        steadyState(c);
    }

    static void overlays(Check c) {
        final int flags = io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_FLAG_MODAL
                | io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_FLAG_BACKDROP_SCRIM
                | io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_FLAG_CLOSE_ON_ESCAPE;
        final PackedSceneBuilder b = builder().overlay(2, 40f, 50f, 200f, 120f, flags, 2, 0xC8030201, 1);
        final SceneReader s = b.attach(new SceneReader());
        c.eq(s.overlays().count(), 1, "overlay count");
        c.eq(s.overlays().nodeId(0), child(b), "overlay node id");
        c.that(s.overlays().x(0) == 40f, "overlay x");
        c.that(s.overlays().y(0) == 50f, "overlay y");
        c.that(s.overlays().width(0) == 200f, "overlay width");
        c.that(s.overlays().height(0) == 120f, "overlay height");
        c.eq(s.overlays().flags(0), flags, "overlay flags");
        c.eq(s.overlays().layer(0), 2, "overlay layer");
        c.that((s.overlays().flags(0) & io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_FLAG_CLOSE_ON_ESCAPE) != 0, "overlay close on escape");
        c.eq(s.overlays().backdropColor(0), 0xC8030201, "overlay backdrop color roundtrip");
        c.eq(s.overlays().anchorNodeId(0), s.nodeId(1), "overlay anchor node id");
        c.that(reject(c, b, (h, sl) -> sl[S_OVERLAYS].putInt(
                io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_ANCHOR_NODE_ID, (3 << 24) | 3), "dead anchor")
                == SceneException.Kind.INVALID_OVERLAY, "dead anchor kind");
        c.that(reject(c, b, (h, sl) -> sl[S_OVERLAYS].putInt(
                io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_ANCHOR_NODE_ID, 0x7FFF), "anchor out of range")
                == SceneException.Kind.INVALID_OVERLAY, "anchor out of range kind");
        c.eq(s.overlays().topLayerState(child(b)), io.github.nativeview.host.generated.NvRuntimeAbi.TOP_LAYER_STATE_HOISTED,
                "hoisted overlay root");
        c.eq(s.overlays().topLayerState(s.nodeId(1)), io.github.nativeview.host.generated.NvRuntimeAbi.TOP_LAYER_STATE_NONE,
                "root not a top-layer root");
        c.eq(s.overlays().topLayerState(child(b) + (1 << 24)), io.github.nativeview.host.generated.NvRuntimeAbi.TOP_LAYER_STATE_NONE,
                "stale generation reads NONE");
        c.eq(s.overlays().topLayerState(0x7FFF), io.github.nativeview.host.generated.NvRuntimeAbi.TOP_LAYER_STATE_NONE, "out of range");
        final SceneReader hidden = builder().hiddenOverlay(2).attach(new SceneReader());
        c.eq(hidden.overlays().topLayerState(child(b)), io.github.nativeview.host.generated.NvRuntimeAbi.TOP_LAYER_STATE_HIDDEN,
                "hidden overlay root");
        c.eq(s.facts().closeTarget(), 0, "no close target by default");
        c.that(NvSceneFacts.isCloseRequestKey(NvSceneFacts.CLOSE_KEY_ESCAPE)
                && NvSceneFacts.isCloseRequestKey("GoBack"), "generated close keys: Escape, GoBack");
        c.that(!NvSceneFacts.isCloseRequestKey("Esc") && !NvSceneFacts.isCloseRequestKey("escape")
                && !NvSceneFacts.isCloseRequestKey("") && !NvSceneFacts.isCloseRequestKey(null), "no legacy Esc, exact");
        final PackedSceneBuilder owned = builder().overlay(2, 40f, 50f, 200f, 120f, flags, 2, 0xC8030201, 1)
                .closeTarget(2).topmostModal(2);
        final SceneReader os = owned.attach(new SceneReader());
        c.eq(os.facts().closeTarget(), child(b), "close target fact");
        c.eq(os.facts().topmostModal(), child(b), "topmost modal fact");
        c.that(reject(c, owned, (h, sl) -> sl[S_FACT_CLOSE_TARGET].putInt(0, child(b) + (1 << 24)), "stale close target")
                == SceneException.Kind.INVALID_SCENE_FACT, "stale close target kind");
        c.that(reject(c, owned, (h, sl) -> sl[S_FACT_TOPMOST_MODAL].putInt(0, s.nodeId(1)), "modal not hoisted")
                == SceneException.Kind.INVALID_TOP_LAYER_STATE, "modal not hoisted kind");
        c.that(reject(c, b, (h, sl) -> sl[S_FACT_CLOSE_TARGET] = null, "null close target")
                == SceneException.Kind.INVALID_SCENE_FACT, "null close target kind");
        c.that(reject(c, b, (h, sl) -> sl[S_FACT_TOPMOST_MODAL].limit(2), "short topmost modal")
                == SceneException.Kind.INVALID_SCENE_FACT, "short topmost modal kind");
        c.that(reject(c, b, (h, sl) -> sl[S_FACT_TOP_LAYER_STATES] = null, "null top-layer states")
                == SceneException.Kind.INVALID_SCENE_FACT, "null top-layer states kind");
        // A per-node column of the wrong stride (4 bytes per slot) is a byte-length mismatch.
        c.that(reject(c, b, (h, sl) -> sl[S_FACT_BOX_KINDS] =
                java.nio.ByteBuffer.allocateDirect(sl[S_FACT_BOX_KINDS].remaining() * 4), "box kinds stride 4")
                == SceneException.Kind.INVALID_SCENE_FACT, "box kinds stride 4 kind");
        c.that(reject(c, b, (h, sl) -> sl[S_FACT_FOCUSABLE].put(1, (byte) 3), "focusable above its max")
                == SceneException.Kind.INVALID_SCENE_FACT, "focusable above its max kind");
        c.that(reject(c, b, (h, sl) -> sl[S_FACT_TOP_LAYER_STATES].put(1,
                (byte) (io.github.nativeview.host.generated.NvRuntimeAbi.TOP_LAYER_STATE_HIDDEN + 1)), "state out of range")
                == SceneException.Kind.INVALID_SCENE_FACT, "state out of range kind");
        c.that(reject(c, b, (h, sl) -> sl[S_FACT_TOP_LAYER_STATES].put(2,
                (byte) io.github.nativeview.host.generated.NvRuntimeAbi.TOP_LAYER_STATE_HIDDEN), "overlay not hoisted")
                == SceneException.Kind.INVALID_TOP_LAYER_STATE, "overlay not hoisted kind");
        c.that(reject(c, b, (h, sl) -> sl[S_OVERLAYS].putShort(
                io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_FLAGS,
                (short) (io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_FLAG_MASK + 1)), "unknown overlay flag")
                == SceneException.Kind.INVALID_OVERLAY, "unknown overlay flag kind");
        c.eq(s.overlays().find(child(b)), 0, "findOverlayIndex hit");
        c.eq(s.overlays().find(0xDEAD), -1, "findOverlayIndex miss");
        c.throwsA(IndexOutOfBoundsException.class, () -> s.overlays().layer(1), "overlay oob");

        c.that(reject(c, b, (h, sl) -> sl[S_OVERLAYS] = null, "null overlays slab")
                == SceneException.Kind.MISSING_SLAB, "null overlays kind");
        c.that(reject(c, b, (h, sl) -> sl[S_OVERLAYS].putInt(
                io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID, (3 << 24) | 3), "dead overlay node")
                == SceneException.Kind.INVALID_OVERLAY, "dead overlay node");
        c.that(reject(c, b, (h, sl) -> sl[S_OVERLAYS].putInt(
                io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID, (4 << 24) | 2), "stale overlay gen")
                == SceneException.Kind.INVALID_OVERLAY, "stale overlay gen");
        c.that(reject(c, b, (h, sl) -> sl[S_OVERLAYS].putFloat(
                io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_X, Float.NaN), "NaN overlay x")
                == SceneException.Kind.INVALID_OVERLAY, "NaN overlay x");
        c.that(reject(c, b, (h, sl) -> sl[S_OVERLAYS].putFloat(
                io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_WIDTH, -1f), "negative overlay width")
                == SceneException.Kind.INVALID_OVERLAY, "negative overlay width");
        c.that(reject(c, b, (h, sl) -> sl[S_OVERLAYS].put(
                io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_LAYER,
                (byte) (io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_LAYER_MAX + 1)), "bad overlay layer")
                == SceneException.Kind.INVALID_OVERLAY, "bad overlay layer");
        c.that(reject(c, b, (h, sl) -> sl[S_OVERLAYS].put(
                io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_ITEM_OFFSET_PLACEMENT,
                (byte) (io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_PLACEMENT_MAX + 1)), "bad overlay placement")
                == SceneException.Kind.INVALID_OVERLAY, "bad overlay placement");
    }

    static void paragraphs(Check c) {
        final PackedSceneBuilder b = new PackedSceneBuilder(5, 1L, 1)
                .node(2, 1, 0, 0, 200, 40)
                .node(3, 2, 0, 0, 0, 0).inline(3)
                .paragraph(2,
                        new PackedSceneBuilder.RunSpec("h\u00e9", 2, 0xFF112233, 0, 16f, 0.5f, 22f, "Inter", 400, 1, 0, 0, 0)
                                .withFontFamilyRes(77),
                        new PackedSceneBuilder.RunSpec(" bold", 3, 0xFF0000FF, 0xFFEEEEEE, 20f, 0f, 0f, "", 700, 0, 1, 1, 1));
        final SceneReader s = b.attach(new SceneReader());
        c.that(!s.isInline(2) && s.isInline(3), "inline flag");
        final int slot = s.paragraphSlot(2);
        c.eq(slot, 0, "paragraph slot");
        c.eq(s.paragraphSlot(3), -1, "inline child is not paragraph root");
        c.eq(s.paragraphSlot(4), -1, "dead slot has no paragraph");
        c.that("h\u00e9 bold".equals(s.paragraphText(slot)), "multi-run paragraph text");
        final ParagraphSlabs p = s.paragraphs();
        c.eq(p.runCount(slot), 2, "run count");
        final int r0 = p.runOffset(slot);
        c.that("h\u00e9".equals(p.runText(slot, r0)) && p.runFontFamily(r0) == 77, "run 0 text + font res id");
        c.that(" bold".equals(p.runText(slot, r0 + 1)) && p.runFontWeight(r0 + 1) == 700 && p.runColor(r0 + 1) == 0xFF0000FF,
                "run 1 text + style");

        // Owner mismatch yields -1 from paragraphSlot().
        final long[] mh = b.header();
        final ByteBuffer[] ms = b.slabs();
        ms[S_PARAGRAPHS].putInt(io.github.nativeview.host.generated.NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_OWNER_NODE_ID, (9 << 24) | 2);
        c.eq(new SceneReader().attach(mh, ms).paragraphSlot(2), -1, "owner mismatch yields -1");

        // Malformed paragraph slabs rejected at attach.
        c.that(reject(c, b, (h, sl) -> sl[S_NODE_TO_PARAGRAPH].putInt(2 * 4, 1), "oob paragraph slot")
                == SceneException.Kind.INVALID_PARAGRAPH, "oob mapping");
        c.that(reject(c, b, (h, sl) -> {
            sl[S_PARAGRAPH_RUNS].putInt(io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_LEN, 2);
            sl[S_PARAGRAPH_RUNS].putInt(io.github.nativeview.host.generated.NvRuntimeAbi.SIZEOF_TEXT_RUN
                    + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_OFF, 2);
            sl[S_PARAGRAPH_RUNS].putInt(io.github.nativeview.host.generated.NvRuntimeAbi.SIZEOF_TEXT_RUN
                    + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_LEN, 6);
        }, "mid-utf8 run split") == SceneException.Kind.INVALID_PARAGRAPH, "mid-utf8 run");
        c.that(reject(c, b, (h, sl) -> sl[S_PARAGRAPH_RUNS].putInt(
                io.github.nativeview.host.generated.NvRuntimeAbi.SIZEOF_TEXT_RUN
                        + io.github.nativeview.host.generated.NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_OFF, 4),
                "gapped run") == SceneException.Kind.INVALID_PARAGRAPH, "gapped run");
        c.that(reject(c, b, (h, sl) -> sl[S_PARAGRAPH_TEXT].put(0, (byte) 0xFF), "invalid utf8 paraText")
                == SceneException.Kind.INVALID_UTF8, "invalid utf8 paragraphText");
        c.that(!p.isTruncated(slot) && "h\u00e9 bold".equals(p.fullText(slot)), "uncut: full text = painted text");

        // A `text-overflow` cut: runs paint the cut, `fullText` is the logical text in the same slab.
        for (final boolean store : new boolean[] {false, true}) {
            final PackedSceneBuilder t = new PackedSceneBuilder(4, 1L, 1)
                    .node(2, 1, 0, 0, 60, 20)
                    .paragraph(2, store, 1, 0, 0, 0, 0, 0,
                            PackedSceneBuilder.RunSpec.simple("h\u00e9llo\u2026", 2, 0xFF000000, 14f, 400))
                    .truncatedFrom("h\u00e9llo w\u00f6rld \ud83d\udc4b");
            final SceneReader ts = t.attach(new SceneReader());
            final int tSlot = ts.paragraphSlot(2);
            final ParagraphSlabs tp = ts.paragraphs();
            c.that(tp.isTruncated(tSlot), "cut paragraph is truncated (store=" + store + ")");
            c.that("h\u00e9llo\u2026".equals(tp.text(tSlot)), "painted cut text (store=" + store + ")");
            c.that("h\u00e9llo w\u00f6rld \ud83d\udc4b".equals(tp.fullText(tSlot)), "logical text (store=" + store + ")");
            c.that("h\u00e9llo\u2026".equals(tp.runText(tSlot, tp.runOffset(tSlot))), "runs slice the painted text");
            // The logical range is validated like the painted one.
            final int base = io.github.nativeview.host.generated.NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_FULL_TEXT_LEN;
            final int fullLen = tp.fullTextLen(tSlot);
            c.that(reject(c, t, (h, sl) -> sl[S_PARAGRAPHS].putInt(base, 1 << 20), "oob full text")
                    == SceneException.Kind.INVALID_PARAGRAPH, "oob full text (store=" + store + ")");
            c.that(reject(c, t, (h, sl) -> sl[S_PARAGRAPHS].putInt(base, fullLen - 1), "mid-utf8 full text")
                    == SceneException.Kind.INVALID_PARAGRAPH, "mid-utf8 full text end (store=" + store + ")");
        }
    }

    static void semantics(Check c) {
        final PackedSceneBuilder b = new PackedSceneBuilder(10, 1L, 1)
                .node(2, 1, 0, 0, 100, 40)
                .node(3, 2, 0, 0, 80, 20)
                .node(4, 1, 0, 0, 50, 20)
                .node(5, 1, 0, 0, 50, 20)
                .node(6, 1, 0, 0, 50, 20)
                .node(7, 1, 0, 0, 50, 20)
                .node(8, 1, 0, 0, 50, 20)
                .node(9, 4, 0, 0, 20, 10);
        b.table(NvTables.Interaction.KEY, 0, NvTables.Interaction.WORDS, NvTables.Interaction.DENSE)
                .setEvents(2, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
                .setEvents(4, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
                .set(4, NvTables.Interaction.DISABLED, true)
                .setEvents(9, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS);
        b.table(NvTables.Typography.KEY, 1, NvTables.Typography.WORDS, NvTables.Typography.DENSE)
                .set(1, NvTables.Typography.COLOR, 0xFF112233)
                .set(1, NvTables.Typography.FONT_SIZE, 20f)
                .set(1, NvTables.Typography.TEXT_ALIGN, NvTables.Values.TextAlign.CENTER)
                .set(2, NvTables.Typography.FONT_WEIGHT, 700)
                .set(2, NvTables.Typography.FONT_STYLE, NvTables.Values.FontStyle.ITALIC)
                .set(3, NvTables.Typography.COLOR, 0xFF445566);
        b.table(NvTables.Text.KEY, 2, NvTables.Text.WORDS, NvTables.Text.DENSE)
                .set(3, NvTables.Text.TEXT, "hi");
        // The raw base row says `flex`, but the runtime's cascade (e.g. a failing `show_on`) hid 5,
        // and 6 is a closed overlay: hosts read the `box_kinds` fact, never the raw column.
        b.table(NvTables.Layout.KEY, 3, NvTables.Layout.WORDS, NvTables.Layout.DENSE)
                .set(5, NvTables.Layout.DISPLAY, NvTables.Values.Display.FLEX)
                .set(8, NvTables.Layout.DISPLAY, NvTables.Values.Display.NONE);
        b.table(NvTables.Overlay.KEY, 4, NvTables.Overlay.WORDS, NvTables.Overlay.DENSE)
                .set(6, NvTables.Overlay.OPTIONS, 0)
                .set(7, NvTables.Overlay.OPTIONS, NvTables.Values.OverlayFlags.OPEN);
        b.boxKind(5, NvRuntimeAbi.BOX_KIND_NONE).boxKind(6, NvRuntimeAbi.BOX_KIND_NONE);
        final SceneReader s = b.attach(new SceneReader());
        final SceneSemantics.Tables t = new SceneSemantics.Tables().bind(s);
        c.that(SceneSemantics.pressable(s, t, 2), "press event bit without disabled is pressable");
        c.that(!SceneSemantics.pressable(s, t, 4) && SceneSemantics.disabled(s, t, 4), "disabled overrides press bit");
        c.that(!SceneSemantics.pressable(s, t, 9) && SceneSemantics.disabled(s, t, 9), "disabled ancestor disables pressable child");
        c.that(!SceneSemantics.pressable(s, t, 3), "node without interaction row is not pressable");
        c.that(SceneSemantics.kindOf(s, t, 3) == SceneSemantics.Kind.TEXT, "leaf text node kind");
        c.that(!SceneSemantics.displayNone(s, 2), "default node is not displayNone");
        c.that(SceneSemantics.displayNone(s, 5), "box_kinds NONE is displayNone whatever the raw display");
        c.that(SceneSemantics.displayNone(s, 6), "closed Overlay (box_kinds NONE) is displayNone");
        c.that(!SceneSemantics.displayNone(s, 7), "open Overlay (box_kinds BOX) is not displayNone");
        c.that(!SceneSemantics.displayNone(s, 8), "a raw Display.NONE row alone is not the effective display");
        final SceneSemantics.TextStyle ts = new SceneSemantics.TextStyle().resolve(s, t, 3);
        c.eq(ts.color, 0xFF445566, "explicit child color wins");
        c.that(ts.fontSize == 20f, "root font size inherited across parent");
        c.eq(ts.fontWeight, 700, "parent font weight inherited");
        c.that(ts.italic, "parent italic inherited");
        c.eq(ts.align, NvTables.Values.TextAlign.CENTER, "root text align inherited");
    }

    static void nodes(Check c) {
        final PackedSceneBuilder b = builder();
        final SceneReader s = b.attach(new SceneReader());
        final int root = b.nodeId(1);
        final int child = child(b);
        c.eq(s.frameId(), 9, "frame id");
        c.eq(s.sceneEpoch(), 3, "scene epoch");
        c.eq(s.nodeCapacity(), CAP, "capacity");
        c.that(!s.isLive(0) && s.isLive(1) && s.isLive(2) && !s.isLive(3) && !s.isLive(4) && !s.isLive(-1), "liveness");
        c.eq(s.nodeId(2), child, "child id");
        c.eq(child, (3 << 24) | 2, "generation 3");
        c.eq(s.nodeId(3), 0, "free slot id");
        c.eq(s.resolve(child), 2, "resolve");
        c.eq(s.resolve((2 << 24) | 2), -1, "stale generation");
        c.eq(s.resolve(3), -1, "free slot");
        c.eq(s.resolve(0), -1, "null id");
        c.eq(s.resolve(CAP), -1, "past capacity");
        c.eq(SceneReader.indexOf(child), 2, "indexOf");
        c.eq(SceneReader.generationOf(0xFF000001), 255, "generationOf unsigned");
        c.eq(s.parent(2), root, "parent");
        c.eq(s.parent(1), 0, "root parent");
        c.eq(s.childCount(1), 1, "child count");
        c.eq(s.childId(1, 0), child, "child id");
        c.throwsA(IndexOutOfBoundsException.class, () -> s.childId(1, 1), "child oob");
        c.throwsA(IndexOutOfBoundsException.class, () -> s.childId(1, -1), "child negative");
        c.eq(s.generation(2), 3, "generation");
        c.eq(s.effects(2), 5, "effects");
        c.eq(s.flags(2), io.github.nativeview.host.generated.NvRuntimeAbi.NODE_ROW_FLAG_LIVE, "flags");
        c.that(s.hasTable(2, VISUAL_SLOT) && s.hasTable(2, TEXT_SLOT) && !s.hasTable(1, TEXT_SLOT), "table bits");
        c.that(!s.hasTable(2, 127) && !s.hasTable(2, 128) && !s.hasTable(2, -1), "table bits out of range");
        c.that(s.x(2) == 4f && s.y(2) == 4.5f && s.width(2) == 5f && s.height(2) == 5.5f, "rect");
        c.throwsA(IndexOutOfBoundsException.class, () -> s.x(CAP), "rect oob");
        c.throwsA(IndexOutOfBoundsException.class, () -> s.parent(CAP), "row oob");

        // A corrupt child span (off + len past the slab, or `u32` wrap) never reads out of range.
        final ByteBuffer[] slabs = b.slabs();
        slabs[S_ROWS].putInt(32 + 24, 2);
        final SceneReader bad = new SceneReader().attach(b.header(), slabs);
        c.throwsA(IndexOutOfBoundsException.class, () -> bad.childCount(1), "span past slab");
        slabs[S_ROWS].putInt(32 + 20, -1);
        final SceneReader wrap = new SceneReader().attach(b.header(), slabs);
        c.throwsA(IndexOutOfBoundsException.class, () -> wrap.childId(1, 0), "span offset wrap");
    }

    static void tablesAndText(Check c) {
        final PackedSceneBuilder b = builder();
        final SceneReader s = b.attach(new SceneReader());
        final TableReader visual = s.findTable(VISUAL_KEY);
        final TableReader text = s.tableAtSlot(TEXT_SLOT);
        c.that(visual != null && visual == s.tableAtSlot(VISUAL_SLOT) && visual == s.table(0), "visual lookup");
        c.that(text != null && text.key().equals(TEXT_KEY), "text by slot");
        c.that(s.tableAtSlot(5) == null && s.tableAtSlot(-1) == null && s.tableAtSlot(128) == null, "missing slots");
        c.that(s.findTable(Key64.of("nv.missing")) == null, "missing key");
        c.that(s.primaryTable(2) == text && s.primaryTable(1) == null, "primary table");
        c.eq(s.rowOf(visual, 2), 2, "dense row");
        c.eq(visual.color(s.rowOf(visual, 2), BG), 0x22, "dense value");
        c.eq(visual.dirtyOwner(0), child(b), "dense dirty owner");
        c.eq(visual.detachedOwner(0), b.nodeId(1), "dense detached owner");
        c.eq(s.rowOf(text, 2), 0, "sparse row through the published index");
        c.eq(s.rowOf(text, 1), -1, "no table bit");
        c.eq(s.rowOf(text, 3), -1, "free node");
        c.eq(s.rowOf(null, 2), -1, "null table");
        c.that(s.text(text, 0, TEXT_FIELD).equals("h\u00e9"), "string field");
        c.that(s.text(3, 4).equals("\ud83d\ude80"), "astral text");
        c.that(s.text(7, 0).isEmpty(), "empty at end");
        c.throwsA(IndexOutOfBoundsException.class, () -> s.text(2, 1), "split char start");
        c.throwsA(IndexOutOfBoundsException.class, () -> s.text(0, 2), "split char end");
        c.throwsA(IndexOutOfBoundsException.class, () -> s.text(7, 1), "text oob");
        c.throwsA(IndexOutOfBoundsException.class, () -> s.text(8, 0), "offset past slab");
        c.throwsA(IndexOutOfBoundsException.class, () -> s.text(Integer.MAX_VALUE, 2), "text overflow");
        c.throwsA(IndexOutOfBoundsException.class, () -> s.table(2), "table oob");

        // An index entry whose row is owned by another generation of the slot is not the node's row.
        final ByteBuffer[] stale = b.slabs();
        stale[S_TABLES + TABLE_SLAB_STRIDE + TS_OWNERS].putInt(0, (1 << 24) | 2);
        final SceneReader st = new SceneReader().attach(b.header(), stale);
        c.eq(st.rowOf(st.tableAtSlot(TEXT_SLOT), 2), -1, "stale owner generation is no row");

        // Re-attach without the text table: the slot map is per frame, the old reader detached.
        final PackedSceneBuilder onlyVisual = new PackedSceneBuilder(CAP, 10L, 3).generation(2, 3).node(2, 1, 0f, 0f, 1f, 1f);
        onlyVisual.table(VISUAL_KEY, VISUAL_SLOT, 1, true).set(2, BG, 1);
        onlyVisual.attach(s);
        c.that(s.tableAtSlot(TEXT_SLOT) == null && s.primaryTable(2) == null, "slot map reset");
        c.that(!text.isAttached(), "a pooled table not published this frame is detached");
    }

    static void deltasAndScroll(Check c) {
        final PackedSceneBuilder b = builder().moved(3, 1).dirty(2).dirtyResources(3, 9, 0x80000000)
                .scroll(1, 0f, 30f).scroll((3 << 24) | 2, 4f, 0f);
        final SceneReader s = b.attach(new SceneReader());
        c.eq(s.dirtyCount(), 1, "dirty count");
        c.eq(s.dirtyIndex(0), 2, "dirty index");
        c.throwsA(IndexOutOfBoundsException.class, () -> s.dirtyIndex(1), "dirty oob");
        c.eq(s.movedCount(), 2, "moved count");
        c.that(s.movedIndex(0) == 3 && s.movedIndex(1) == 1, "moved indexes");
        c.throwsA(IndexOutOfBoundsException.class, () -> s.movedIndex(2), "moved oob");
        c.eq(s.removedId(0), 0x77, "removed");
        c.throwsA(IndexOutOfBoundsException.class, () -> s.removedId(1), "removed oob");
        c.that(s.dirtyResourceCount() == 3 && s.dirtyResource(1) == 9, "dirty resources");
        c.that(s.isResourceDirty(3) && s.isResourceDirty(0x80000000) && !s.isResourceDirty(4), "dirty resource lookup (unsigned)");
        c.eq(s.scrollCount(), 2, "scroll count");
        c.that(s.scrollY(1) == 30f && s.scrollX(1) == 0f, "root scroll");
        c.that(s.scrollX((3 << 24) | 2) == 4f, "child scroll");
        c.that(s.scrollX(2) == 0f && s.scrollY(99) == 0f && s.scrollIndexOf(0) == -1, "unscrolled nodes are zero");

        c.eq(s.relationTo(0L, 3), SceneReader.FRAME_RESET, "no previous frame");
        c.eq(s.relationTo(8L, 3), SceneReader.FRAME_NEXT, "the next frame");
        c.eq(s.relationTo(9L, 3), SceneReader.FRAME_SAME, "a redelivered frame");
        c.eq(s.relationTo(7L, 3), SceneReader.FRAME_RESET, "a skipped frame");
        c.eq(s.relationTo(8L, 2), SceneReader.FRAME_RESET, "another epoch");
    }

    static SceneException.Kind kindOf(Check c, Runnable body, String what) {
        final SceneException e = c.throwsA(SceneException.class, body, what);
        return e == null ? null : e.kind();
    }

    interface Corrupt {
        void apply(long[] h, ByteBuffer[] s);
    }

    static SceneException.Kind reject(Check c, PackedSceneBuilder b, Corrupt corrupt, String what) {
        final long[] h = b.header();
        final ByteBuffer[] s = b.slabs();
        corrupt.apply(h, s);
        return kindOf(c, () -> new SceneReader().attach(h, s), what);
    }

    static void rejects(Check c) {
        final PackedSceneBuilder b = builder();
        final int text = S_TABLES + TABLE_SLAB_STRIDE;
        final int textH = H_TABLES + TABLE_HEADER_STRIDE;
        c.that(reject(c, b, (h, s) -> h[H_SCHEMA] = 1L, "schema") == SceneException.Kind.SCHEMA_MISMATCH, "schema kind");
        c.that(reject(c, b, (h, s) -> s[S_ROWS] = RuntimeSceneTestBuffers.words(1), "short rows") == SceneException.Kind.MISSING_SLAB, "rows kind");
        reject(c, b, (h, s) -> s[S_RECTS] = RuntimeSceneTestBuffers.words(1), "short rects");
        reject(c, b, (h, s) -> s[S_TEXT] = null, "null text");
        reject(c, b, (h, s) -> h[H_CHILDREN_LEN] = 2, "short children");
        reject(c, b, (h, s) -> h[H_DIRTY_COUNT] = 3, "short dirty");
        reject(c, b, (h, s) -> h[H_SCROLL_COUNT] = 1, "short scroll offsets");
        reject(c, b, (h, s) -> h[H_NODE_CAPACITY] = -1, "negative capacity");
        reject(c, b, (h, s) -> h[H_NODE_CAPACITY] = (1 << 24) + 1, "capacity past index space");
        c.that(reject(c, builder().dirty(0), (h, s) -> { }, "dirty null slot") == SceneException.Kind.INVALID_NODE, "dirty kind");
        reject(c, builder().dirty(CAP), (h, s) -> { }, "dirty past capacity");
        reject(c, builder().dirty(-1), (h, s) -> { }, "dirty u32 max");
        reject(c, builder().moved(0), (h, s) -> { }, "moved null slot");
        reject(c, builder().moved(CAP), (h, s) -> { }, "moved past capacity");
        reject(c, builder().dirtyResources(9, 3), (h, s) -> { }, "unsorted dirty resources");
        reject(c, builder().dirtyResources(3, 3), (h, s) -> { }, "duplicate dirty resources");
        reject(c, builder().dirtyResources(0x80000000, 1), (h, s) -> { }, "dirty resources sort unsigned");
        reject(c, builder().scroll(5, 0f, 1f).scroll(2, 0f, 1f), (h, s) -> { }, "unsorted scroll offsets");
        reject(c, builder().scroll(5, 0f, 1f).scroll(5, 0f, 1f), (h, s) -> { }, "duplicate scroll offsets");
        c.that(reject(c, b, (h, s) -> h[textH + TH_SLOT] = VISUAL_SLOT, "duplicate slot") == SceneException.Kind.INVALID_TABLE, "duplicate kind");
        reject(c, b, (h, s) -> h[textH + TH_SLOT] = 128, "slot 128");
        reject(c, b, (h, s) -> h[H_TABLES + TH_ROW_COUNT] = CAP + 1, "dense rows past capacity");
        reject(c, b, (h, s) -> h[H_TABLES + TH_WORDS] = 0, "zero-word table");
        reject(c, b, (h, s) -> h[H_TABLE_COUNT] = MAX_TABLES + 1, "129 tables");
        reject(c, b, (h, s) -> h[textH + TH_ROW_COUNT] = 1L << 32, "row count past int");
        c.that(reject(c, b, (h, s) -> s[text + TS_ROWS] = null, "table rows missing") == SceneException.Kind.INVALID_TABLE, "table rows kind");
        reject(c, b, (h, s) -> s[text + TS_ROW_INDEX_PAGES] = null, "row index pages missing");
        reject(c, b, (h, s) -> h[textH + TH_ROW_INDEX_DIR_LEN] = 5, "row index dir past its slab");
        kindOf(c, () -> new SceneReader().attach(new long[3], b.slabs()), "short header");
        kindOf(c, () -> new SceneReader().attach(b.header(), new ByteBuffer[7]), "short slabs");
        kindOf(c, () -> new SceneReader().attach(null, null), "null arrays");
        // Compact arrays sized exactly to `headerLen(tableCount)` / `slabsLen(tableCount)` succeed;
        // arrays one element shorter are rejected.
        final long[] fullH = b.header();
        final ByteBuffer[] fullS = b.slabs();
        final int tCount = (int) fullH[H_TABLE_COUNT];
        final long[] compactH = java.util.Arrays.copyOf(fullH, io.github.nativeview.host.generated.NvJniFrame.headerLen(tCount));
        final ByteBuffer[] compactS = java.util.Arrays.copyOf(fullS, io.github.nativeview.host.generated.NvJniFrame.slabsLen(tCount));
        final SceneReader compactR = new SceneReader().attach(compactH, compactS);
        c.that(compactR.tableCount() == tCount, "compact attach preserves tableCount");
        kindOf(c, () -> new SceneReader().attach(java.util.Arrays.copyOf(compactH, compactH.length - 1), compactS),
                "compact header one word short");
        kindOf(c, () -> new SceneReader().attach(compactH, java.util.Arrays.copyOf(compactS, compactS.length - 1)),
                "compact slabs one slot short");
        final SceneReader empty = new PackedSceneBuilder(0, 1L, 0).dirty().attach(new SceneReader());
        c.that(empty.nodeCapacity() == 0 && !empty.isLive(0) && empty.resolve((1 << 24) | 1) == -1, "empty frame");
    }

    /** A rejected or released frame leaves nothing readable, through retained references too. */
    static void detach(Check c) {
        final PackedSceneBuilder b = builder();
        final SceneReader live = b.attach(new SceneReader());
        final TableReader retained = live.findTable(TEXT_KEY);
        final PackedSceneBuilder bad = builder().dirty(0);
        kindOf(c, () -> live.attach(bad.header(), bad.slabs()), "reject over a live frame");
        c.that(live.nodeCapacity() == 0 && live.tableCount() == 0 && live.tableAtSlot(VISUAL_SLOT) == null && !live.isLive(1),
                "rejected frame leaves the reader detached");
        c.throwsA(IndexOutOfBoundsException.class, () -> live.x(1), "detached reads throw instead of touching freed buffers");
        c.that(!retained.isAttached(), "a retained table reader is detached with the frame");
        c.throwsA(IndexOutOfBoundsException.class, () -> retained.word(0, 0), "retained table reader refuses reads");

        b.attach(live);
        final TableReader visual = live.findTable(VISUAL_KEY);
        live.detach();
        c.that(live.nodeCapacity() == 0 && live.dirtyCount() == 0 && live.movedCount() == 0 && live.scrollCount() == 0
                && live.findTable(VISUAL_KEY) == null, "detach");
        c.throwsA(IndexOutOfBoundsException.class, () -> visual.color(2, BG), "released dense table refuses reads");
        c.throwsA(IndexOutOfBoundsException.class, () -> live.dirtyResource(0), "released deltas refuse reads");
    }

    static void steadyState(Check c) {
        if (!Alloc.supported()) return;
        final SceneReader s = new SceneReader();
        final PackedSceneBuilder b = builder().moved(3).scroll(1, 0f, 2f).overlay(2, 0f, 0f, 10f, 10f,
                io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS
                        | io.github.nativeview.host.generated.NvRuntimeAbi.OVERLAY_FLAG_CLOSE_ON_ESCAPE, 0, 0, 1);
        final long[] h = b.header();
        final ByteBuffer[] slabs = b.slabs();
        s.attach(h, slabs);
        final int[] sink = new int[1];
        final IntConsumer noDismiss = id -> sink[0] += id;
        final Runnable body = () -> {
            for (int frame = 0; frame < 64; frame++) {
                s.attach(h, slabs);
                for (int d = 0; d < s.dirtyCount(); d++) {
                    final int i = s.dirtyIndex(d);
                    sink[0] += s.nodeId(i) + s.childCount(i) + Float.floatToRawIntBits(s.width(i))
                            + s.rowOf(s.tableAtSlot(TEXT_SLOT), i) + s.rowOf(s.tableAtSlot(VISUAL_SLOT), i)
                            + Float.floatToRawIntBits(s.scrollY(s.nodeId(i)));
                }
                for (int m = 0; m < s.movedCount(); m++) sink[0] += s.movedIndex(m);
                final OverlaySlab o = s.overlays();
                sink[0] += o.topLayerState(child(b));
                s.detach();
                sink[0] += (int) o.pressOutcome(50f, 50f, child(b), noDismiss) + s.facts().closeTarget() + s.facts().topmostModal();
            }
        };
        for (int w = 0; w < 256; w++) body.run(); // Warm past HotSpot C2 compilation before measuring steady-state allocs.
        final long bytes = Alloc.bytes(body);
        c.eq(bytes, 0, "steady-state packed attach + O(1) reads + overlay policy + detach allocate nothing");

        // Verify SceneReader.text() preserves direct ByteBuffer position and allocates no duplicate view across detach/attach.
        final int textPosBefore = ((java.nio.Buffer) slabs[S_TEXT]).position();
        s.attach(h, slabs);
        final String decoded = s.text(0, 3);
        c.eq(decoded, "h\u00e9", "direct text read");
        c.eq(((java.nio.Buffer) slabs[S_TEXT]).position(), textPosBefore, "text slab position preserved");
        s.detach();
        final Runnable emptyTextLoop = () -> {
            for (int frame = 0; frame < 64; frame++) {
                s.attach(h, slabs);
                sink[0] += s.text(0, 0).length();
                s.detach();
            }
        };
        for (int w = 0; w < 64; w++) emptyTextLoop.run();
        c.eq(Alloc.bytes(emptyTextLoop), 0, "steady-state attach + empty text + detach allocates 0 bytes");
    }

    static void paramOverrides(Check c) {
        final PackedSceneBuilder b = builder();
        final long[] h = b.header();
        final ByteBuffer[] sl = b.slabs();
        final int n1 = b.nodeId(1), n2 = child(b);
        final ByteBuffer ovs = ByteBuffer.allocateDirect(3 * NvRuntimeAbi.SIZEOF_PARAM_OVERRIDE).order(java.nio.ByteOrder.LITTLE_ENDIAN);
        ovs.putInt(0, n1).putInt(4, NvRuntimeAbi.PARAM_OVERRIDE_F32).putLong(8, 10L).putFloat(16, 0.75f);
        ovs.putInt(32, n1).putInt(36, NvRuntimeAbi.PARAM_OVERRIDE_I32).putLong(40, 20L).putInt(48, -37);
        ovs.putInt(64, n2).putInt(68, NvRuntimeAbi.PARAM_OVERRIDE_VEC2).putLong(72, 10L).putFloat(80, 1.5f).putFloat(84, 2.5f);
        h[H_PARAM_OVERRIDE_COUNT] = 3;
        sl[S_PARAM_OVERRIDES] = ovs;
        final SceneReader s = new SceneReader().attach(h, sl);
        c.eq(s.paramOverrideCount(), 3, "paramOverrideCount");
        final long r1 = s.paramOverridesRange(n1);
        c.eq((int) (r1 >>> 32), 0, "paramOverridesRange n1 start");
        c.eq((int) r1, 2, "paramOverridesRange n1 end");
        c.eq(s.paramOverrideNodeId(0), n1, "paramOverrideNodeId 0");
        c.eq(s.paramOverrideKind(0), NvRuntimeAbi.PARAM_OVERRIDE_F32, "paramOverrideKind 0");
        c.eq(s.paramOverrideKey(0), 10L, "paramOverrideKey 0");
        c.that(s.paramOverrideFloat(0, 0) == 0.75f, "paramOverrideFloat 0");
        c.eq(s.paramOverrideInt(1), -37, "paramOverrideInt 1");
        final long r2 = s.paramOverridesRange(n2);
        c.eq((int) (r2 >>> 32), 2, "paramOverridesRange n2 start");
        c.eq((int) r2, 3, "paramOverridesRange n2 end");
        c.eq(s.paramOverridesRange((9 << 24) | 3), 0L, "paramOverridesRange absent");
        // Reject invalid kind & unsorted (node_id, key).
        final ByteBuffer badKind = ByteBuffer.allocateDirect(NvRuntimeAbi.SIZEOF_PARAM_OVERRIDE).order(java.nio.ByteOrder.LITTLE_ENDIAN);
        badKind.putInt(0, n1).putInt(4, NvRuntimeAbi.PARAM_OVERRIDE_KIND_MAX + 1).putLong(8, 1L);
        c.that(reject(c, b, (hh, sll) -> { hh[H_PARAM_OVERRIDE_COUNT] = 1; sll[S_PARAM_OVERRIDES] = badKind; }, "bad param kind")
                == SceneException.Kind.INVALID_NODE, "bad param kind rejected");
        final ByteBuffer unsorted = ByteBuffer.allocateDirect(2 * NvRuntimeAbi.SIZEOF_PARAM_OVERRIDE).order(java.nio.ByteOrder.LITTLE_ENDIAN);
        unsorted.putInt(0, n2).putInt(4, 0).putLong(8, 1L);
        unsorted.putInt(32, n1).putInt(36, 0).putLong(40, 1L);
        c.that(reject(c, b, (hh, sll) -> { hh[H_PARAM_OVERRIDE_COUNT] = 2; sll[S_PARAM_OVERRIDES] = unsorted; }, "unsorted params")
                == SceneException.Kind.INVALID_NODE, "unsorted params rejected");
    }
}

/** Small direct little-endian buffers for corrupting packed frames. */
final class RuntimeSceneTestBuffers {
    private RuntimeSceneTestBuffers() {}

    static ByteBuffer words(int... w) {
        return TableSceneTest.words(w);
    }
}
