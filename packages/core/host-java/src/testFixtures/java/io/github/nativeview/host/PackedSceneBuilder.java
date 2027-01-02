package io.github.nativeview.host;

import static io.github.nativeview.host.generated.NvJniFrame.*;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import java.io.ByteArrayOutputStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Builds a packed {@code NvSceneView} frame ({@link io.github.nativeview.host.generated.NvJniFrame}
 * layout, direct little-endian buffers) without a native runtime: the Java and Kotlin host test
 * suites feed it to {@link SceneReader#attach(long[], ByteBuffer[])} exactly like a JNI-acquired
 * frame. Sparse tables publish the same paged row index the runtime does. A test fixture
 * ({@code src/testFixtures}): never part of the shipped host runtime.
 *
 * <p>Node index {@code i} has {@code NodeId = generation << 24 | i} (generation 1 unless set);
 * index 1 is the root. {@link #header()} / {@link #slabs()} build fresh arrays each call, so a test
 * may corrupt them before attaching.
 */
public final class PackedSceneBuilder {
    private static final int ROW = NvRuntimeAbi.SIZEOF_NODE_ROW;

    /** One styled run passed to {@link #paragraph}. */
    public static final class RunSpec {
        public final String text;
        public final int nodeIndex;
        public final int color;
        public final int background;
        public final float fontSize;
        public final float letterSpacing;
        public final float lineHeight;
        public final String fontFamily;
        public final int fontWeight;
        public final int lineHeightUnit;
        public final int fontStyle;
        public final int textDecoration;
        public final int runFlags;
        public final int fontFamilyRes;
        public final int fontVariations;
        public final int fontFeatures;
        public final float baselineShift;
        private int decorationStyle;
        private int decorationSet;
        private int decorationColor;
        private float decorationThickness;
        private float underlineOffset;

        public RunSpec(
                String text,
                int nodeIndex,
                int color,
                int background,
                float fontSize,
                float letterSpacing,
                float lineHeight,
                String fontFamily,
                int fontWeight,
                int lineHeightUnit,
                int fontStyle,
                int textDecoration,
                int runFlags) {
            this(text, nodeIndex, color, background, fontSize, letterSpacing, lineHeight, fontFamily, fontWeight,
                    lineHeightUnit, fontStyle, textDecoration, runFlags, 0, 0, 0, 0f);
        }

        private RunSpec(
                String text, int nodeIndex, int color, int background, float fontSize, float letterSpacing,
                float lineHeight, String fontFamily, int fontWeight, int lineHeightUnit, int fontStyle,
                int textDecoration, int runFlags, int fontFamilyRes, int fontVariations, int fontFeatures,
                float baselineShift) {
            this.text = text;
            this.nodeIndex = nodeIndex;
            this.color = color;
            this.background = background;
            this.fontSize = fontSize;
            this.letterSpacing = letterSpacing;
            this.lineHeight = lineHeight;
            this.fontFamily = fontFamily == null ? "" : fontFamily;
            this.fontWeight = fontWeight;
            this.lineHeightUnit = lineHeightUnit;
            this.fontStyle = fontStyle;
            this.textDecoration = textDecoration;
            this.runFlags = runFlags;
            this.fontFamilyRes = fontFamilyRes;
            this.fontVariations = fontVariations;
            this.fontFeatures = fontFeatures;
            this.baselineShift = baselineShift;
        }

        public RunSpec withFontFamilyRes(int resId) {
            return new RunSpec(text, nodeIndex, color, background, fontSize, letterSpacing, lineHeight, fontFamily,
                    fontWeight, lineHeightUnit, fontStyle, textDecoration, runFlags, resId, fontVariations, fontFeatures,
                    baselineShift);
        }

        public RunSpec withFontVariations(int resId) {
            return new RunSpec(text, nodeIndex, color, background, fontSize, letterSpacing, lineHeight, fontFamily,
                    fontWeight, lineHeightUnit, fontStyle, textDecoration, runFlags, fontFamilyRes, resId, fontFeatures,
                    baselineShift);
        }

        public RunSpec withFontFeatures(int resId) {
            return new RunSpec(text, nodeIndex, color, background, fontSize, letterSpacing, lineHeight, fontFamily,
                    fontWeight, lineHeightUnit, fontStyle, textDecoration, runFlags, fontFamilyRes, fontVariations, resId,
                    baselineShift);
        }

        public RunSpec withBaselineShift(float shift) {
            return new RunSpec(text, nodeIndex, color, background, fontSize, letterSpacing, lineHeight, fontFamily,
                    fontWeight, lineHeightUnit, fontStyle, textDecoration, runFlags, fontFamilyRes, fontVariations,
                    fontFeatures, shift);
        }

        /**
         * The lines of this run: {@code TextDecoration} bits and a {@code TextDecorationStyle}, with
         * a packed color ({@code null} = the text's), a thickness and an offset in points
         * ({@code NaN} = the host's own). Call it after every other {@code with…}.
         */
        public RunSpec withDecoration(int lines, int style, Integer lineColor, float thickness, float offset) {
            final RunSpec r = new RunSpec(text, nodeIndex, color, background, fontSize, letterSpacing, lineHeight,
                    fontFamily, fontWeight, lineHeightUnit, fontStyle, lines, runFlags, fontFamilyRes, fontVariations,
                    fontFeatures, baselineShift);
            r.decorationStyle = style;
            if (lineColor != null) { r.decorationSet |= NvRuntimeAbi.TEXT_DECORATION_SET_COLOR; r.decorationColor = lineColor; }
            if (!Float.isNaN(thickness)) { r.decorationSet |= NvRuntimeAbi.TEXT_DECORATION_SET_THICKNESS; r.decorationThickness = thickness; }
            if (!Float.isNaN(offset)) { r.decorationSet |= NvRuntimeAbi.TEXT_DECORATION_SET_OFFSET; r.underlineOffset = offset; }
            return r;
        }

        public RunSpec withFlags(int flags) {
            final RunSpec r = new RunSpec(text, nodeIndex, color, background, fontSize, letterSpacing, lineHeight,
                    fontFamily, fontWeight, lineHeightUnit, fontStyle, textDecoration, flags, fontFamilyRes,
                    fontVariations, fontFeatures, baselineShift);
            r.decorationStyle = decorationStyle;
            r.decorationSet = decorationSet;
            r.decorationColor = decorationColor;
            r.decorationThickness = decorationThickness;
            r.underlineOffset = underlineOffset;
            return r;
        }

        public static RunSpec simple(String text, int nodeIndex, int color, float fontSize, int fontWeight) {
            return new RunSpec(text, nodeIndex, color, 0, fontSize, 0f, 0f, "", fontWeight, 0, 0, 0, 0);
        }
    }

    private static final class ParagraphSpec {
        final int ownerIndex;
        final int textOff;
        final int textLen;
        final int runOff;
        final int runLen;
        final int maxLines;
        final int textAlign;
        final int whiteSpace;
        final int wordBreak;
        final int overflowWrap;
        final int baseDirection;
        final int flags;
        int fullTextOff;
        int fullTextLen;

        ParagraphSpec(int ownerIndex, int textOff, int textLen, int runOff, int runLen, int maxLines, int textAlign,
                int whiteSpace, int wordBreak, int overflowWrap, int baseDirection, int flags) {
            this.ownerIndex = ownerIndex;
            this.textOff = textOff;
            this.textLen = textLen;
            this.runOff = runOff;
            this.runLen = runLen;
            this.maxLines = maxLines;
            this.textAlign = textAlign;
            this.whiteSpace = whiteSpace;
            this.wordBreak = wordBreak;
            this.overflowWrap = overflowWrap;
            this.baseDirection = baseDirection;
            this.flags = flags;
            this.fullTextOff = textOff;
            this.fullTextLen = textLen;
        }
    }

    /** A {@link RunSpec} placed in the paragraph text and family slab. */
    private static final class BuiltRun {
        final RunSpec spec;
        final int textOff;
        final int textLen;
        final int ffOff;
        final int ffLen;

        BuiltRun(RunSpec spec, int textOff, int textLen, int ffOff, int ffLen) {
            this.spec = spec;
            this.textOff = textOff;
            this.textLen = textLen;
            this.ffOff = ffOff;
            this.ffLen = ffLen;
        }
    }

    private final int capacity;
    private long frameId;
    private int epoch;
    private final int[] generation;
    private final int[] parent;
    private final int[] primary;
    private final int[] effects;
    private final boolean[] live;
    private final boolean[] inline;
    private final float[] rects;
    private final List<List<Integer>> children = new ArrayList<>();
    private final List<PackedTable> tables = new ArrayList<>();
    private final ByteArrayOutputStream text = new ByteArrayOutputStream();
    private final ByteArrayOutputStream paragraphText = new ByteArrayOutputStream();
    private final List<ParagraphSpec> paragraphs = new ArrayList<>();
    private final List<BuiltRun> paragraphRuns = new ArrayList<>();
    private final int[] nodeToParagraph;
    private static final class BuiltOverlay {
        final int nodeIndex;
        final float x;
        final float y;
        final float width;
        final float height;
        final int flags;
        final int layer;
        final int backdropColor;
        final int anchorIndex;

        BuiltOverlay(int nodeIndex, float x, float y, float width, float height, int flags, int layer, int backdropColor,
                int anchorIndex) {
            this.nodeIndex = nodeIndex;
            this.x = x;
            this.y = y;
            this.width = width;
            this.height = height;
            this.flags = flags;
            this.layer = layer;
            this.backdropColor = backdropColor;
            this.anchorIndex = anchorIndex;
        }
    }

    private final List<BuiltOverlay> overlays = new ArrayList<>();
    /** Closed overlay roots published {@code TOP_LAYER_STATE_HIDDEN}. */
    private final List<Integer> hiddenOverlays = new ArrayList<>();
    private final Map<Integer, Integer> focusable = new HashMap<>();
    private int closeTargetIndex, topmostModalIndex, backHandler, colorScheme, focusTargetIndex, focusMoves;
    private long textSlabEpoch, paragraphEpoch;
    /** The {@code box_kinds} scene fact per node slot ({@code BOX_KIND_BOX} by default). */
    private final byte[] boxKinds;
    /** The {@code layout_direction} scene fact per node slot ({@code LAYOUT_DIR_LTR} by default). */
    private final byte[] layoutDirections;
    private int[] dirty;
    private int[] moved = new int[0];
    private int[] removed = new int[0];
    private int[] dirtyResources = new int[0];
    private final List<float[]> scroll = new ArrayList<>();

    public PackedSceneBuilder(int capacity, long frameId, int sceneEpoch) {
        this.capacity = capacity;
        this.frameId = frameId;
        this.epoch = sceneEpoch;
        generation = new int[capacity];
        parent = new int[capacity];
        primary = new int[capacity];
        effects = new int[capacity];
        live = new boolean[capacity];
        inline = new boolean[capacity];
        nodeToParagraph = new int[capacity];
        rects = new float[capacity * 4];
        boxKinds = new byte[capacity];
        layoutDirections = new byte[capacity];
        java.util.Arrays.fill(generation, 1);
        java.util.Arrays.fill(primary, NvAbi.PRIMARY_SLOT_NONE);
        java.util.Arrays.fill(nodeToParagraph, NvRuntimeAbi.PARAGRAPH_NONE);
        for (int i = 0; i < capacity; i++) children.add(new ArrayList<>());
        if (capacity > 1) live[1] = true;
    }

    /** Re-stamps the frame id and scene epoch of the frames built next. */
    public PackedSceneBuilder frame(long frameId, int sceneEpoch) {
        this.frameId = frameId;
        this.epoch = sceneEpoch;
        return this;
    }

    /** Sets the monotonic text slab and paragraph epochs emitted in the packed header. */
    public PackedSceneBuilder epochs(long textSlabEpoch, long paragraphEpoch) {
        this.textSlabEpoch = textSlabEpoch;
        this.paragraphEpoch = paragraphEpoch;
        return this;
    }

    public int nodeId(int index) {
        return generation[index] << SceneReader.INDEX_BITS | index;
    }

    /** Makes {@code index} a live child of {@code parentIndex} (appended) with rect {@code (x, y, w, h)}. */
    public PackedSceneBuilder node(int index, int parentIndex, float x, float y, float w, float h) {
        live[index] = true;
        parent[index] = parentIndex;
        children.get(parentIndex).add(index);
        return rect(index, x, y, w, h);
    }

    public PackedSceneBuilder rect(int index, float x, float y, float w, float h) {
        rects[index * 4] = x;
        rects[index * 4 + 1] = y;
        rects[index * 4 + 2] = w;
        rects[index * 4 + 3] = h;
        return this;
    }

    public PackedSceneBuilder generation(int index, int gen) {
        generation[index] = gen;
        return this;
    }

    public PackedSceneBuilder primary(int index, int slot) {
        primary[index] = slot;
        return this;
    }

    public PackedSceneBuilder effects(int index, int bits) {
        effects[index] = bits;
        return this;
    }

    /** Marks live slot {@code index} with {@code NODE_ROW_FLAG_INLINE}. */
    public PackedSceneBuilder inline(int index) {
        inline[index] = true;
        return this;
    }

    /** Adds a compiled multi-run paragraph owned by {@code ownerIndex} into {@code paragraphText}. */
    public PackedSceneBuilder paragraph(int ownerIndex, RunSpec... runs) {
        return paragraph(ownerIndex, false, 0, 0, 0, 0, 0, 0, runs);
    }

    /** Adds a compiled paragraph owned by {@code ownerIndex} (single-run store slab or multi-run slab). */
    public PackedSceneBuilder paragraph(int ownerIndex, boolean storeTextSlab, int maxLines, int textAlign,
            int whiteSpace, int wordBreak, int overflowWrap, int baseDirection, RunSpec... runs) {
        final int slot = paragraphs.size();
        final ByteArrayOutputStream target = storeTextSlab ? text : paragraphText;
        final int tOff = target.size();
        final int rOff = paragraphRuns.size();
        int cursor = 0;
        for (RunSpec r : runs) {
            final byte[] bytes = r.text.getBytes(StandardCharsets.UTF_8);
            target.write(bytes, 0, bytes.length);
            int ffOff = 0;
            int ffLen = 0;
            if (!r.fontFamily.isEmpty()) {
                final byte[] ffBytes = r.fontFamily.getBytes(StandardCharsets.UTF_8);
                ffOff = text.size();
                ffLen = ffBytes.length;
                text.write(ffBytes, 0, ffBytes.length);
            }
            paragraphRuns.add(new BuiltRun(r, cursor, bytes.length, ffOff, ffLen));
            cursor += bytes.length;
        }
        final int flags = storeTextSlab ? NvRuntimeAbi.PARAGRAPH_FLAG_STORE_TEXT_SLAB : 0;
        paragraphs.add(new ParagraphSpec(ownerIndex, tOff, cursor, rOff, runs.length, maxLines, textAlign, whiteSpace,
                wordBreak, overflowWrap, baseDirection, flags));
        nodeToParagraph[ownerIndex] = slot;
        return this;
    }

    /**
     * Marks the last added paragraph as a {@code text-overflow} cut of {@code fullText}: its runs
     * are what it paints, {@code fullText} (stored in the same slab) is its logical text.
     */
    public PackedSceneBuilder truncatedFrom(String fullText) {
        final ParagraphSpec sp = paragraphs.get(paragraphs.size() - 1);
        final ByteArrayOutputStream target =
                (sp.flags & NvRuntimeAbi.PARAGRAPH_FLAG_STORE_TEXT_SLAB) != 0 ? text : paragraphText;
        final byte[] bytes = fullText.getBytes(StandardCharsets.UTF_8);
        sp.fullTextOff = target.size();
        sp.fullTextLen = bytes.length;
        target.write(bytes, 0, bytes.length);
        return this;
    }

    /** The table with {@code key} in {@code slot} ({@code words} per row), created on first use. */
    public PackedTable table(Key64 key, int slot, int words, boolean dense) {
        for (PackedTable t : tables) {
            if (t.key.equals(key)) return t;
        }
        final PackedTable t = new PackedTable(key, slot, words, dense, text);
        tables.add(t);
        return t;
    }

    /** Appends raw UTF-8 of {@code value} to the text slab; returns its offset. */
    public int appendText(String value) {
        final int at = text.size();
        final byte[] bytes = value.getBytes(StandardCharsets.UTF_8);
        text.write(bytes, 0, bytes.length);
        return at;
    }

    /** Content-dirty node indexes (default: every live non-root node). */
    public PackedSceneBuilder dirty(int... indexes) {
        dirty = indexes.clone();
        return this;
    }

    public PackedSceneBuilder moved(int... indexes) {
        moved = indexes.clone();
        return this;
    }

    public PackedSceneBuilder removed(int... nodeIds) {
        removed = nodeIds.clone();
        return this;
    }

    public PackedSceneBuilder dirtyResources(int... ids) {
        dirtyResources = ids.clone();
        return this;
    }

    /** Drops every published scroll offset (each frame publishes its full set). */
    public PackedSceneBuilder clearScrolls() {
        scroll.clear();
        return this;
    }

    /** Published visual shift of scroll container {@code nodeId} (call in ascending id order). */
    public PackedSceneBuilder scroll(int nodeId, float x, float y) {
        scroll.add(new float[] {Float.intBitsToFloat(nodeId), x, y});
        return this;
    }

    /** An open top-layer overlay (published {@code HOISTED}) with the default scrim color. */
    public PackedSceneBuilder overlay(int nodeIndex, float x, float y, float width, float height, int flags, int layer) {
        return overlay(nodeIndex, x, y, width, height, flags, layer, DEFAULT_BACKDROP_COLOR);
    }

    public PackedSceneBuilder overlay(
            int nodeIndex, float x, float y, float width, float height, int flags, int layer, int backdropColor) {
        return overlay(nodeIndex, x, y, width, height, flags, layer, backdropColor, 0);
    }

    /** An open overlay anchored to node {@code anchorIndex} ({@code 0}: unanchored). */
    public PackedSceneBuilder overlay(int nodeIndex, float x, float y, float width, float height, int flags, int layer,
            int backdropColor, int anchorIndex) {
        overlays.add(new BuiltOverlay(nodeIndex, x, y, width, height, flags, layer, backdropColor, anchorIndex));
        return this;
    }

    /**
     * A closed overlay root: published {@code TOP_LAYER_STATE_HIDDEN} and, like every closed
     * overlay the runtime publishes, box kind {@code NONE}.
     */
    public PackedSceneBuilder hiddenOverlay(int nodeIndex) {
        hiddenOverlays.add(nodeIndex);
        return boxKind(nodeIndex, NvRuntimeAbi.BOX_KIND_NONE);
    }

    /** The {@code close_target} scene fact: node {@code nodeIndex} ({@code 0}: none). */
    public PackedSceneBuilder closeTarget(int nodeIndex) {
        closeTargetIndex = nodeIndex;
        return this;
    }

    /** The {@code box_kinds} scene fact of node {@code nodeIndex}: {@code NvRuntimeAbi.BOX_KIND_*}. */
    public PackedSceneBuilder boxKind(int nodeIndex, int kind) {
        boxKinds[nodeIndex] = (byte) kind;
        return this;
    }

    /** Node {@code nodeIndex} can hold focus, and its style does not say how that looks. */
    public PackedSceneBuilder focusable(int nodeIndex) {
        return focusable(nodeIndex, NvRuntimeAbi.FOCUSABLE_HOST_MARK);
    }

    /** The {@code focusable} scene fact of node {@code nodeIndex}: {@code NvRuntimeAbi.FOCUSABLE_*}. */
    public PackedSceneBuilder focusable(int nodeIndex, int kind) {
        focusable.put(nodeIndex, kind);
        return this;
    }

    /** The {@code layout_direction} scene fact of node {@code nodeIndex}: {@code NvRuntimeAbi.LAYOUT_DIR_*}. */
    public PackedSceneBuilder layoutDirection(int nodeIndex, int dir) {
        layoutDirections[nodeIndex] = (byte) dir;
        return this;
    }

    /** The {@code topmost_modal} scene fact: node {@code nodeIndex} ({@code 0}: none). */
    public PackedSceneBuilder topmostModal(int nodeIndex) {
        topmostModalIndex = nodeIndex;
        return this;
    }

    /** The {@code back_handler} scene fact (`1` when runtime has a Back/KeyDown handler, else `0`). */
    public PackedSceneBuilder backHandler(boolean enabled) {
        backHandler = enabled ? 1 : 0;
        return this;
    }

    /** The {@code color_scheme} scene fact ({@code NvRuntimeAbi.COLOR_SCHEME_*}; {@code NONE} by default). */
    public PackedSceneBuilder colorScheme(int scheme) {
        colorScheme = scheme;
        return this;
    }

    /** The {@code focus_target} / {@code focus_moves} scene facts: the engine gave node {@code nodeIndex} the focus. */
    public PackedSceneBuilder focusMove(int nodeIndex, int moves) {
        focusTargetIndex = nodeIndex;
        focusMoves = moves;
        return this;
    }

    /** The runtime's default overlay scrim, rgba(15, 23, 42, 140). */
    public static final int DEFAULT_BACKDROP_COLOR = 15 | 23 << 8 | 42 << 16 | 140 << 24;

    public long[] header() {
        final long[] h = new long[HEADER_LEN];
        h[H_SCHEMA] = SceneReader.SCHEMA.value();
        h[H_FRAME_ID] = frameId;
        h[H_NODE_CAPACITY] = capacity;
        h[H_DIRTY_COUNT] = dirtyIndexes().length;
        h[H_MOVED_COUNT] = moved.length;
        h[H_REMOVED_COUNT] = removed.length;
        h[H_TEXT_LEN] = text.size();
        h[H_CHILDREN_LEN] = childSlab().length;
        h[H_TABLE_COUNT] = tables.size();
        h[H_SCROLL_COUNT] = scroll.size();
        h[H_SCENE_EPOCH] = epoch;
        h[H_DIRTY_RESOURCE_COUNT] = dirtyResources.length;
        h[H_PARAGRAPH_COUNT] = paragraphs.size();
        h[H_PARAGRAPH_RUN_COUNT] = paragraphRuns.size();
        h[H_PARAGRAPH_TEXT_LEN] = paragraphText.size();
        h[H_OVERLAY_COUNT] = overlays.size();
        h[H_TEXT_SLAB_EPOCH] = textSlabEpoch;
        h[H_PARAGRAPH_EPOCH] = paragraphEpoch;
        h[H_PARAM_OVERRIDE_COUNT] = 0;
        for (int t = 0; t < tables.size(); t++) tables.get(t).writeHeader(h, H_TABLES + t * TABLE_HEADER_STRIDE, capacity);
        return h;
    }

    public ByteBuffer[] slabs() {
        final ByteBuffer[] s = new ByteBuffer[SLABS_LEN];
        final ByteBuffer rows = buf(capacity * ROW);
        final int[] childSlab = childSlab();
        int childOff = 0;
        for (int i = 1; i < capacity; i++) {
            if (!live[i]) continue;
            final int at = i * ROW;
            for (PackedTable t : tables) {
                if (t.rows.containsKey(i)) {
                    final int w = at + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET + (t.slot >>> 5) * 4;
                    rows.putInt(w, rows.getInt(w) | 1 << (t.slot & 31));
                }
            }
            rows.putInt(at + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, i == 1 || parent[i] == 0 ? 0 : nodeId(parent[i]));
            rows.putInt(at + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF, childOff);
            rows.putInt(at + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_LEN, children.get(i).size());
            childOff += children.get(i).size();
            rows.put(at + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, (byte) generation[i]);
            rows.put(at + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, (byte) primary[i]);
            rows.put(at + NvRuntimeAbi.NODE_ROW_OFFSET_EFFECTS, (byte) effects[i]);
            int rowFlags = NvRuntimeAbi.NODE_ROW_FLAG_LIVE;
            if (inline[i]) rowFlags |= NvRuntimeAbi.NODE_ROW_FLAG_INLINE;
            rows.put(at + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, (byte) rowFlags);
        }
        final ByteBuffer rectBuf = buf(capacity * NvRuntimeAbi.SIZEOF_LAYOUT_RECT);
        for (int k = 0; k < rects.length; k++) rectBuf.putFloat(k * 4, rects[k]);
        final byte[] textBytes = text.toByteArray();
        final ByteBuffer textBuf = buf(textBytes.length);
        for (int k = 0; k < textBytes.length; k++) textBuf.put(k, textBytes[k]);
        final ByteBuffer scrollBuf = buf(scroll.size() * NvRuntimeAbi.SIZEOF_SCROLL_OFFSET);
        for (int k = 0; k < scroll.size(); k++) {
            final float[] e = scroll.get(k);
            final int at = k * NvRuntimeAbi.SIZEOF_SCROLL_OFFSET;
            scrollBuf.putInt(at + NvRuntimeAbi.SCROLL_OFFSET_OFFSET_NODE_ID, Float.floatToRawIntBits(e[0]));
            scrollBuf.putFloat(at + NvRuntimeAbi.SCROLL_OFFSET_OFFSET_X, e[1]);
            scrollBuf.putFloat(at + NvRuntimeAbi.SCROLL_OFFSET_OFFSET_Y, e[2]);
        }
        s[S_ROWS] = rows;
        s[S_RECTS] = rectBuf;
        s[S_TEXT] = textBuf;
        s[S_CHILDREN] = ints(childSlab);
        s[S_DIRTY] = ints(dirtyIndexes());
        s[S_MOVED] = ints(moved);
        s[S_REMOVED] = ints(removed);
        s[S_DIRTY_RESOURCES] = ints(dirtyResources);
        s[S_SCROLL_OFFSETS] = scrollBuf;
        s[S_NODE_TO_PARAGRAPH] = paragraphs.isEmpty() ? null : ints(nodeToParagraph);
        final ByteBuffer paraBuf = buf(paragraphs.size() * NvRuntimeAbi.SIZEOF_PARAGRAPH_SPAN);
        for (int p = 0; p < paragraphs.size(); p++) {
            final ParagraphSpec sp = paragraphs.get(p);
            final int at = p * NvRuntimeAbi.SIZEOF_PARAGRAPH_SPAN;
            paraBuf.putInt(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_OWNER_NODE_ID, nodeId(sp.ownerIndex));
            paraBuf.putInt(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_TEXT_OFF, sp.textOff);
            paraBuf.putInt(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_TEXT_LEN, sp.textLen);
            paraBuf.putInt(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_RUN_OFF, sp.runOff);
            paraBuf.putInt(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_RUN_LEN, sp.runLen);
            paraBuf.putInt(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_MAX_LINES, sp.maxLines);
            paraBuf.put(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_TEXT_ALIGN, (byte) sp.textAlign);
            paraBuf.put(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_WHITE_SPACE, (byte) sp.whiteSpace);
            paraBuf.put(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_WORD_BREAK, (byte) sp.wordBreak);
            paraBuf.put(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_OVERFLOW_WRAP, (byte) sp.overflowWrap);
            paraBuf.put(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_BASE_DIRECTION, (byte) sp.baseDirection);
            paraBuf.put(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_FLAGS, (byte) sp.flags);
            paraBuf.putInt(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_FULL_TEXT_OFF, sp.fullTextOff);
            paraBuf.putInt(at + NvRuntimeAbi.PARAGRAPH_SPAN_OFFSET_FULL_TEXT_LEN, sp.fullTextLen);
        }
        final ByteBuffer runsBuf = buf(paragraphRuns.size() * NvRuntimeAbi.SIZEOF_TEXT_RUN);
        for (int k = 0; k < paragraphRuns.size(); k++) {
            final BuiltRun r = paragraphRuns.get(k);
            final int at = k * NvRuntimeAbi.SIZEOF_TEXT_RUN;
            final RunSpec spec = r.spec;
            runsBuf.putInt(at + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_OFF, r.textOff);
            runsBuf.putInt(at + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_LEN, r.textLen);
            runsBuf.putInt(at + NvRuntimeAbi.TEXT_RUN_OFFSET_NODE_ID, spec.nodeIndex > 0 ? nodeId(spec.nodeIndex) : 0);
            runsBuf.putInt(at + NvRuntimeAbi.TEXT_RUN_OFFSET_COLOR, spec.color);
            runsBuf.putInt(at + NvRuntimeAbi.TEXT_RUN_OFFSET_BACKGROUND, spec.background);
            runsBuf.putFloat(at + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_SIZE, spec.fontSize);
            runsBuf.putFloat(at + NvRuntimeAbi.TEXT_RUN_OFFSET_LETTER_SPACING, spec.letterSpacing);
            runsBuf.putFloat(at + NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT, spec.lineHeight);
            runsBuf.putInt(at + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_OFF, r.ffOff);
            runsBuf.putInt(at + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_LEN, r.ffLen);
            runsBuf.putShort(at + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_WEIGHT, (short) spec.fontWeight);
            runsBuf.put(at + NvRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT_UNIT, (byte) spec.lineHeightUnit);
            runsBuf.put(at + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_STYLE, (byte) spec.fontStyle);
            runsBuf.put(at + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_DECORATION, (byte) spec.textDecoration);
            runsBuf.put(at + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_DECORATION_STYLE, (byte) spec.decorationStyle);
            runsBuf.put(at + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_DECORATION_SET, (byte) spec.decorationSet);
            runsBuf.putInt(at + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_DECORATION_COLOR, spec.decorationColor);
            runsBuf.putFloat(at + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_DECORATION_THICKNESS, spec.decorationThickness);
            runsBuf.putFloat(at + NvRuntimeAbi.TEXT_RUN_OFFSET_TEXT_UNDERLINE_OFFSET, spec.underlineOffset);
            runsBuf.put(at + NvRuntimeAbi.TEXT_RUN_OFFSET_RUN_FLAGS, (byte) spec.runFlags);
            runsBuf.putInt(at + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_VARIATIONS, spec.fontVariations);
            runsBuf.putInt(at + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FEATURES, spec.fontFeatures);
            runsBuf.putFloat(at + NvRuntimeAbi.TEXT_RUN_OFFSET_BASELINE_SHIFT, spec.baselineShift);
            runsBuf.putInt(at + NvRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY, spec.fontFamilyRes);
        }
        final byte[] pTextBytes = paragraphText.toByteArray();
        final ByteBuffer pTextBuf = buf(pTextBytes.length);
        for (int k = 0; k < pTextBytes.length; k++) pTextBuf.put(k, pTextBytes[k]);
        s[S_PARAGRAPHS] = paraBuf;
        s[S_PARAGRAPH_RUNS] = runsBuf;
        s[S_PARAGRAPH_TEXT] = pTextBuf;
        final ByteBuffer ovBuf = buf(overlays.size() * NvRuntimeAbi.SIZEOF_OVERLAY_ITEM);
        for (int k = 0; k < overlays.size(); k++) {
            final BuiltOverlay o = overlays.get(k);
            final int at = k * NvRuntimeAbi.SIZEOF_OVERLAY_ITEM;
            ovBuf.putInt(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID, nodeId(o.nodeIndex));
            ovBuf.putFloat(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_X, o.x);
            ovBuf.putFloat(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_Y, o.y);
            ovBuf.putFloat(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_WIDTH, o.width);
            ovBuf.putFloat(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_HEIGHT, o.height);
            ovBuf.putShort(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_FLAGS, (short) o.flags);
            ovBuf.put(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_LAYER, (byte) o.layer);
            ovBuf.put(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_PLACEMENT, (byte) 0);
            ovBuf.putInt(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_BACKDROP_COLOR, o.backdropColor);
            ovBuf.putInt(at + NvRuntimeAbi.OVERLAY_ITEM_OFFSET_ANCHOR_NODE_ID, o.anchorIndex == 0 ? 0 : nodeId(o.anchorIndex));
        }
        s[S_OVERLAYS] = ovBuf;
        s[S_PARAM_OVERRIDES] = buf(0);
        final ByteBuffer tlBuf = buf(capacity);
        for (int idx : hiddenOverlays) tlBuf.put(idx, (byte) NvRuntimeAbi.TOP_LAYER_STATE_HIDDEN);
        for (BuiltOverlay o : overlays) tlBuf.put(o.nodeIndex, (byte) NvRuntimeAbi.TOP_LAYER_STATE_HOISTED);
        s[S_FACT_TOP_LAYER_STATES] = tlBuf;
        final ByteBuffer focusBuf = buf(capacity);
        focusable.forEach((idx, kind) -> focusBuf.put(idx, kind.byteValue()));
        s[S_FACT_FOCUSABLE] = focusBuf;
        s[S_FACT_CLOSE_TARGET] = buf(4).putInt(0, closeTargetIndex == 0 ? 0 : nodeId(closeTargetIndex));
        s[S_FACT_TOPMOST_MODAL] = buf(4).putInt(0, topmostModalIndex == 0 ? 0 : nodeId(topmostModalIndex));
        final ByteBuffer bkBuf = buf(capacity);
        for (int i = 0; i < capacity; i++) bkBuf.put(i, boxKinds[i]);
        s[S_FACT_BOX_KINDS] = bkBuf;
        final ByteBuffer dirBuf = buf(capacity);
        for (int i = 0; i < capacity; i++) dirBuf.put(i, layoutDirections[i]);
        s[S_FACT_LAYOUT_DIRECTION] = dirBuf;
        s[S_FACT_BACK_HANDLER] = buf(4).putInt(0, backHandler);
        s[S_FACT_COLOR_SCHEME] = buf(4).putInt(0, colorScheme);
        s[S_FACT_FOCUS_TARGET] = buf(4).putInt(0, focusTargetIndex == 0 ? 0 : nodeId(focusTargetIndex));
        s[S_FACT_FOCUS_MOVES] = buf(4).putInt(0, focusMoves);
        for (int t = 0; t < tables.size(); t++) {
            tables.get(t).writeSlabs(s, S_TABLES + t * TABLE_SLAB_STRIDE, capacity, this::nodeId);
        }
        return s;
    }

    /** Attaches {@code reader} to a freshly built frame. */
    public SceneReader attach(SceneReader reader) {
        return reader.attach(header(), slabs());
    }

    private int[] dirtyIndexes() {
        if (dirty != null) return dirty;
        final List<Integer> all = new ArrayList<>();
        for (int i = 2; i < capacity; i++) {
            if (live[i]) all.add(i);
        }
        return all.stream().mapToInt(Integer::intValue).toArray();
    }

    private int[] childSlab() {
        final List<Integer> out = new ArrayList<>();
        for (int i = 1; i < capacity; i++) {
            if (!live[i]) continue;
            for (int c : children.get(i)) out.add(nodeId(c));
        }
        return out.stream().mapToInt(Integer::intValue).toArray();
    }

    static ByteBuffer buf(int n) {
        return ByteBuffer.allocateDirect(n).order(ByteOrder.LITTLE_ENDIAN);
    }

    static ByteBuffer ints(int[] v) {
        final ByteBuffer b = buf(v.length * 4);
        for (int i = 0; i < v.length; i++) b.putInt(i * 4, v[i]);
        return b;
    }
}
