package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;

/** Unit tests for {@link FontSettings}, {@link BackgroundFill}, and inherited {@code fontVariations}. */
final class FontSettingsAndFillTest {
    private FontSettingsAndFillTest() {}

    static void run(Check c) {
        testFontVariations(c);
        testFontFeaturesAndParagraphRuns(c);
        testParagraphViewDirectBuffersAndZeroAlloc(c);
        testBackgroundFill(c);
        testInheritedFontVariations(c);
        testTextRes(c);
    }

    private static void testFontFeaturesAndParagraphRuns(Check c) {
        final int tnum = FontSettings.tag("tnum");
        final int ss01 = FontSettings.tag("ss01");
        final FontSettings f = FontSettings.of(new int[] {tnum, ss01, tnum}, new float[] {0f, 1f, 1f});
        c.eq(f.size(), 2, "features dedupe last-wins");
        c.that("'ss01' 1, 'tnum' 1".equals(f.toAndroidSettings()), "android feature settings: " + f.toAndroidSettings());
        final java.nio.ByteBuffer bytes = java.nio.ByteBuffer.wrap(f.encode());
        c.that(f.equals(FontSettings.decode(bytes, true)), "features round-trip");
        c.that(f.equals(FontSettings.decode(bytes, false)), "one wire format for axes and features");
        for (float bad : new float[] {1.5f, -1f, 65536f}) {
            final java.nio.ByteBuffer raw = java.nio.ByteBuffer.wrap(FontSettings.of(new int[] {tnum}, new float[] {bad}).encode());
            c.that(FontSettings.decode(raw, true) == null, "feature value " + bad + " rejected");
            c.that(FontSettings.decode(raw, false) != null, "axis value " + bad + " accepted");
        }
        c.that(!FontSettings.FEATURES_KIND.equals(FontSettings.VARIATIONS_KIND), "distinct kinds");

        final ParagraphRuns a = new ParagraphRunsBuilder("£32.50").run(0, 3, 40f).features("'tnum' 1")
                .run(3, 6, 24f).features("'tnum' 1").baselineShift(12f).build();
        final ParagraphRuns same = new ParagraphRunsBuilder("£32.50").run(0, 3, 40f).features("'tnum' 1")
                .run(3, 6, 24f).features("'tnum' 1").baselineShift(12f).node(9).build();
        final ParagraphRuns shifted = new ParagraphRunsBuilder("£32.50").run(0, 3, 40f).features("'tnum' 1")
                .run(3, 6, 24f).features("'tnum' 1").baselineShift(10f).build();
        c.that(a.equals(same) && a.hashCode() == same.hashCode(), "node ids do not key the layout");
        c.that(!a.equals(shifted), "baseline shifts key the layout");
        c.that(a.features(1).equals("'tnum' 1") && a.variations(1) == null, "per-run settings accessors");
        c.that(a.baselineShift(1) == 12f && a.baselineShift(0) == 0f, "per-run baseline shift");
        c.that(ParagraphRuns.single("x", 16f, 400).size() == 1, "single-run paragraph");
    }

    private static void testParagraphViewDirectBuffersAndZeroAlloc(Check c) {
        // Multi-run paragraph with UTF-8 BMP + astral emoji (4-byte UTF-8 = 2 UTF-16 code units),
        // font families, font variations, font features, hidden run, and baseline shift.
        final byte[] run0Bytes = "Hi \ud83d\ude80 ".getBytes(StandardCharsets.UTF_8); // 8 UTF-8 bytes, 6 UTF-16 units
        final byte[] run1Bytes = "£32".getBytes(StandardCharsets.UTF_8); // 4 UTF-8 bytes, 3 UTF-16 units
        final byte[] fullTextBytes = new byte[run0Bytes.length + run1Bytes.length];
        System.arraycopy(run0Bytes, 0, fullTextBytes, 0, run0Bytes.length);
        System.arraycopy(run1Bytes, 0, fullTextBytes, run0Bytes.length, run1Bytes.length);

        final byte[] famSlabBytes = "monospace\u0000serif".getBytes(StandardCharsets.UTF_8);
        final ByteBuffer textBuf = ByteBuffer.allocateDirect(fullTextBytes.length);
        textBuf.put(fullTextBytes).flip();
        final ByteBuffer famBuf = ByteBuffer.allocateDirect(famSlabBytes.length);
        famBuf.put(famSlabBytes).flip();

        final ByteBuffer settingsBuf = ByteBuffer.allocateDirect(2 * NvRuntimeAbi.SIZEOF_FONT_SETTING)
                .order(ByteOrder.LITTLE_ENDIAN);
        settingsBuf.putInt(0, FontSettings.TAG_WGHT);
        settingsBuf.putFloat(4, 650f);
        settingsBuf.putInt(NvRuntimeAbi.SIZEOF_FONT_SETTING, FontSettings.tag("tnum"));
        settingsBuf.putFloat(NvRuntimeAbi.SIZEOF_FONT_SETTING + 4, 1f);

        final ByteBuffer runsBuf = ByteBuffer.allocateDirect(2 * NvRuntimeAbi.SIZEOF_TEXT_RUN)
                .order(ByteOrder.LITTLE_ENDIAN);
        // Run 0: visible, node 10, monospace, wght=650
        runsBuf.putInt(NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_OFF, 0);
        runsBuf.putInt(NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_LEN, run0Bytes.length);
        runsBuf.putInt(NvRuntimeAbi.TEXT_RUN_OFFSET_NODE_ID, 10);
        runsBuf.putFloat(NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_SIZE, 18f);
        runsBuf.putInt(NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_OFF, 0);
        runsBuf.putInt(NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_LEN, 9);
        runsBuf.putShort(NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_WEIGHT, (short) 600);
        runsBuf.put(NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_STYLE, (byte) NvTables.Values.FontStyle.ITALIC);
        runsBuf.putShort(NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_VAR_OFF, (short) 0);
        runsBuf.putShort(NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_VAR_LEN, (short) 1);
        // Run 1: hidden, node 11, serif, tnum=1, baselineShift=4f
        final int r1 = NvRuntimeAbi.SIZEOF_TEXT_RUN;
        runsBuf.putInt(r1 + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_OFF, run0Bytes.length);
        runsBuf.putInt(r1 + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_LEN, run1Bytes.length);
        runsBuf.putInt(r1 + NvRuntimeAbi.TEXT_RUN_OFFSET_NODE_ID, 11);
        runsBuf.putFloat(r1 + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_SIZE, 24f);
        runsBuf.putInt(r1 + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_OFF, 10);
        runsBuf.putInt(r1 + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_LEN, 5);
        runsBuf.putShort(r1 + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_WEIGHT, (short) 700);
        runsBuf.put(r1 + NvRuntimeAbi.TEXT_RUN_OFFSET_RUN_FLAGS, (byte) NvRuntimeAbi.TEXT_RUN_FLAG_HIDDEN);
        runsBuf.putShort(r1 + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FEAT_OFF, (short) 1);
        runsBuf.putShort(r1 + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FEAT_LEN, (short) 1);
        runsBuf.putFloat(r1 + NvRuntimeAbi.TEXT_RUN_OFFSET_BASELINE_SHIFT, 4f);

        final ParagraphView v = new ParagraphView();
        v.attach(textBuf, 0, fullTextBytes.length, runsBuf, 2, famBuf, famSlabBytes.length,
                settingsBuf, 2, NvTables.Values.TextAlign.CENTER, NvRuntimeAbi.BASE_DIR_LTR, 3, 0, 0, 0);
        c.eq(v.runCount(), 2, "ParagraphView runCount");
        c.eq(v.utf16Length(), 9, "ParagraphView UTF-16 length counts surrogate pair as 2");
        c.eq(v.runUtf16Length(0), 6, "run 0 UTF-16 length");
        c.eq(v.runUtf16Length(1), 3, "run 1 UTF-16 length");
        c.eq(v.hitTestNodeIdAtUtf16Offset(4), 10, "hit test on emoji surrogate maps to run 0");
        c.eq(v.hitTestNodeIdAtUtf16Offset(6), 0, "hit test on HIDDEN run 1 returns 0");
        c.eq(v.runFontFamily(0), "monospace", "run 0 font family");
        c.eq(v.runFontFamily(1), "serif", "run 1 font family");
        c.eq(v.runVariationsCss(0), "\"wght\" 650", "run 0 direct-buffer variations CSS");
        c.eq(v.runFeaturesCss(1), "\"tnum\" 1", "run 1 direct-buffer features CSS");
        c.that(v.runBaselineShift(1) == 4f, "run 1 baseline shift");
        final ParagraphRuns materialized = v.toParagraphRuns();
        c.eq(materialized.text, "Hi \ud83d\ude80 £32", "toParagraphRuns text parity");
        c.eq(materialized.starts[1], 6, "toParagraphRuns UTF-16 start parity");
        c.eq(materialized.ends[1], 9, "toParagraphRuns UTF-16 end parity");

        final ParagraphView.Snapshot snap = v.snapshot();
        c.that(v.layoutEquals(snap) && v.layoutHash() == snap.hashCode(), "Snapshot matches live ParagraphView");
        // Changing nodeId / runFlags MUST NOT change layoutHash or break layoutEquals!
        runsBuf.putInt(NvRuntimeAbi.TEXT_RUN_OFFSET_NODE_ID, 999);
        c.that(v.layoutEquals(snap) && v.layoutHash() == snap.hashCode(), "nodeId does not affect layout key");
        // Changing baselineShift MUST invalidate layoutEquals!
        runsBuf.putFloat(r1 + NvRuntimeAbi.TEXT_RUN_OFFSET_BASELINE_SHIFT, 8f);
        c.that(!v.layoutEquals(snap), "baselineShift invalidates layout key");
        runsBuf.putFloat(r1 + NvRuntimeAbi.TEXT_RUN_OFFSET_BASELINE_SHIFT, 4f);

        if (Alloc.supported()) {
            final int[] sink = new int[1];
            final Runnable body = () -> {
                for (int i = 0; i < 64; i++) {
                    v.attach(textBuf, 0, fullTextBytes.length, runsBuf, 2, famBuf, famSlabBytes.length,
                            settingsBuf, 2, NvTables.Values.TextAlign.CENTER, NvRuntimeAbi.BASE_DIR_LTR, 3, 0, 0, 0);
                    sink[0] += v.layoutHash()
                            + (v.layoutEquals(snap) ? 1 : 0)
                            + v.hitTestNodeIdAtUtf16Offset(4)
                            + v.runFontWeight(0)
                            + Float.floatToRawIntBits(v.runFontSize(1));
                    v.detach();
                }
            };
            for (int w = 0; w < 256; w++) body.run();
            c.eq(Alloc.bytes(body), 0, "steady-state ParagraphView attach + O(1) reads + hash + snapshot match + hitTest + detach allocate 0 bytes");
        }
        v.detach();
        c.eq(v.runCount(), 0, "detach clears ParagraphView");
    }

    private static void testFontVariations(Check c) {
        c.that(FontSettings.parseTag("wght") == FontSettings.TAG_WGHT, "parse wght");
        c.that(FontSettings.parseTag("wgt") == 0, "short tag rejected");
        c.that(FontSettings.parseTag("w\u001fht") == 0, "control char tag rejected");
        c.that(FontSettings.parseTag("w\u007fht") == 0, "DEL tag rejected");
        c.that(FontSettings.isValidTag(FontSettings.TAG_OPSZ), "opsz valid");

        // Canonical sorting + last-wins deduplication + -0.0 canonicalization.
        final FontSettings fv = FontSettings.of(
                new int[] {FontSettings.TAG_WGHT, FontSettings.TAG_OPSZ, FontSettings.TAG_WGHT, FontSettings.TAG_SLNT},
                new float[] {400f, 24f, 650f, -0.0f});
        c.eq(fv.size(), 3, "deduped axis count");
        c.eq(fv.tagAt(0), FontSettings.TAG_OPSZ, "sorted tag[0] = opsz");
        c.eq(fv.tagAt(1), FontSettings.TAG_SLNT, "sorted tag[1] = slnt");
        c.eq(fv.tagAt(2), FontSettings.TAG_WGHT, "sorted tag[2] = wght");
        c.that(fv.valueAt(2) == 650f, "last-wins dedup value");
        c.that(Float.floatToRawIntBits(fv.valueAt(1)) == 0, "-0.0 canonicalized to +0.0");
        c.that(fv.valueOf(FontSettings.TAG_WGHT, -1f) == 650f, "binary search hit");
        c.that(fv.valueOf(FontSettings.TAG_GRAD, -1f) == -1f, "binary search miss");
        c.eq(fv.toCssString(), "\"opsz\" 24, \"slnt\" 0, \"wght\" 650", "CSS format");
        c.eq(fv.toAndroidSettings(), "'opsz' 24, 'slnt' 0, 'wght' 650", "Android format");
        c.eq(FontSettings.EMPTY.toCssString(), "normal", "empty CSS normal");
        c.that(FontSettings.EMPTY.toAndroidSettings() == null, "empty Android null");

        // Round-trip wire encode/decode.
        final byte[] wire = fv.encode();
        final FontSettings decoded = FontSettings.decode(ByteBuffer.wrap(wire));
        c.that(fv.equals(decoded), "FontSettings wire round-trip");
        c.that(FontSettings.EMPTY.equals(FontSettings.decode(ByteBuffer.wrap(FontSettings.EMPTY.encode()))),
                "empty FontSettings wire round-trip");

        // Escaping for quotes and backslashes.
        final int trickyCss = FontSettings.tag("a\"\\z");
        final FontSettings cssEsc = FontSettings.of(new int[] {trickyCss}, new float[] {1.5f});
        c.eq(cssEsc.toCssString(), "\"a\\\"\\\\z\" 1.5", "CSS escaping");
        final int trickyAndroid = FontSettings.tag("a'\\z");
        final FontSettings andEsc = FontSettings.of(new int[] {trickyAndroid}, new float[] {2f});
        c.eq(andEsc.toAndroidSettings(), "'a\\'\\\\z' 2", "Android escaping");
        c.that(fv.equals(FontSettings.parseSettings(fv.toCssString())), "parseSettings round-trips CSS");
        c.that(fv.equals(FontSettings.parseSettings(fv.toAndroidSettings())), "parseSettings round-trips Android");
        c.that(FontSettings.EMPTY.equals(FontSettings.parseSettings("")), "parseSettings empty -> EMPTY");
        c.that(FontSettings.EMPTY.equals(FontSettings.parseSettings("normal")), "parseSettings normal -> EMPTY");

        // Cap at MAX_AXES = 32.
        final int[] manyTags = new int[35];
        final float[] manyVals = new float[35];
        for (int i = 0; i < 35; i++) {
            manyTags[i] = ((int) 'a' << 24) | ((int) 'a' << 16) | (('a' + (i / 26)) << 8) | ('a' + (i % 26));
            manyVals[i] = i;
        }
        c.eq(FontSettings.of(manyTags, manyVals).size(), FontSettings.MAX_SETTINGS, "capped at 32 axes");

        // Malformed wire rejection: unaligned, truncated, count > 32, -0.0, NaN, Inf, unsorted, dup, non-ASCII.
        c.that(FontSettings.decode(null) == null, "null rejected");
        c.that(FontSettings.decode(ByteBuffer.wrap(new byte[] {1, 2, 3})) == null, "unaligned rejected");
        c.that(FontSettings.decode(words(2, FontSettings.TAG_WGHT, Float.floatToRawIntBits(400f))) == null,
                "truncated rejected");
        c.that(FontSettings.decode(words(33)) == null, "count > 32 rejected");
        c.that(FontSettings.decode(words(1, FontSettings.TAG_SLNT, 0x80000000)) == null, "-0.0 rejected");
        c.that(FontSettings.decode(words(1, FontSettings.TAG_WGHT, Float.floatToRawIntBits(Float.NaN))) == null,
                "NaN rejected");
        c.that(FontSettings.decode(words(1, FontSettings.TAG_WGHT, Float.floatToRawIntBits(Float.POSITIVE_INFINITY))) == null,
                "Inf rejected");
        c.that(FontSettings.decode(words(2,
                FontSettings.TAG_WGHT, Float.floatToRawIntBits(400f),
                FontSettings.TAG_OPSZ, Float.floatToRawIntBits(16f))) == null,
                "unsorted rejected");
        c.that(FontSettings.decode(words(2,
                FontSettings.TAG_WGHT, Float.floatToRawIntBits(400f),
                FontSettings.TAG_WGHT, Float.floatToRawIntBits(700f))) == null,
                "duplicate rejected");
        c.that(FontSettings.decode(words(1, 0x00616263, Float.floatToRawIntBits(1f))) == null,
                "non-ASCII tag rejected");
    }

    private static void testBackgroundFill(Check c) {
        final BackgroundFill solid = BackgroundFill.solid(0xFF112233);
        c.that(solid.equals(BackgroundFill.decode(ByteBuffer.wrap(solid.encode()))), "Solid round-trip");
        c.eq(solid.toSrgbArgb(), Rgba.toArgb(0xFF112233), "Solid toSrgbArgb");

        for (BackgroundFill.ColorSpace cs : BackgroundFill.ColorSpace.values()) {
            final BackgroundFill ws = BackgroundFill.wideSolid(cs, 0.8f, 0.25f, 0.1f, 0.9f);
            final BackgroundFill dec = BackgroundFill.decode(ByteBuffer.wrap(ws.encode()));
            c.that(ws.equals(dec), "WideSolid round-trip " + cs);
        }

        // Out-of-gamut colors use CSS Color 4 OKLab chroma bisection matching Rust/C++ (Finding #14).
        final BackgroundFill p3Red = BackgroundFill.wideSolid(BackgroundFill.ColorSpace.DISPLAY_P3, 1f, 0f, 0f, 1f);
        final int p3Argb = p3Red.toSrgbArgb();
        c.that(((p3Argb >>> 24) & 0xFF) == 255
                && Math.abs(((p3Argb >>> 16) & 0xFF) - 255) <= 1
                && Math.abs(((p3Argb >>> 8) & 0xFF) - 52) <= 1
                && Math.abs((p3Argb & 0xFF) - 40) <= 1, "P3 red OKLab gamut-mapped ARGB");
        final BackgroundFill recGreen = BackgroundFill.wideSolid(BackgroundFill.ColorSpace.REC2020, 0f, 1f, 0f, 1f);
        final int recArgb = recGreen.toSrgbArgb();
        c.that(((recArgb >>> 24) & 0xFF) == 255
                && Math.abs(((recArgb >>> 16) & 0xFF) - 0) <= 1
                && Math.abs(((recArgb >>> 8) & 0xFF) - 237) <= 1
                && Math.abs((recArgb & 0xFF) - 126) <= 1, "Rec.2020 green OKLab gamut-mapped ARGB");
        final BackgroundFill hdrOrange = BackgroundFill.wideSolid(BackgroundFill.ColorSpace.LINEAR_SRGB, 2f, 0.5f, 0f, 1f);
        final int hdrArgb = hdrOrange.toSrgbArgb();
        c.that(((hdrArgb >>> 24) & 0xFF) == 255
                && Math.abs(((hdrArgb >>> 16) & 0xFF) - 255) <= 1
                && Math.abs(((hdrArgb >>> 8) & 0xFF) - 230) <= 1
                && Math.abs((hdrArgb & 0xFF) - 212) <= 1, "HDR linear-sRGB OKLab gamut-mapped ARGB");
        final float[] lin = new float[3];
        p3Red.toLinearSrgb(lin);
        c.that(lin[0] > 1.0f && lin[1] < 0f, "P3 red extends outside sRGB gamut in linear sRGB");

        // -0.0 canonicalizes on encode and is rejected on decode.
        final BackgroundFill negZ = BackgroundFill.wideSolid(BackgroundFill.ColorSpace.SRGB, -0.0f, 0.5f, 0.5f, 1f);
        c.that(Float.floatToRawIntBits(negZ.r) == 0, "WideSolid -0.0 canonicalized");
        c.that(BackgroundFill.decode(words(3, 1, 0x80000000, 0, 0, Float.floatToRawIntBits(1f))) == null,
                "WideSolid raw -0.0 rejected");
        c.that(BackgroundFill.decode(words(3, 5, 0, 0, 0, Float.floatToRawIntBits(1f))) == null,
                "WideSolid invalid color_space rejected");
        c.that(BackgroundFill.decode(words(3, 1, 0, 0, 0, Float.floatToRawIntBits(1.5f))) == null,
                "WideSolid alpha > 1 rejected");
        c.that(BackgroundFill.decode(words(3, 1, 0, 0, 0, Float.floatToRawIntBits(-0.1f))) == null,
                "WideSolid alpha < 0 rejected");
        c.that(BackgroundFill.decode(words(3, 1, Float.floatToRawIntBits(Float.NaN), 0, 0, Float.floatToRawIntBits(1f))) == null,
                "WideSolid NaN rejected");
        c.that(BackgroundFill.decode(words(3, 1, 0, 0, 0)) == null, "WideSolid short length rejected");
        c.that(BackgroundFill.decode(words(3, 1, 0, 0, 0, Float.floatToRawIntBits(1f), 0)) == null,
                "WideSolid extra word rejected");
    }

    private static void testInheritedFontVariations(Check c) {
        final PackedSceneBuilder b = new PackedSceneBuilder(8, 1L, 0);
        b.node(2, 1, 0f, 0f, 100f, 100f);
        b.node(3, 2, 0f, 0f, 100f, 30f);
        b.node(4, 2, 0f, 30f, 100f, 30f);
        b.node(5, 4, 0f, 0f, 100f, 30f);
        final PackedTable ty = b.table(NvTables.Typography.KEY, 0, NvTables.Typography.WORDS, NvTables.Typography.DENSE);
        ty.set(2, NvTables.Typography.FONT_VARIATIONS, 42);
        // Node 3 inherits 42; node 4 explicitly resets to 0; node 5 inherits 0 from node 4.
        ty.set(4, NvTables.Typography.FONT_VARIATIONS, 0);

        final SceneReader s = new SceneReader().attach(b.header(), b.slabs());
        final SceneSemantics.Tables t = new SceneSemantics.Tables().bind(s);
        final SceneSemantics.TextStyle st = new SceneSemantics.TextStyle();
        c.eq(st.resolve(s, t, 2).fontVariations, 42, "node 2 explicit fontVariations = 42");
        c.eq(st.resolve(s, t, 3).fontVariations, 42, "node 3 inherits fontVariations = 42");
        c.eq(st.resolve(s, t, 4).fontVariations, 0, "node 4 explicit reset fontVariations = 0");
        c.eq(st.resolve(s, t, 5).fontVariations, 0, "node 5 inherits reset fontVariations = 0");
    }

    private static void testTextRes(Check c) {
        final String[] cases = {"", "a", "ab", "abc", "abcd", "JetBrains Mono, monospace", "\u65e5\u672c\u8a9e\ud83d\ude80"};
        for (String s : cases) {
            final byte[] enc = TextRes.encode(s);
            c.that(enc != null && (enc.length & 3) == 0, "TextRes encode aligned: " + s);
            final ByteBuffer heap = ByteBuffer.wrap(enc);
            c.eq(TextRes.decode(heap), s, "TextRes heap round-trip");
            final ByteBuffer slice = TextRes.decodeSlice(heap);
            c.that(slice != null && slice.hasArray() && slice.array() == enc, "TextRes decodeSlice zero-copy");
            final ByteBuffer direct = ByteBuffer.allocateDirect(enc.length);
            direct.put(enc).flip();
            c.eq(TextRes.decode(direct), s, "TextRes direct round-trip");
        }
        c.that(TextRes.decode(ByteBuffer.wrap(new byte[0])) == null, "TextRes rejects empty");
        c.that(TextRes.decode(ByteBuffer.wrap(new byte[] {1, 0, 0, 0, 'a'})) == null, "TextRes rejects unaligned");
        c.that(TextRes.decode(ByteBuffer.wrap(new byte[] {8, 0, 0, 0, 'a', 'b', 'c', 'd'})) == null, "TextRes rejects lying length");
        c.that(TextRes.decode(ByteBuffer.wrap(new byte[] {0, 0, 0, 0, 0, 0, 0, 0})) == null, "TextRes rejects trailing word");
        c.that(TextRes.decode(ByteBuffer.wrap(new byte[] {1, 0, 0, 0, 'a', (byte) 0xFF, 0, 0})) == null, "TextRes rejects non-zero pad");
        c.that(TextRes.decode(ByteBuffer.wrap(new byte[] {1, 0, 0, 0, (byte) 0x80, 0, 0, 0})) == null, "TextRes rejects bad utf8");
        c.that(TextRes.encode("\uD800") == null, "TextRes rejects lone high surrogate");
        c.that(TextRes.encode("\uDC00") == null, "TextRes rejects lone low surrogate");
        c.that(TextRes.encode("a\uD800b") == null, "TextRes rejects unpaired surrogate mid-string");
        c.that(TextRes.decode(ByteBuffer.wrap(new byte[] {2, 0, 0, 0, (byte) 0xC0, (byte) 0xAF, 0, 0})) == null, "TextRes rejects overlong utf8");
        final byte[] huge = new byte[4 + TextRes.MAX_BYTES + 4];
        final int over = TextRes.MAX_BYTES + 1;
        huge[0] = (byte) over; huge[1] = (byte) (over >>> 8); huge[2] = (byte) (over >>> 16); huge[3] = (byte) (over >>> 24);
        c.that(TextRes.decode(ByteBuffer.wrap(huge)) == null, "TextRes rejects oversized");
    }

    private static ByteBuffer words(int... ws) {
        final ByteBuffer b = ByteBuffer.allocate(ws.length * 4).order(ByteOrder.LITTLE_ENDIAN);
        for (int w : ws) b.putInt(w);
        b.flip();
        return b;
    }
}
