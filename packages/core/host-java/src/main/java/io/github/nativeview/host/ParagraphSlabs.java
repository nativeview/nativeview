package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;

/**
 * Validated zero-copy reader over the compiled paragraph slabs of one {@link SceneReader} frame
 * ({@code node_to_paragraph}, {@code paragraphs}, {@code paragraph_runs}, {@code paragraph_text}).
 *
 * <p>{@link #attach} validates every mapping slot, span text/run slice, monotonic UTF-8 run
 * partition, and run font-family slice once at ingress; subsequent reads are O(1) bounds checks
 * with zero per-frame allocations (except decoded strings).
 */
public final class ParagraphSlabs {
    private static final int SPAN_SIZE = NvRuntimeAbi.SIZEOF_PARAGRAPH_SPAN;
    private static final int RUN_SIZE = NvRuntimeAbi.SIZEOF_TEXT_RUN;

    private ByteBuffer nodeToParagraph;
    private int nodeToParagraphBase;
    private int nodeToParagraphLen;
    private ByteBuffer spans;
    private int spansBase;
    private int spanCount;
    private ByteBuffer runs;
    private int runsBase;
    private int runCount;
    private ByteBuffer paraText;
    private int paraTextBase;
    private int paraTextLen;
    private ByteBuffer textSlab;
    private int textSlabBase;
    private int textSlabLen;
    private byte[] scratch = new byte[256];

    ParagraphSlabs() {}

    void attach(
            ByteBuffer n2p,
            int n2pLen,
            ByteBuffer spanBuf,
            int spanN,
            ByteBuffer runBuf,
            int runN,
            ByteBuffer pTextBuf,
            int pTextN,
            ByteBuffer tSlabBuf,
            int tSlabBase,
            int tSlabN,
            boolean skipValidation) {
        final ByteBuffer n2pLe = FrameSlabs.le(n2p);
        final int n2pBase = FrameSlabs.base(n2p);
        final ByteBuffer spanLe = FrameSlabs.le(spanBuf);
        final int spanBase = FrameSlabs.base(spanBuf);
        final ByteBuffer runLe = FrameSlabs.le(runBuf);
        final int runBase = FrameSlabs.base(runBuf);
        final ByteBuffer pTextLe = FrameSlabs.le(pTextBuf);
        final int pTextBase = FrameSlabs.base(pTextBuf);

        if (!skipValidation) {
            if (pTextN > 0 && !Utf8.isValid(pTextLe, pTextBase, pTextN)) {
                throw new SceneException(SceneException.Kind.INVALID_UTF8, "paragraphText");
            }
            for (int i = 0; i < n2pLen; i++) {
                final int slot = n2pLe.getInt(n2pBase + i * 4);
                if (slot != NvRuntimeAbi.PARAGRAPH_NONE && (slot < 0 || slot >= spanN)) {
                    throw new SceneException(SceneException.Kind.INVALID_PARAGRAPH,
                            "nodeToParagraph[" + i + "] = " + Integer.toUnsignedString(slot) + " of " + spanN);
                }
            }
            for (int p = 0; p < spanN; p++) {
                final int at = spanBase + p * SPAN_SIZE;
                final int tOff = spanLe.getInt(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_TEXT_OFF);
                final int tLen = spanLe.getInt(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_TEXT_LEN);
                final int rOff = spanLe.getInt(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_RUN_OFF);
                final int rLen = spanLe.getInt(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_RUN_LEN);
                final int flags = spanLe.get(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_FLAGS) & 0xFF;
                final boolean useStore = (flags & NvRuntimeAbi.PARAGRAPH_FLAG_STORE_TEXT_SLAB) != 0;
                final ByteBuffer slab = useStore ? tSlabBuf : pTextLe;
                final int slabBase = useStore ? tSlabBase : pTextBase;
                final int slabLen = useStore ? tSlabN : pTextN;
                if (tOff < 0 || tLen < 0 || tOff > slabLen || tLen > slabLen - tOff
                        || !isBoundary(slab, slabBase, slabLen, tOff)
                        || !isBoundary(slab, slabBase, slabLen, tOff + tLen)) {
                    throw new SceneException(SceneException.Kind.INVALID_PARAGRAPH,
                            "paragraph " + p + " text [" + tOff + ", +" + tLen + ") of " + slabLen);
                }
                final int fOff = spanLe.getInt(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_FULL_TEXT_OFF);
                final int fLen = spanLe.getInt(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_FULL_TEXT_LEN);
                if (fOff < 0 || fLen < 0 || fOff > slabLen || fLen > slabLen - fOff
                        || !isBoundary(slab, slabBase, slabLen, fOff)
                        || !isBoundary(slab, slabBase, slabLen, fOff + fLen)) {
                    throw new SceneException(SceneException.Kind.INVALID_PARAGRAPH,
                            "paragraph " + p + " full text [" + fOff + ", +" + fLen + ") of " + slabLen);
                }
                if (rOff < 0 || rLen < 0 || rOff > runN || rLen > runN - rOff || (tLen == 0 && rLen > 0)) {
                    throw new SceneException(SceneException.Kind.INVALID_PARAGRAPH,
                            "paragraph " + p + " runs [" + rOff + ", +" + rLen + ") of " + runN);
                }
                int cursor = 0;
                for (int k = 0; k < rLen; k++) {
                    final int rat = runBase + (rOff + k) * RUN_SIZE;
                    final int rtOff = runLe.getInt(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_OFF);
                    final int rtLen = runLe.getInt(rat + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_LEN);
                    if (rtOff != cursor || rtLen < 0 || rtLen > tLen - cursor) {
                        throw new SceneException(SceneException.Kind.INVALID_PARAGRAPH,
                                "paragraph " + p + " run " + k + " non-contiguous [" + rtOff + ", +" + rtLen + ")");
                    }
                    cursor += rtLen;
                    if (!isBoundary(slab, slabBase, slabLen, tOff + cursor)) {
                        throw new SceneException(SceneException.Kind.INVALID_PARAGRAPH,
                                "paragraph " + p + " run " + k + " splits UTF-8 code point");
                    }
                }
                if (cursor != tLen) {
                    throw new SceneException(SceneException.Kind.INVALID_PARAGRAPH,
                            "paragraph " + p + " runs cover " + cursor + " of " + tLen + " bytes");
                }
            }
        }

        nodeToParagraph = n2pLen > 0 ? n2pLe : null;
        nodeToParagraphBase = n2pLen > 0 ? n2pBase : 0;
        nodeToParagraphLen = n2pLen;
        spans = spanLe;
        spansBase = spanBase;
        spanCount = spanN;
        runs = runLe;
        runsBase = runBase;
        runCount = runN;
        paraText = pTextLe;
        paraTextBase = pTextBase;
        paraTextLen = pTextN;
        textSlab = tSlabBuf;
        textSlabBase = tSlabBase;
        textSlabLen = tSlabN;
    }

    void detach() {
        nodeToParagraph = spans = runs = paraText = textSlab = null;
        nodeToParagraphBase = spansBase = runsBase = paraTextBase = textSlabBase = 0;
        nodeToParagraphLen = spanCount = runCount = paraTextLen = textSlabLen = 0;
    }

    public int count() {
        return spanCount;
    }

    public int totalRunCount() {
        return runCount;
    }

    int slotOf(int index, int expectedOwnerNodeId) {
        if (spanCount == 0 || expectedOwnerNodeId == 0 || index <= 0 || index >= nodeToParagraphLen
                || nodeToParagraph == null) {
            return -1;
        }
        final int slot = nodeToParagraph.getInt(nodeToParagraphBase + index * 4);
        if (slot < 0 || slot >= spanCount) return -1;
        return ownerNodeId(slot) == expectedOwnerNodeId ? slot : -1;
    }

    // ---- paragraph spans -----------------------------------------------------------------------

    public int ownerNodeId(int slot) {
        return spans.getInt(spanAt(slot, NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_OWNER_NODE_ID));
    }

    public int textOffset(int slot) {
        return spans.getInt(spanAt(slot, NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_TEXT_OFF));
    }

    public int textLen(int slot) {
        return spans.getInt(spanAt(slot, NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_TEXT_LEN));
    }

    public int runOffset(int slot) {
        return spans.getInt(spanAt(slot, NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_RUN_OFF));
    }

    public int runCount(int slot) {
        return spans.getInt(spanAt(slot, NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_RUN_LEN));
    }

    public int maxLines(int slot) {
        return spans.getInt(spanAt(slot, NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_MAX_LINES));
    }

    public int textAlign(int slot) {
        return spans.get(spanAt(slot, NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_TEXT_ALIGN)) & 0xFF;
    }

    public int whiteSpace(int slot) {
        return spans.get(spanAt(slot, NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_WHITE_SPACE)) & 0xFF;
    }

    public int wordBreak(int slot) {
        return spans.get(spanAt(slot, NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_WORD_BREAK)) & 0xFF;
    }

    public int overflowWrap(int slot) {
        return spans.get(spanAt(slot, NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_OVERFLOW_WRAP)) & 0xFF;
    }

    public int baseDirection(int slot) {
        return spans.get(spanAt(slot, NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_BASE_DIRECTION)) & 0xFF;
    }

    public int flags(int slot) {
        return spans.get(spanAt(slot, NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_FLAGS)) & 0xFF;
    }

    public int fullTextOffset(int slot) {
        return spans.getInt(spanAt(slot, NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_FULL_TEXT_OFF));
    }

    public int fullTextLen(int slot) {
        return spans.getInt(spanAt(slot, NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_FULL_TEXT_LEN));
    }

    /**
     * Painted UTF-8 text of paragraph {@code slot}: the {@code text-overflow} truncated text with
     * its mark while a cut is applied.
     */
    public String text(int slot) {
        return slice(slot, textOffset(slot), textLen(slot));
    }

    /** Logical (never truncated) text of paragraph {@code slot}: what accessibility services read. */
    public String fullText(int slot) {
        return slice(slot, fullTextOffset(slot), fullTextLen(slot));
    }

    /** {@code true} while paragraph {@code slot} paints a {@code text-overflow} cut of its text. */
    public boolean isTruncated(int slot) {
        return textOffset(slot) != fullTextOffset(slot) || textLen(slot) != fullTextLen(slot);
    }

    private String slice(int slot, int off, int len) {
        return (flags(slot) & NvRuntimeAbi.PARAGRAPH_FLAG_STORE_TEXT_SLAB) != 0
                ? decodeSlice(textSlab, textSlabBase, textSlabLen, off, len)
                : decodeSlice(paraText, paraTextBase, paraTextLen, off, len);
    }

    // ---- styled text runs ----------------------------------------------------------------------

    public int runTextOffset(int runIndex) {
        return runs.getInt(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_OFF));
    }

    public int runTextLen(int runIndex) {
        return runs.getInt(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_LEN));
    }

    /** UTF-8 slice of run {@code runIndex} belonging to paragraph {@code slot}. */
    public String runText(int slot, int runIndex) {
        final int rOff = runOffset(slot);
        final int rLen = runCount(slot);
        if (runIndex < rOff || runIndex >= rOff + rLen) {
            throw new IndexOutOfBoundsException("run " + runIndex + " not in paragraph " + slot + " [" + rOff + ", +" + rLen + ")");
        }
        return slice(slot, textOffset(slot) + runTextOffset(runIndex), runTextLen(runIndex));
    }

    public int runNodeId(int runIndex) {
        return runs.getInt(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_NODE_ID));
    }

    public int runColor(int runIndex) {
        return runs.getInt(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_COLOR));
    }

    public int runBackground(int runIndex) {
        return runs.getInt(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_BACKGROUND));
    }

    public float runFontSize(int runIndex) {
        return runs.getFloat(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_SIZE));
    }

    public float runLetterSpacing(int runIndex) {
        return runs.getFloat(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_LETTER_SPACING));
    }

    public float runLineHeight(int runIndex) {
        return runs.getFloat(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT));
    }

    /** {@code nv.res.text} resource id of the run's {@code font_family} ({@code 0} = host default). */
    public int runFontFamily(int runIndex) {
        return runs.getInt(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY));
    }

    public int runFontWeight(int runIndex) {
        return runs.getShort(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_WEIGHT)) & 0xFFFF;
    }

    public int runLineHeightUnit(int runIndex) {
        return runs.get(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT_UNIT)) & 0xFF;
    }

    public int runFontStyle(int runIndex) {
        return runs.get(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_STYLE)) & 0xFF;
    }

    public int runTextDecoration(int runIndex) {
        return runs.get(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_DECORATION)) & 0xFF;
    }

    public int runTextDecorationStyle(int runIndex) {
        return runs.get(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_DECORATION_STYLE)) & 0xFF;
    }

    /** {@code TEXT_DECORATION_SET_*} bits: which values of the decoration lines the run has of its own. */
    public int runDecorationSet(int runIndex) {
        return runs.get(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_DECORATION_SET)) & 0xFF;
    }

    /** Color of the decoration lines: their own, else that of the text. */
    public int runDecorationColor(int runIndex) {
        return (runDecorationSet(runIndex) & NvRuntimeAbi.TEXT_DECORATION_SET_COLOR) != 0
                ? runs.getInt(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_DECORATION_COLOR)) : runColor(runIndex);
    }

    /** Thickness of the decoration lines in logical points ({@code NaN} = the host's own). */
    public float runDecorationThickness(int runIndex) {
        return (runDecorationSet(runIndex) & NvRuntimeAbi.TEXT_DECORATION_SET_THICKNESS) != 0
                ? runs.getFloat(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_DECORATION_THICKNESS)) : Float.NaN;
    }

    /** Distance from the baseline down to the underline in logical points ({@code NaN} = the host's own). */
    public float runUnderlineOffset(int runIndex) {
        return (runDecorationSet(runIndex) & NvRuntimeAbi.TEXT_DECORATION_SET_OFFSET) != 0
                ? runs.getFloat(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_UNDERLINE_OFFSET)) : Float.NaN;
    }

    public int runFlags(int runIndex) {
        return runs.get(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_RUN_FLAGS)) & 0xFF;
    }

    public int runFontVariations(int runIndex) {
        return runs.getInt(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_VARIATIONS));
    }

    /** {@code nv.res.font_features} resource id of the run ({@code 0} = normal). */
    public int runFontFeatures(int runIndex) {
        return runs.getInt(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FEATURES));
    }

    /** Core-resolved superscript / subscript baseline shift in logical points (positive raises). */
    public float runBaselineShift(int runIndex) {
        return runs.getFloat(runAt(runIndex, NvRuntimeAbi.TEXT_RUN_OFFSET_BASELINE_SHIFT));
    }

    static int checkedSlotOffset(String kind, int base, int stride, int index, int count, int offset) {
        if (index < 0 || index >= count) {
            throw new IndexOutOfBoundsException(kind + " " + index + " of " + count);
        }
        return base + index * stride + offset;
    }

    private int spanAt(int slot, int offset) {
        return checkedSlotOffset("paragraph", spansBase, SPAN_SIZE, slot, spanCount, offset);
    }

    private int runAt(int runIndex, int offset) {
        return checkedSlotOffset("run", runsBase, RUN_SIZE, runIndex, runCount, offset);
    }

    private String decodeSlice(ByteBuffer buf, int bufBase, int bufLen, int off, int len) {
        if (off < 0 || len < 0 || off > bufLen || len > bufLen - off) {
            throw new IndexOutOfBoundsException("slice [" + off + ", +" + len + ") of " + bufLen);
        }
        if (len == 0) return "";
        if (buf.hasArray()) {
            return new String(buf.array(), buf.arrayOffset() + bufBase + off, len, StandardCharsets.UTF_8);
        }
        if (scratch.length < len) scratch = new byte[Math.max(len, scratch.length * 2)];
        final int prevPos = ((Buffer) buf).position();
        ((Buffer) buf).position(bufBase + off);
        try {
            buf.get(scratch, 0, len);
        } finally {
            ((Buffer) buf).position(prevPos);
        }
        return new String(scratch, 0, len, StandardCharsets.UTF_8);
    }

    private static boolean isBoundary(ByteBuffer buf, int base, int len, int at) {
        return at == len || (buf.get(base + at) & 0xC0) != 0x80;
    }
}
