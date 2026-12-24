package io.github.nativeview.host;

import io.github.nativeview.host.generated.FlatRecordVectors;
import io.github.nativeview.host.generated.NvBoxShadowsView;
import io.github.nativeview.host.generated.NvFilterListView;
import io.github.nativeview.host.generated.NvMaskImageView;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.io.ByteArrayOutputStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;

/** The generated flat record readers against the verdicts and values of the Rust reader. */
final class FlatRecordTest {
    private FlatRecordTest() {}

    static void run(Check c) {
        vectors(c);
        kinds(c);
        ownership(c);
        equality(c);
        accessors(c);
        c.that(SceneSemantics.isValidBlendMode(NvTables.Values.BlendMode.NORMAL), "blend normal");
        c.that(SceneSemantics.isValidBlendMode(NvTables.Values.BlendMode.PLUS_LIGHTER), "blend plus_lighter");
        c.that(!SceneSemantics.isValidBlendMode(NvRuntimeAbi.OVERRIDE_MIX_BLEND_MODE_MAX + 1), "blend above the last");
        c.that(!SceneSemantics.isValidBlendMode(-1), "blend negative");
    }

    /** {@code HEX} or {@code HEX+HEX*N} (the second part N times). */
    private static byte[] blob(String text) {
        final int plus = text.indexOf('+');
        if (plus < 0) return BinCodecTest.fromHex(text);
        final int star = text.indexOf('*');
        final ByteArrayOutputStream out = new ByteArrayOutputStream();
        final byte[] head = BinCodecTest.fromHex(text.substring(0, plus));
        final byte[] unit = BinCodecTest.fromHex(text.substring(plus + 1, star));
        out.write(head, 0, head.length);
        for (int n = Integer.parseInt(text.substring(star + 1)); n > 0; n--) out.write(unit, 0, unit.length);
        return out.toByteArray();
    }

    private static int[] words(String text) {
        if (text.equals("reject")) return null;
        final int[] out = new int[blob(text).length / 4];
        ByteBuffer.wrap(blob(text)).order(ByteOrder.LITTLE_ENDIAN).asIntBuffer().get(out);
        return out;
    }

    private static void vectors(Check c) {
        for (FlatRecordVectors.Record record : FlatRecordVectors.all()) {
            c.that(record.vectors.length > 50, record.kind + " has vectors");
            for (String line : record.vectors) {
                final String[] parts = line.split("\\|", -1);
                final byte[] bytes = blob(parts[1]);
                final int[] values = words(parts[2]);
                c.that(Arrays.equals(record.read(ByteBuffer.wrap(bytes)), values), record.kind + ": " + parts[0]);
                // Native memory in the middle of a big-endian buffer; its position stays.
                final ByteBuffer direct = ByteBuffer.allocateDirect(bytes.length + 7);
                direct.position(3);
                direct.put(bytes);
                direct.position(3).limit(3 + bytes.length);
                c.that(Arrays.equals(record.read(direct), values), record.kind + " direct: " + parts[0]);
                c.eq(direct.position(), 3, record.kind + " position: " + parts[0]);
                // Native memory as a frame hands it out.
                final ByteBuffer frame = ByteBuffer.allocateDirect(bytes.length).order(ByteOrder.LITTLE_ENDIAN);
                frame.put(bytes);
                frame.rewind();
                c.that(Arrays.equals(record.read(frame), values), record.kind + " frame: " + parts[0]);
            }
        }
    }

    private static void kinds(Check c) {
        c.that(NvMaskImageView.KIND.equals(Key64.of("nv.res.mask_image")), "mask kind");
        c.that(NvBoxShadowsView.KIND.equals(Key64.of("nv.res.box_shadows")), "shadows kind");
        c.that(NvFilterListView.KIND.equals(Key64.of("nv.res.filter_list")), "filter kind");
        c.that(NvMaskImageView.decode(null) == null, "no resource");
    }

    /** A view owns its values: it survives its frame's memory. */
    private static void ownership(Check c) {
        for (FlatRecordVectors.Record record : FlatRecordVectors.all()) {
            for (String line : record.vectors) {
                final String[] parts = line.split("\\|", -1);
                if (parts[2].equals("reject")) continue;
                final byte[] frame = blob(parts[1]);
                final ByteBuffer bytes = ByteBuffer.wrap(frame).order(ByteOrder.LITTLE_ENDIAN);
                final Object kept = record.decode(bytes);
                Arrays.fill(frame, (byte) 0xAA);
                c.that(Arrays.equals(record.words(kept), words(parts[2])), record.kind + " owns " + parts[0]);
            }
        }
    }

    private static NvBoxShadowsView shadows(NvBoxShadowsView.BoxShadow... shadows) {
        return NvBoxShadowsView.decode(ByteBuffer.wrap(NvBoxShadowsView.encode(shadows)));
    }

    private static NvBoxShadowsView.BoxShadow blur(float blur) {
        return new NvBoxShadowsView.BoxShadow(1f, 2f, blur, 0f, 7, false);
    }

    private static void same(Check c, Object a, Object b, String what) {
        c.that(a != null && a.equals(b) && a.hashCode() == b.hashCode(), what);
    }

    /** Views are equal exactly when they report the same. */
    private static void equality(Check c) {
        same(c, shadows(blur(4f)), shadows(blur(4f)), "equal shadows");
        same(c, shadows(blur(257f)), shadows(blur(1e9f)), "shadows beyond the same bound");
        c.that(!shadows(blur(4f)).equals(shadows(blur(5f))), "other blur");
        c.that(!shadows(blur(4f)).equals(shadows(blur(4f), blur(4f))), "other count");
        c.that(!shadows(blur(4f)).equals(null) && !shadows(blur(4f)).equals("x"), "other types");
        c.that(shadows() == shadows(), "an empty list is one instance");

        final int kind = NvRuntimeAbi.FILTER_STAGE_BLUR;
        // blur(2) as a function (kind and value) and without: hosts paint both the same.
        final NvFilterListView plain = filter(0, 0, new int[0], kind);
        same(c, plain, filter(0, 1, new int[] {1, Float.floatToRawIntBits(2f)}, kind), "functions do not count");
        c.that(!plain.equals(filter(1, 0, new int[0], kind)), "other material");
        c.that(!plain.equals(filter(0, 0, new int[0], NvRuntimeAbi.FILTER_STAGE_MATRIX)), "other stage");
        c.that(filter(0, 0, new int[0]) == filter(0, 0, new int[0]), "no filter is one instance");
        c.eq(filter(3, 0, new int[0]).materialHint, 3, "a material without stages");

        final NvMaskImageView a = image("/a.png"), b = image("/b.png");
        same(c, a, image("/a.png"), "equal masks");
        c.that(!a.equals(b), "other uri");
    }

    private static NvFilterListView filter(int material, int functions, int[] functionWords, int... kinds) {
        final ByteBuffer out = ByteBuffer.allocate((4 + functionWords.length + kinds.length * 22) * 4)
                .order(ByteOrder.LITTLE_ENDIAN);
        out.putInt(functions).putInt(kinds.length).putInt(4 + functionWords.length).putInt(material);
        for (int w : functionWords) out.putInt(w);
        for (int kind : kinds) {
            out.putInt(kind).putFloat(2f);
            for (int i = 0; i < 20; i++) out.putInt(0);
        }
        out.rewind();
        return NvFilterListView.decode(out);
    }

    private static NvMaskImageView image(String uri) {
        final byte[] utf8 = uri.getBytes(java.nio.charset.StandardCharsets.UTF_8);
        final ByteBuffer out = ByteBuffer.allocate(8 + (utf8.length + 3) / 4 * 4).order(ByteOrder.LITTLE_ENDIAN);
        out.putInt(NvRuntimeAbi.MASK_IMAGE_TAG_IMAGE).putInt(utf8.length).put(utf8);
        out.rewind();
        return NvMaskImageView.decode(out);
    }

    /** Items and array values outside their range read as zero. */
    private static void accessors(Check c) {
        final NvBoxShadowsView s = shadows(blur(4f), blur(8f));
        c.that(s.shadowBlurRadius(0) == 4f && s.shadowBlurRadius(1) == 8f, "items in range");
        final NvFilterListView f = filter(0, 0, new int[0], 1, 1);
        for (int i : new int[] {-1, 2, Integer.MIN_VALUE, Integer.MAX_VALUE}) {
            c.that(s.shadowBlurRadius(i) == 0f && s.shadowColor(i) == 0 && !s.shadowInset(i), "shadow " + i);
            c.that(f.stageKind(i) == 0 && f.stageF(i, 0) == 0f, "stage " + i);
        }
        c.that(f.stageF(0, 0) == 2f && f.stageF(1, 0) == 2f, "values in range");
        for (int k : new int[] {-1, 20, Integer.MIN_VALUE, Integer.MAX_VALUE}) c.that(f.stageF(0, k) == 0f && f.stageF(1, k) == 0f, "value " + k);
    }
}
