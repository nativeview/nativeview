package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;

/**
 * Reusable zero-copy direct-buffer reader over one {@code NvTextParagraphView} handed synchronously
 * to {@link NativeRuntime.TextMeasurer#measureParagraphView} and
 * {@link NativeRuntime.TextMeasurer#hitTestParagraphView}.
 *
 * <p>Lifetime: the native slabs backing {@code textBuf}, {@code runsBuf}, {@code familiesBuf}, and
 * {@code settingsBuf} are valid ONLY during the synchronous JNI callback; the JNI bridge calls
 * {@link #detach} unconditionally before returning to native code. Callers that cache layouts
 * across calls MUST take an owned {@link Snapshot} via {@link #snapshot()} on cache miss and probe
 * with {@link #layoutHash()} / {@link #layoutEquals(Snapshot)} (zero allocations on cache hit).
 */
public final class ParagraphView {
    private static final int RUN_SIZE = NvRuntimeAbi.SIZEOF_TEXT_RUN;
    private static final int SETTING_SIZE = NvRuntimeAbi.SIZEOF_FONT_SETTING;

    private ByteBuffer textBuf;
    private ByteBuffer textReadView;
    private int textBase;
    private int textLen;

    private ByteBuffer runsBuf;
    private int runsBase;
    private int runCount;

    private ByteBuffer familiesBuf;
    private ByteBuffer familiesReadView;
    private int familiesBase;
    private int familiesLen;

    private ByteBuffer settingsBuf;
    private int settingsBase;
    private int settingCount;

    private int textAlign;
    private int baseDirection;
    private int maxLines;
    private int whiteSpace;
    private int wordBreak;
    private int overflowWrap;

    private byte[] decodeScratch = new byte[256];

    public ParagraphView() {}

    /**
     * Rebinds this view to native direct buffers for the duration of one synchronous callback.
     *
     * <p>{@code textOff} allows {@code textBuf} to alias {@code familiesBuf} directly when the
     * paragraph text lives inside {@code NodeStore::text_slab}, avoiding a separate JNI
     * {@code DirectByteBuffer} wrapper per text node.
     */
    public void attach(
            ByteBuffer textBuf, int textOff, int textLen,
            ByteBuffer runsBuf, int runCount,
            ByteBuffer familiesBuf, int familiesLen,
            ByteBuffer settingsBuf, int settingCount,
            int textAlign, int baseDirection, int maxLines,
            int whiteSpace, int wordBreak, int overflowWrap) {
        if (textBuf != this.textBuf) {
            this.textBuf = textBuf;
            this.textReadView = null;
        }
        this.textBase = textBuf != null ? textBuf.position() + Math.max(0, textOff) : 0;
        this.textLen = textBuf != null && textLen > 0 ? textLen : 0;

        if (runsBuf != this.runsBuf) {
            this.runsBuf = runsBuf != null ? runsBuf.order(ByteOrder.LITTLE_ENDIAN) : null;
        }
        this.runsBase = this.runsBuf != null ? this.runsBuf.position() : 0;
        this.runCount = this.runsBuf != null && runCount > 0 ? runCount : 0;

        if (familiesBuf != this.familiesBuf) {
            this.familiesBuf = familiesBuf;
            this.familiesReadView = null;
        }
        this.familiesBase = familiesBuf != null ? familiesBuf.position() : 0;
        this.familiesLen = familiesBuf != null && familiesLen > 0 ? familiesLen : 0;

        if (settingsBuf != this.settingsBuf) {
            this.settingsBuf = settingsBuf != null ? settingsBuf.order(ByteOrder.LITTLE_ENDIAN) : null;
        }
        this.settingsBase = this.settingsBuf != null ? this.settingsBuf.position() : 0;
        this.settingCount = this.settingsBuf != null && settingCount > 0 ? settingCount : 0;

        this.textAlign = textAlign;
        this.baseDirection = baseDirection;
        this.maxLines = maxLines;
        this.whiteSpace = whiteSpace;
        this.wordBreak = wordBreak;
        this.overflowWrap = overflowWrap;
    }

    /** Clears all direct buffer references so stale native memory can never be read after return. */
    public void detach() {
        textBuf = textReadView = runsBuf = familiesBuf = familiesReadView = settingsBuf = null;
        textBase = textLen = runsBase = runCount = familiesBase = familiesLen = settingsBase = settingCount = 0;
        textAlign = baseDirection = maxLines = whiteSpace = wordBreak = overflowWrap = 0;
    }

    // ---- paragraph scalars (O(1), 0-alloc) -----------------------------------------------------

    public int textByteLength() { return textLen; }
    public boolean isEmpty() { return textLen == 0; }
    public int runCount() { return runCount; }
    public int settingCount() { return settingCount; }
    public int textAlign() { return textAlign; }
    public int baseDirection() { return baseDirection; }
    public int maxLines() { return maxLines; }
    public int whiteSpace() { return whiteSpace; }
    public int wordBreak() { return wordBreak; }
    public int overflowWrap() { return overflowWrap; }

    // ---- per-run scalars (O(1), 0-alloc) -------------------------------------------------------

    public int runTextByteOffset(int i) {
        return runsBuf.getInt(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_OFF));
    }

    public int runTextByteLength(int i) {
        return runsBuf.getInt(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_LEN));
    }

    public int runNodeId(int i) {
        return runsBuf.getInt(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_NODE_ID));
    }

    public int runFlags(int i) {
        return runsBuf.get(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_RUN_FLAGS)) & 0xFF;
    }

    public int runTextDecoration(int i) {
        return runsBuf.get(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_DECORATION)) & 0xFF;
    }

    public int runTextDecorationStyle(int i) {
        return runsBuf.get(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_DECORATION_STYLE)) & 0xFF;
    }

    public float runFontSize(int i) {
        return runsBuf.getFloat(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_SIZE));
    }

    public int runFontWeight(int i) {
        return runsBuf.getShort(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_WEIGHT)) & 0xFFFF;
    }

    public int runFontStyle(int i) {
        return runsBuf.get(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_STYLE)) & 0xFF;
    }

    public float runLetterSpacing(int i) {
        return runsBuf.getFloat(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_LETTER_SPACING));
    }

    public float runLineHeight(int i) {
        return runsBuf.getFloat(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT));
    }

    public int runLineHeightUnit(int i) {
        return runsBuf.get(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT_UNIT)) & 0xFF;
    }

    public float runBaselineShift(int i) {
        final float v = runsBuf.getFloat(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_BASELINE_SHIFT));
        return Float.isFinite(v) ? v : 0f;
    }

    public int runFontFamilyOffset(int i) {
        return runsBuf.getInt(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_OFF));
    }

    public int runFontFamilyLength(int i) {
        return runsBuf.getInt(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_LEN));
    }

    public int runVariationOffset(int i) {
        return runsBuf.getShort(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_VAR_OFF)) & 0xFFFF;
    }

    public int runVariationCount(int i) {
        return runsBuf.getShort(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_VAR_LEN)) & 0xFFFF;
    }

    public int runFeatureOffset(int i) {
        return runsBuf.getShort(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FEAT_OFF)) & 0xFFFF;
    }

    public int runFeatureCount(int i) {
        return runsBuf.getShort(runAt(i, NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FEAT_LEN)) & 0xFFFF;
    }

    public int settingTag(int settingIndex) {
        return settingsBuf.getInt(settingAt(settingIndex, NvRuntimeAbi.FONT_SETTING_OFFSET_TAG));
    }

    public float settingValue(int settingIndex) {
        return settingsBuf.getFloat(settingAt(settingIndex, NvRuntimeAbi.FONT_SETTING_OFFSET_VALUE));
    }

    // ---- UTF-8 / UTF-16 helpers (0-alloc) ------------------------------------------------------

    /** UTF-16 code-unit length of the full paragraph text (0 allocations). */
    public int utf16Length() {
        return textLen == 0 ? 0 : utf16Len(textBuf, textBase, textLen);
    }

    /** UTF-16 code-unit length of run {@code i}'s text slice (0 allocations). */
    public int runUtf16Length(int i) {
        final int off = runTextByteOffset(i);
        final int len = runTextByteLength(i);
        if (len <= 0 || off < 0 || off > textLen || len > textLen - off) return 0;
        return utf16Len(textBuf, textBase + off, len);
    }

    /**
     * Returns the index of the run covering {@code utf16Offset}, or {@code -1} if out of bounds
     * (zero allocations).
     */
    public int runIndexAtUtf16Offset(int utf16Offset) {
        if (utf16Offset < 0 || runCount == 0) return -1;
        int cursor = 0;
        for (int k = 0; k < runCount; k++) {
            final int next = cursor + runUtf16Length(k);
            if (utf16Offset >= cursor && utf16Offset < next) return k;
            cursor = next;
        }
        return -1;
    }

    /**
     * Resolves {@code utf16Offset} to its owning run's {@code nodeId}, or {@code 0} when out of
     * range or on a {@code TEXT_RUN_FLAG_HIDDEN} run (zero allocations).
     */
    public int hitTestNodeIdAtUtf16Offset(int utf16Offset) {
        final int k = runIndexAtUtf16Offset(utf16Offset);
        if (k < 0) return 0;
        return (runFlags(k) & NvRuntimeAbi.TEXT_RUN_FLAG_HIDDEN) != 0 ? 0 : runNodeId(k);
    }

    /** True when the paragraph's UTF-8 bytes exactly equal ASCII {@code expected} (0 allocations). */
    public boolean textEqualsAscii(String expected) {
        if (expected == null || expected.length() != textLen) return false;
        for (int i = 0; i < textLen; i++) {
            if ((textBuf.get(textBase + i) & 0xFF) != expected.charAt(i)) return false;
        }
        return true;
    }

    // ---- decoded Strings / CSS (called on cache miss or fallback) ------------------------------

    public String text() {
        return textLen == 0 ? "" : decodeSlice(textBuf, textBase, textLen, 0, textLen, false);
    }

    public String runText(int i) {
        final int off = runTextByteOffset(i);
        final int len = runTextByteLength(i);
        if (len <= 0 || off < 0 || off > textLen || len > textLen - off) return "";
        return decodeSlice(textBuf, textBase, textLen, off, len, false);
    }

    public String runFontFamily(int i) {
        final int off = runFontFamilyOffset(i);
        final int len = runFontFamilyLength(i);
        if (len <= 0 || off < 0 || off > familiesLen || len > familiesLen - off) return "";
        return decodeSlice(familiesBuf, familiesBase, familiesLen, off, len, true);
    }

    public String runVariationsCss(int i) {
        return FontSettings.formatDirectBufferCss(
                settingsBuf, settingsBase, settingCount, runVariationOffset(i), runVariationCount(i));
    }

    public String runFeaturesCss(int i) {
        return FontSettings.formatDirectBufferCss(
                settingsBuf, settingsBase, settingCount, runFeatureOffset(i), runFeatureCount(i));
    }

    /**
     * Materializes an owned {@link ParagraphRuns} for fallback {@link NativeRuntime.TextMeasurer}
     * implementations that only override {@code measure} / {@code measureParagraph}.
     */
    public ParagraphRuns toParagraphRuns() {
        final int n = runCount;
        final int[] starts = new int[n], ends = new int[n], nodeIds = new int[n], flags = new int[n];
        final int[] fontWeights = new int[n], fontStyles = new int[n], lineHeightUnits = new int[n];
        final float[] fontSizes = new float[n], letterSpacings = new float[n];
        final float[] lineHeights = new float[n], baselineShifts = new float[n];
        final String[] families = new String[n], variations = new String[n], features = new String[n];
        final String fullText;
        if (n == 0) {
            fullText = text();
        } else {
            final StringBuilder sb = new StringBuilder(textLen);
            for (int i = 0; i < n; i++) {
                starts[i] = sb.length();
                final String piece = runText(i);
                sb.append(piece);
                ends[i] = sb.length();
                nodeIds[i] = runNodeId(i);
                flags[i] = runFlags(i);
                fontSizes[i] = runFontSize(i);
                fontWeights[i] = runFontWeight(i);
                fontStyles[i] = runFontStyle(i);
                families[i] = runFontFamily(i);
                variations[i] = runVariationsCss(i);
                features[i] = runFeaturesCss(i);
                letterSpacings[i] = runLetterSpacing(i);
                lineHeights[i] = runLineHeight(i);
                lineHeightUnits[i] = runLineHeightUnit(i);
                baselineShifts[i] = runBaselineShift(i);
            }
            fullText = sb.toString();
        }
        return new ParagraphRuns(
                fullText, starts, ends, nodeIds, flags, fontSizes, fontWeights, fontStyles,
                families, variations, features, letterSpacings, lineHeights, lineHeightUnits,
                baselineShifts, textAlign, baseDirection, maxLines, whiteSpace, wordBreak, overflowWrap);
    }

    // ---- layout-key hash & compact owned Snapshot (0-alloc probe on cache hit) -----------------

    /**
     * Computes a hash over all layout-affecting fields directly from the direct buffers with zero
     * heap allocations (ignores {@code nodeId}, colors, decorations, {@code runFlags}, and resource
     * IDs, matching {@link ParagraphRuns#hashCode}).
     */
    public int layoutHash() {
        int h = 1;
        for (int i = 0; i < textLen; i++) {
            h = 31 * h + textBuf.get(textBase + i);
        }
        h = 31 * h + runCount;
        for (int i = 0; i < runCount; i++) {
            final int rat = runsBase + i * RUN_SIZE;
            h = 31 * h + runsBuf.getInt(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_OFF);
            h = 31 * h + runsBuf.getInt(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_LEN);
            h = 31 * h + canonicalFloatBits(runsBuf.getFloat(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_SIZE));
            h = 31 * h + (runsBuf.getShort(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_WEIGHT) & 0xFFFF);
            h = 31 * h + (runsBuf.get(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_STYLE) & 0xFF);
            h = 31 * h + canonicalFloatBits(runsBuf.getFloat(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_LETTER_SPACING));
            h = 31 * h + canonicalFloatBits(runsBuf.getFloat(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT));
            h = 31 * h + (runsBuf.get(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT_UNIT) & 0xFF);
            h = 31 * h + canonicalFloatBits(finiteOrZero(runsBuf.getFloat(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_BASELINE_SHIFT)));
            final int ffOff = runsBuf.getInt(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_OFF);
            final int ffLen = runsBuf.getInt(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_LEN);
            final int effFfLen = (ffOff >= 0 && ffLen > 0 && ffOff <= familiesLen && ffLen <= familiesLen - ffOff) ? ffLen : 0;
            h = 31 * h + effFfLen;
            for (int b = 0; b < effFfLen; b++) {
                h = 31 * h + familiesBuf.get(familiesBase + ffOff + b);
            }
            h = hashSettings(h, runVariationOffset(i), runVariationCount(i));
            h = hashSettings(h, runFeatureOffset(i), runFeatureCount(i));
        }
        h = 31 * h + ((((textAlign * 31 + baseDirection) * 31 + maxLines) * 31 + whiteSpace) * 31 + wordBreak) * 31
                + overflowWrap;
        return h;
    }

    private int hashSettings(int h, int off, int len) {
        final int effLen = (settingsBuf != null && len > 0 && off >= 0 && off <= settingCount && len <= settingCount - off) ? len : 0;
        h = 31 * h + effLen;
        for (int k = 0; k < effLen; k++) {
            final int sat = settingsBase + (off + k) * SETTING_SIZE;
            h = 31 * h + settingsBuf.getInt(sat + NvRuntimeAbi.FONT_SETTING_OFFSET_TAG);
            h = 31 * h + canonicalFloatBits(settingsBuf.getFloat(sat + NvRuntimeAbi.FONT_SETTING_OFFSET_VALUE));
        }
        return h;
    }

    /**
     * Copies only the layout-affecting bytes referenced by this paragraph (never the whole
     * {@code font_families_slab}) into a compact owned {@link Snapshot} safe to store in an LRU
     * cache after {@link #detach}.
     */
    public Snapshot snapshot() {
        final byte[] textCopy = new byte[textLen];
        copyBytes(textBuf, textBase, textCopy, 0, textLen);

        final int n = runCount;
        final int[] runFields = new int[n * Snapshot.FIELDS_PER_RUN];
        int totalFamBytes = 0;
        int totalSettings = 0;
        for (int i = 0; i < n; i++) {
            final int ffOff = runFontFamilyOffset(i);
            final int ffLen = runFontFamilyLength(i);
            if (ffOff >= 0 && ffLen > 0 && ffOff <= familiesLen && ffLen <= familiesLen - ffOff) {
                totalFamBytes += ffLen;
            }
            totalSettings += effectiveSettingLen(runVariationOffset(i), runVariationCount(i));
            totalSettings += effectiveSettingLen(runFeatureOffset(i), runFeatureCount(i));
        }
        final byte[] famCopy = totalFamBytes == 0 ? Snapshot.EMPTY_BYTES : new byte[totalFamBytes];
        final int[] settingWords = totalSettings == 0 ? Snapshot.EMPTY_INTS : new int[totalSettings * 2];
        int famPos = 0;
        int setPos = 0;
        for (int i = 0; i < n; i++) {
            final int base = i * Snapshot.FIELDS_PER_RUN;
            final int rat = runsBase + i * RUN_SIZE;
            runFields[base] = runsBuf.getInt(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_OFF);
            runFields[base + 1] = runsBuf.getInt(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_LEN);
            runFields[base + 2] = canonicalFloatBits(runsBuf.getFloat(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_SIZE));
            runFields[base + 3] = (runsBuf.getShort(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_WEIGHT) & 0xFFFF)
                    | ((runsBuf.get(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_STYLE) & 0xFF) << 16)
                    | ((runsBuf.get(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT_UNIT) & 0xFF) << 24);
            runFields[base + 4] = canonicalFloatBits(runsBuf.getFloat(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_LETTER_SPACING));
            runFields[base + 5] = canonicalFloatBits(runsBuf.getFloat(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT));
            runFields[base + 6] = canonicalFloatBits(finiteOrZero(runsBuf.getFloat(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_BASELINE_SHIFT)));

            final int ffOff = runsBuf.getInt(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_OFF);
            final int ffLen = runsBuf.getInt(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_LEN);
            final int effFfLen = (ffOff >= 0 && ffLen > 0 && ffOff <= familiesLen && ffLen <= familiesLen - ffOff) ? ffLen : 0;
            runFields[base + 7] = famPos;
            runFields[base + 8] = effFfLen;
            if (effFfLen > 0) {
                copyBytes(familiesBuf, familiesBase + ffOff, famCopy, famPos, effFfLen);
                famPos += effFfLen;
            }
            final int vOff = runVariationOffset(i);
            final int vLen = effectiveSettingLen(vOff, runVariationCount(i));
            runFields[base + 9] = setPos;
            runFields[base + 10] = vLen;
            for (int k = 0; k < vLen; k++) {
                final int sat = settingsBase + (vOff + k) * SETTING_SIZE;
                settingWords[setPos * 2] = settingsBuf.getInt(sat + NvRuntimeAbi.FONT_SETTING_OFFSET_TAG);
                settingWords[setPos * 2 + 1] = canonicalFloatBits(settingsBuf.getFloat(sat + NvRuntimeAbi.FONT_SETTING_OFFSET_VALUE));
                setPos++;
            }
            final int fOff = runFeatureOffset(i);
            final int fLen = effectiveSettingLen(fOff, runFeatureCount(i));
            runFields[base + 11] = setPos;
            runFields[base + 12] = fLen;
            for (int k = 0; k < fLen; k++) {
                final int sat = settingsBase + (fOff + k) * SETTING_SIZE;
                settingWords[setPos * 2] = settingsBuf.getInt(sat + NvRuntimeAbi.FONT_SETTING_OFFSET_TAG);
                settingWords[setPos * 2 + 1] = canonicalFloatBits(settingsBuf.getFloat(sat + NvRuntimeAbi.FONT_SETTING_OFFSET_VALUE));
                setPos++;
            }
        }
        return new Snapshot(
                textCopy, n, runFields, famCopy, settingWords,
                textAlign, baseDirection, maxLines, whiteSpace, wordBreak, overflowWrap, layoutHash());
    }

    /** Compares this attached direct-buffer view against an owned {@link Snapshot} with 0 allocations. */
    public boolean layoutEquals(Snapshot s) {
        if (s == null || textLen != s.textBytes.length || runCount != s.runCount
                || textAlign != s.textAlign || baseDirection != s.baseDirection
                || maxLines != s.maxLines || whiteSpace != s.whiteSpace
                || wordBreak != s.wordBreak || overflowWrap != s.overflowWrap) {
            return false;
        }
        for (int i = 0; i < textLen; i++) {
            if (textBuf.get(textBase + i) != s.textBytes[i]) return false;
        }
        for (int i = 0; i < runCount; i++) {
            final int base = i * Snapshot.FIELDS_PER_RUN;
            final int rat = runsBase + i * RUN_SIZE;
            if (runsBuf.getInt(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_OFF) != s.runFields[base]
                    || runsBuf.getInt(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_LEN) != s.runFields[base + 1]
                    || canonicalFloatBits(runsBuf.getFloat(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_SIZE)) != s.runFields[base + 2]) {
                return false;
            }
            final int packed = (runsBuf.getShort(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_WEIGHT) & 0xFFFF)
                    | ((runsBuf.get(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_STYLE) & 0xFF) << 16)
                    | ((runsBuf.get(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT_UNIT) & 0xFF) << 24);
            if (packed != s.runFields[base + 3]
                    || canonicalFloatBits(runsBuf.getFloat(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_LETTER_SPACING)) != s.runFields[base + 4]
                    || canonicalFloatBits(runsBuf.getFloat(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT)) != s.runFields[base + 5]
                    || canonicalFloatBits(finiteOrZero(runsBuf.getFloat(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_BASELINE_SHIFT))) != s.runFields[base + 6]) {
                return false;
            }
            final int ffOff = runsBuf.getInt(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_OFF);
            final int ffLen = runsBuf.getInt(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_LEN);
            final int effFfLen = (ffOff >= 0 && ffLen > 0 && ffOff <= familiesLen && ffLen <= familiesLen - ffOff) ? ffLen : 0;
            if (effFfLen != s.runFields[base + 8]) return false;
            final int snapFamOff = s.runFields[base + 7];
            for (int b = 0; b < effFfLen; b++) {
                if (familiesBuf.get(familiesBase + ffOff + b) != s.familyBytes[snapFamOff + b]) return false;
            }
            if (!settingsEqual(runVariationOffset(i), runVariationCount(i), s.settingWords, s.runFields[base + 9], s.runFields[base + 10])
                    || !settingsEqual(runFeatureOffset(i), runFeatureCount(i), s.settingWords, s.runFields[base + 11], s.runFields[base + 12])) {
                return false;
            }
        }
        return true;
    }

    private int effectiveSettingLen(int off, int len) {
        return (settingsBuf != null && len > 0 && off >= 0 && off <= settingCount && len <= settingCount - off) ? len : 0;
    }

    private boolean settingsEqual(int off, int len, int[] snapWords, int snapOff, int snapLen) {
        final int effLen = effectiveSettingLen(off, len);
        if (effLen != snapLen) return false;
        for (int k = 0; k < effLen; k++) {
            final int sat = settingsBase + (off + k) * SETTING_SIZE;
            if (settingsBuf.getInt(sat + NvRuntimeAbi.FONT_SETTING_OFFSET_TAG) != snapWords[(snapOff + k) * 2]
                    || canonicalFloatBits(settingsBuf.getFloat(sat + NvRuntimeAbi.FONT_SETTING_OFFSET_VALUE))
                            != snapWords[(snapOff + k) * 2 + 1]) {
                return false;
            }
        }
        return true;
    }

    /** Owned compact layout key captured on cache miss; safe to retain past {@link #detach}. */
    public static final class Snapshot {
        static final int FIELDS_PER_RUN = 13;
        static final byte[] EMPTY_BYTES = new byte[0];
        static final int[] EMPTY_INTS = new int[0];

        final byte[] textBytes;
        final int runCount;
        final int[] runFields;
        final byte[] familyBytes;
        final int[] settingWords;
        final int textAlign, baseDirection, maxLines, whiteSpace, wordBreak, overflowWrap;
        final int hash;

        Snapshot(byte[] textBytes, int runCount, int[] runFields, byte[] familyBytes, int[] settingWords,
                 int textAlign, int baseDirection, int maxLines, int whiteSpace, int wordBreak,
                 int overflowWrap, int hash) {
            this.textBytes = textBytes;
            this.runCount = runCount;
            this.runFields = runFields;
            this.familyBytes = familyBytes;
            this.settingWords = settingWords;
            this.textAlign = textAlign;
            this.baseDirection = baseDirection;
            this.maxLines = maxLines;
            this.whiteSpace = whiteSpace;
            this.wordBreak = wordBreak;
            this.overflowWrap = overflowWrap;
            this.hash = hash;
        }

        @Override public int hashCode() { return hash; }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Snapshot)) return false;
            final Snapshot s = (Snapshot) o;
            return hash == s.hash && runCount == s.runCount
                    && textAlign == s.textAlign && baseDirection == s.baseDirection
                    && maxLines == s.maxLines && whiteSpace == s.whiteSpace
                    && wordBreak == s.wordBreak && overflowWrap == s.overflowWrap
                    && Arrays.equals(textBytes, s.textBytes)
                    && Arrays.equals(runFields, s.runFields)
                    && Arrays.equals(familyBytes, s.familyBytes)
                    && Arrays.equals(settingWords, s.settingWords);
        }
    }

    // ---- internal helpers ----------------------------------------------------------------------

    private int runAt(int i, int offset) {
        if (i < 0 || i >= runCount) throw new IndexOutOfBoundsException("run " + i + " of " + runCount);
        return runsBase + i * RUN_SIZE + offset;
    }

    private int settingAt(int i, int offset) {
        if (i < 0 || i >= settingCount) throw new IndexOutOfBoundsException("setting " + i + " of " + settingCount);
        return settingsBase + i * SETTING_SIZE + offset;
    }

    private String decodeSlice(ByteBuffer buf, int bufBase, int bufLen, int off, int len, boolean fromFamilies) {
        if (off < 0 || len < 0 || off > bufLen || len > bufLen - off) return "";
        if (len == 0) return "";
        if (buf.hasArray()) {
            return new String(buf.array(), buf.arrayOffset() + bufBase + off, len, StandardCharsets.UTF_8);
        }
        if (decodeScratch.length < len) decodeScratch = new byte[Math.max(len, decodeScratch.length * 2)];
        final ByteBuffer view;
        if (fromFamilies) {
            if (familiesReadView == null) familiesReadView = buf.duplicate();
            view = familiesReadView;
        } else {
            if (textReadView == null) textReadView = buf.duplicate();
            view = textReadView;
        }
        ((Buffer) view).position(bufBase + off);
        view.get(decodeScratch, 0, len);
        return new String(decodeScratch, 0, len, StandardCharsets.UTF_8);
    }

    private static void copyBytes(ByteBuffer src, int srcOff, byte[] dst, int dstOff, int len) {
        for (int i = 0; i < len; i++) dst[dstOff + i] = src.get(srcOff + i);
    }

    private static int utf16Len(ByteBuffer buf, int base, int len) {
        int units = 0;
        for (int i = 0; i < len; i++) {
            final int b = buf.get(base + i) & 0xFF;
            if ((b & 0xC0) != 0x80) {
                units++;
                if ((b & 0xF8) == 0xF0) units++;
            }
        }
        return units;
    }

    private static float finiteOrZero(float v) {
        return Float.isFinite(v) ? v : 0f;
    }

    private static int canonicalFloatBits(float v) {
        if (Float.isNaN(v)) return 0x7FC00000;
        if (v == 0f) return 0;
        return Float.floatToRawIntBits(v);
    }
}
