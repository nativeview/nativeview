package io.github.nativeview.host;

import static io.github.nativeview.host.generated.NvJniFrame.*;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;

/** Thorough {@link SceneValidationCache} and epoch invalidation tests for {@link SceneReader}. */
final class ValidationCacheTest {
    private ValidationCacheTest() {}

    static void run(Check c) {
        steadyStateAndInvalidation(c);
        hostileZeroEpochAndRejectedReset(c);
    }

    private static PackedSceneBuilder paragraphBuilder(int cap) {
        final PackedSceneBuilder b = new PackedSceneBuilder(cap, 1L, 1)
                .node(2, 1, 0f, 0f, 100f, 20f)
                .dirty(1, 2);
        b.appendText("h\u00e9llo");
        b.paragraph(2, PackedSceneBuilder.RunSpec.simple("h\u00e9 ok", 2, 0xFF000000, 14f, 400));
        return b;
    }

    private static ByteBuffer copyDirect(ByteBuffer src) {
        final ByteBuffer out = ByteBuffer.allocateDirect(src.capacity()).order(ByteOrder.LITTLE_ENDIAN);
        final ByteBuffer dup = src.duplicate();
        dup.clear();
        out.put(dup);
        out.clear();
        return out;
    }

    private static void steadyStateAndInvalidation(Check c) {
        final PackedSceneBuilder b = paragraphBuilder(4);
        final long[] h = b.header();
        final ByteBuffer[] s = b.slabs();
        h[H_SCENE_EPOCH] = 1L;
        h[H_TEXT_SLAB_EPOCH] = 10L;
        h[H_PARAGRAPH_EPOCH] = 20L;

        final SceneReader r = new SceneReader();

        // 1. Cold miss.
        r.attach(h, s);
        c.that(!r.lastTextSlabValidationCached(), "cold text miss");
        c.that(!r.lastParagraphValidationCached(), "cold paragraph miss");

        // 2. Steady-state cache hit (survives detach).
        r.detach();
        r.attach(h, s);
        c.that(r.lastTextSlabValidationCached(), "steady text hit");
        c.that(r.lastParagraphValidationCached(), "steady paragraph hit");

        // 3. Text buffer identity change invalidates both text and paragraph.
        final ByteBuffer[] sTextCopy = s.clone();
        sTextCopy[S_TEXT] = copyDirect(s[S_TEXT]);
        r.attach(h, sTextCopy);
        c.that(!r.lastTextSlabValidationCached(), "text buffer change invalidates text");
        c.that(!r.lastParagraphValidationCached(), "text buffer change invalidates paragraph");
        r.attach(h, sTextCopy);
        c.that(r.lastTextSlabValidationCached() && r.lastParagraphValidationCached(), "re-warmed after text copy");

        // 4. Paragraph buffer identity change keeps text cached, invalidates paragraph.
        final ByteBuffer[] sParaCopy = sTextCopy.clone();
        sParaCopy[S_PARAGRAPH_TEXT] = copyDirect(s[S_PARAGRAPH_TEXT]);
        r.attach(h, sParaCopy);
        c.that(r.lastTextSlabValidationCached(), "para buffer change keeps text cached");
        c.that(!r.lastParagraphValidationCached(), "para buffer change invalidates paragraph");

        // 5. Text length change invalidates both.
        r.attach(h, s);
        r.attach(h, s);
        final long[] hShortText = h.clone();
        hShortText[H_TEXT_LEN] = 3L; // "hé"
        r.attach(hShortText, s);
        c.that(!r.lastTextSlabValidationCached(), "text length change invalidates text");
        c.that(!r.lastParagraphValidationCached(), "text length change invalidates paragraph");

        // 6. text_slab_epoch bump invalidates BOTH text and paragraph.
        r.attach(h, s);
        r.attach(h, s);
        c.that(r.lastTextSlabValidationCached() && r.lastParagraphValidationCached(), "warm before text epoch bump");
        final long[] hTextEpoch = h.clone();
        hTextEpoch[H_TEXT_SLAB_EPOCH] = 11L;
        r.attach(hTextEpoch, s);
        c.that(!r.lastTextSlabValidationCached(), "text epoch bump invalidates text");
        c.that(!r.lastParagraphValidationCached(), "text epoch bump invalidates paragraph");

        // 7. paragraph_epoch bump keeps text cached, re-validates paragraph.
        r.attach(hTextEpoch, s);
        c.that(r.lastTextSlabValidationCached() && r.lastParagraphValidationCached(), "warm before para epoch bump");
        final long[] hParaEpoch = hTextEpoch.clone();
        hParaEpoch[H_PARAGRAPH_EPOCH] = 21L;
        r.attach(hParaEpoch, s);
        c.that(r.lastTextSlabValidationCached(), "para epoch bump keeps text cached");
        c.that(!r.lastParagraphValidationCached(), "para epoch bump invalidates paragraph");

        // 8. node_capacity change invalidates paragraph while keeping text cached.
        r.attach(hParaEpoch, s);
        c.that(r.lastTextSlabValidationCached() && r.lastParagraphValidationCached(), "warm before cap change");
        final PackedSceneBuilder b5 = paragraphBuilder(5);
        final long[] h5 = b5.header();
        final ByteBuffer[] s5 = b5.slabs();
        h5[H_SCENE_EPOCH] = 1L;
        h5[H_TEXT_SLAB_EPOCH] = 11L;
        h5[H_PARAGRAPH_EPOCH] = 21L;
        s5[S_TEXT] = s[S_TEXT];
        h5[H_TEXT_LEN] = h[H_TEXT_LEN];
        r.attach(h5, s5);
        c.that(r.lastTextSlabValidationCached(), "capacity change keeps text cached");
        c.that(!r.lastParagraphValidationCached(), "capacity change invalidates paragraph");

        // 9. scene_epoch change invalidates both.
        r.attach(h, s);
        r.attach(h, s);
        final long[] hSceneEpoch = h.clone();
        hSceneEpoch[H_SCENE_EPOCH] = 2L;
        r.attach(hSceneEpoch, s);
        c.that(!r.lastTextSlabValidationCached(), "scene epoch bump invalidates text");
        c.that(!r.lastParagraphValidationCached(), "scene epoch bump invalidates paragraph");
    }

    private static void hostileZeroEpochAndRejectedReset(Check c) {
        final PackedSceneBuilder b = paragraphBuilder(4);
        final long[] h = b.header();
        final ByteBuffer[] s = b.slabs();
        final SceneReader r = new SceneReader();

        // Hostile invalid UTF-8 with epoch == 0 is rejected and never cached.
        final long[] hZero = h.clone();
        hZero[H_TEXT_SLAB_EPOCH] = 0L;
        hZero[H_PARAGRAPH_EPOCH] = 0L;
        hZero[H_TEXT_LEN] = 3L;
        final ByteBuffer[] sBad = s.clone();
        sBad[S_TEXT] = ByteBuffer.allocateDirect(3).order(ByteOrder.LITTLE_ENDIAN);
        sBad[S_TEXT].put(new byte[]{(byte) 0xFF, (byte) 0xFE, (byte) 0x80});
        sBad[S_TEXT].clear();
        try {
            r.attach(hZero, sBad);
            c.that(false, "hostile epoch=0 invalid UTF-8 must throw");
        } catch (SceneException e) {
            c.that(e.kind() == SceneException.Kind.INVALID_UTF8, "hostile epoch=0 invalid UTF-8 kind");
        }
        c.that(!r.lastTextSlabValidationCached() && !r.lastParagraphValidationCached(), "rejected frame not cached");

        // Warm cache on valid frame.
        h[H_SCENE_EPOCH] = 1L;
        h[H_TEXT_SLAB_EPOCH] = 10L;
        h[H_PARAGRAPH_EPOCH] = 20L;
        r.attach(h, s);
        r.attach(h, s);
        c.that(r.lastTextSlabValidationCached() && r.lastParagraphValidationCached(), "warm before rejection");

        // Rejected frame resets cache so subsequent frame with prior cached key re-validates.
        final long[] hBadSchema = h.clone();
        hBadSchema[H_SCHEMA] ^= 1L;
        try {
            r.attach(hBadSchema, s);
            c.that(false, "bad schema must throw");
        } catch (SceneException e) {
            c.that(e.kind() == SceneException.Kind.SCHEMA_MISMATCH, "bad schema kind");
        }

        r.attach(h, s);
        c.that(!r.lastTextSlabValidationCached(), "post-reject text re-validates");
        c.that(!r.lastParagraphValidationCached(), "post-reject paragraph re-validates");
    }
}
