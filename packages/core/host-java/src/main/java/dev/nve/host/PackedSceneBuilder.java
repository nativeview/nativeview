package dev.nve.host;

import static dev.nve.host.generated.NveJniFrame.*;

import dev.nve.host.generated.NveAbi;
import dev.nve.host.generated.NveRuntimeAbi;
import java.io.ByteArrayOutputStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Builds a packed {@code NveSceneView} frame ({@link dev.nve.host.generated.NveJniFrame}
 * layout, direct little-endian buffers) without a native runtime: JVM tests, previews, and
 * renderer suites feed it to {@link SceneReader#attach(long[], ByteBuffer[])} exactly like
 * a JNI-acquired frame. Sparse tables publish the same paged row index the runtime does.
 *
 * <p>Node index {@code i} has {@code NodeId = generation << 24 | i} (generation 1 unless set);
 * index 1 is the root. {@link #header()} / {@link #slabs()} build fresh arrays each call, so a test
 * may corrupt them before attaching.
 */
public final class PackedSceneBuilder {
    private static final int ROW = NveRuntimeAbi.SIZEOF_NODE_ROW;
    private static final int PAGE_BITS = NveAbi.ROW_INDEX_PAGE_BITS;
    private static final int PAGE_LEN = NveAbi.ROW_INDEX_PAGE_LEN;

    /** One published word table under construction. */
    public final class Table {
        final Key64 key;
        final int slot;
        final int words;
        final boolean dense;
        final Map<Integer, int[]> rows = new LinkedHashMap<>();
        int[] dirtyRows = new int[0];

        Table(Key64 key, int slot, int words, boolean dense) {
            this.key = key;
            this.slot = slot;
            this.words = words;
            this.dense = dense;
        }

        /** Row words of node {@code index} (created zeroed; sets the node's table bit). */
        public int[] row(int index) {
            return rows.computeIfAbsent(index, i -> new int[words]);
        }

        /** Writes {@code value} into field {@code f} of node {@code index} (applies {@link OptEncoding} and explicit bit). */
        public Table set(int index, FieldSpec f, int value) {
            final int[] row = row(index);
            final int mask = f.bits >= 32 ? -1 : (1 << f.bits) - 1;
            switch (f.optEncoding) {
                case REQUIRED:
                case ZERO_NICHE:
                    row[f.word] = (row[f.word] & ~(mask << f.shift)) | ((value & mask) << f.shift);
                    break;
                case BIT0_PRESENT:
                    row[f.word] = (row[f.word] & ~(mask << f.shift)) | ((((value << 1) | 1) & mask) << f.shift);
                    break;
                case PLUS_ONE:
                    row[f.word] = (row[f.word] & ~(mask << f.shift)) | (((value + 1) & mask) << f.shift);
                    break;
                case TAG_XOR:
                    row[f.word] = (row[f.word] & ~(mask << f.shift)) | (((value ^ f.tagNicheMask()) & mask) << f.shift);
                    break;
                case WIDE_BIT:
                    row[f.word] |= 1 << f.shift;
                    row[f.valWord] = value;
                    break;
                default:
                    throw new AssertionError(f.optEncoding);
            }
            if (f.hasExplicitBit()) row[0] |= f.explicitMask();
            return this;
        }

        /** Sets optional field {@code f} of node {@code index} to {@code None} (and marks explicit bit if inherited). */
        public Table setNone(int index, FieldSpec f) {
            final int[] row = row(index);
            final int mask = f.bits >= 32 ? -1 : (1 << f.bits) - 1;
            row[f.word] &= ~(mask << f.shift);
            if (f.optEncoding == OptEncoding.WIDE_BIT) row[f.valWord] = 0;
            if (f.hasExplicitBit()) row[0] |= f.explicitMask();
            return this;
        }

        public Table set(int index, FieldSpec f, float value) {
            return set(index, f, Float.floatToRawIntBits(value));
        }

        public Table set(int index, FieldSpec f, boolean value) {
            return set(index, f, value ? 1 : 0);
        }

        /** Writes a 64-bit field ({@code U64}, {@code I64}, {@code F64}) of node {@code index}. */
        public Table set(int index, FieldSpec f, long value) {
            if (f.kind != FieldKind.U64 && f.kind != FieldKind.I64 && f.kind != FieldKind.F64) {
                throw new IllegalArgumentException(f.kind + " is not 64-bit");
            }
            final int[] row = row(index);
            row[f.word] = (int) value;
            row[f.word + 1] = (int) (value >>> 32);
            if (f.hasExplicitBit()) row[0] |= f.explicitMask();
            return this;
        }

        public Table set(int index, FieldSpec f, double value) {
            return set(index, f, Double.doubleToRawLongBits(value));
        }

        /** Appends {@code value} to the text slab and points {@code STR} field {@code f} at it. */
        public Table set(int index, FieldSpec f, String value) {
            if (f.kind != FieldKind.STR) throw new IllegalArgumentException(f.kind + " is not STR");
            final byte[] bytes = value.getBytes(StandardCharsets.UTF_8);
            final int[] row = row(index);
            row[f.word] = text.size();
            row[f.word + 1] = bytes.length;
            if (f.hasExplicitBit()) row[0] |= f.explicitMask();
            text.write(bytes, 0, bytes.length);
            return this;
        }

        /** Sets the {@code EventSet} listener bitmask at {@code eventsWord} for node {@code index}. */
        public Table setEvents(int index, int eventsWord, int eventMask) {
            row(index)[eventsWord] = eventMask;
            return this;
        }

        /** Published {@code dirty_rows} (row indices) of this frame. */
        public Table dirtyRows(int... rows) {
            dirtyRows = rows.clone();
            return this;
        }
    }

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
        public final int verticalAlign;
        public final int runFlags;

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
                int verticalAlign,
                int runFlags) {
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
            this.verticalAlign = verticalAlign;
            this.runFlags = runFlags;
        }

        public static RunSpec simple(String text, int nodeIndex, int color, float fontSize, int fontWeight) {
            return new RunSpec(text, nodeIndex, color, 0, fontSize, 0f, 0f, "", fontWeight, 0, 0, 0, 0, 0);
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
        }
    }

    private static final class BuiltRun {
        final int textOff;
        final int textLen;
        final int nodeIndex;
        final int color;
        final int background;
        final float fontSize;
        final float letterSpacing;
        final float lineHeight;
        final int ffOff;
        final int ffLen;
        final int fontWeight;
        final int lineHeightUnit;
        final int fontStyle;
        final int textDecoration;
        final int verticalAlign;
        final int runFlags;

        BuiltRun(int textOff, int textLen, int nodeIndex, int color, int background, float fontSize,
                float letterSpacing, float lineHeight, int ffOff, int ffLen, int fontWeight, int lineHeightUnit,
                int fontStyle, int textDecoration, int verticalAlign, int runFlags) {
            this.textOff = textOff;
            this.textLen = textLen;
            this.nodeIndex = nodeIndex;
            this.color = color;
            this.background = background;
            this.fontSize = fontSize;
            this.letterSpacing = letterSpacing;
            this.lineHeight = lineHeight;
            this.ffOff = ffOff;
            this.ffLen = ffLen;
            this.fontWeight = fontWeight;
            this.lineHeightUnit = lineHeightUnit;
            this.fontStyle = fontStyle;
            this.textDecoration = textDecoration;
            this.verticalAlign = verticalAlign;
            this.runFlags = runFlags;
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
    private final List<Table> tables = new ArrayList<>();
    private final ByteArrayOutputStream text = new ByteArrayOutputStream();
    private final ByteArrayOutputStream paragraphText = new ByteArrayOutputStream();
    private static final class BuiltCommand {
        final Key64 tableKey;
        final int nodeId;
        final int op;
        final int payloadOff;
        final int payloadLen;

        BuiltCommand(Key64 tableKey, int nodeId, int op, int payloadOff, int payloadLen) {
            this.tableKey = tableKey;
            this.nodeId = nodeId;
            this.op = op;
            this.payloadOff = payloadOff;
            this.payloadLen = payloadLen;
        }
    }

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

    private final List<BuiltCommand> commands = new ArrayList<>();
    private final ByteArrayOutputStream commandBytes = new ByteArrayOutputStream();
    private final List<BuiltOverlay> overlays = new ArrayList<>();
    /** Closed overlay roots published {@code TOP_LAYER_STATE_HIDDEN}. */
    private final List<Integer> hiddenOverlays = new ArrayList<>();
    private int closeTargetIndex;
    private int topmostModalIndex;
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
        java.util.Arrays.fill(generation, 1);
        java.util.Arrays.fill(primary, NveAbi.PRIMARY_SLOT_NONE);
        java.util.Arrays.fill(nodeToParagraph, NveRuntimeAbi.PARAGRAPH_NONE);
        for (int i = 0; i < capacity; i++) children.add(new ArrayList<>());
        if (capacity > 1) live[1] = true;
    }

    /** Re-stamps the frame id and scene epoch of the frames built next. */
    public PackedSceneBuilder frame(long frameId, int sceneEpoch) {
        this.frameId = frameId;
        this.epoch = sceneEpoch;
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
            paragraphRuns.add(new BuiltRun(cursor, bytes.length, r.nodeIndex, r.color, r.background, r.fontSize,
                    r.letterSpacing, r.lineHeight, ffOff, ffLen, r.fontWeight, r.lineHeightUnit, r.fontStyle,
                    r.textDecoration, r.verticalAlign, r.runFlags));
            cursor += bytes.length;
        }
        final int flags = storeTextSlab ? NveRuntimeAbi.PARAGRAPH_FLAG_STORE_TEXT_SLAB : 0;
        paragraphs.add(new ParagraphSpec(ownerIndex, tOff, cursor, rOff, runs.length, maxLines, textAlign, whiteSpace,
                wordBreak, overflowWrap, baseDirection, flags));
        nodeToParagraph[ownerIndex] = slot;
        return this;
    }

    /** The table with {@code key} in {@code slot} ({@code words} per row), created on first use. */
    public Table table(Key64 key, int slot, int words, boolean dense) {
        for (Table t : tables) {
            if (t.key.equals(key)) return t;
        }
        final Table t = new Table(key, slot, words, dense);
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

    /** Appends an imperative per-frame table command (`NveTableCommand`). */
    public PackedSceneBuilder command(Key64 tableKey, int nodeId, int op, byte[] payload) {
        final int off = commandBytes.size();
        final int len = payload == null ? 0 : payload.length;
        if (len > 0) commandBytes.write(payload, 0, len);
        commands.add(new BuiltCommand(tableKey, nodeId, op, off, len));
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

    /** A closed overlay root (published {@code TOP_LAYER_STATE_HIDDEN}). */
    public PackedSceneBuilder hiddenOverlay(int nodeIndex) {
        hiddenOverlays.add(nodeIndex);
        return this;
    }

    /** The {@code close_target} scene fact: node {@code nodeIndex} ({@code 0}: none). */
    public PackedSceneBuilder closeTarget(int nodeIndex) {
        closeTargetIndex = nodeIndex;
        return this;
    }

    /** The {@code topmost_modal} scene fact: node {@code nodeIndex} ({@code 0}: none). */
    public PackedSceneBuilder topmostModal(int nodeIndex) {
        topmostModalIndex = nodeIndex;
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
        h[H_COMMAND_COUNT] = commands.size();
        h[H_COMMAND_BYTES_LEN] = commandBytes.size();
        h[H_OVERLAY_COUNT] = overlays.size();
        for (int t = 0; t < tables.size(); t++) {
            final Table tb = tables.get(t);
            final int at = H_TABLES + t * TABLE_HEADER_STRIDE;
            h[at + TH_KEY] = tb.key.value();
            h[at + TH_SLOT] = tb.slot;
            h[at + TH_WORDS] = tb.words;
            h[at + TH_ROW_COUNT] = tb.dense ? capacity : tb.rows.size();
            h[at + TH_DIRTY_COUNT] = tb.dirtyRows.length;
            if (!tb.dense) {
                final int[][] index = rowIndex(tb);
                h[at + TH_ROW_INDEX_DIR_LEN] = index[0].length;
                h[at + TH_ROW_INDEX_PAGE_COUNT] = index[1].length / PAGE_LEN;
            }
        }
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
            for (Table t : tables) {
                if (t.rows.containsKey(i)) {
                    final int w = at + NveRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET + (t.slot >>> 5) * 4;
                    rows.putInt(w, rows.getInt(w) | 1 << (t.slot & 31));
                }
            }
            rows.putInt(at + NveRuntimeAbi.NODE_ROW_OFFSET_PARENT, i == 1 || parent[i] == 0 ? 0 : nodeId(parent[i]));
            rows.putInt(at + NveRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF, childOff);
            rows.putInt(at + NveRuntimeAbi.NODE_ROW_OFFSET_CHILD_LEN, children.get(i).size());
            childOff += children.get(i).size();
            rows.put(at + NveRuntimeAbi.NODE_ROW_OFFSET_GENERATION, (byte) generation[i]);
            rows.put(at + NveRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, (byte) primary[i]);
            rows.put(at + NveRuntimeAbi.NODE_ROW_OFFSET_EFFECTS, (byte) effects[i]);
            int rowFlags = NveRuntimeAbi.NODE_ROW_FLAG_LIVE;
            if (inline[i]) rowFlags |= NveRuntimeAbi.NODE_ROW_FLAG_INLINE;
            rows.put(at + NveRuntimeAbi.NODE_ROW_OFFSET_FLAGS, (byte) rowFlags);
        }
        final ByteBuffer rectBuf = buf(capacity * NveRuntimeAbi.SIZEOF_LAYOUT_RECT);
        for (int k = 0; k < rects.length; k++) rectBuf.putFloat(k * 4, rects[k]);
        final byte[] textBytes = text.toByteArray();
        final ByteBuffer textBuf = buf(textBytes.length);
        for (int k = 0; k < textBytes.length; k++) textBuf.put(k, textBytes[k]);
        final ByteBuffer scrollBuf = buf(scroll.size() * NveRuntimeAbi.SIZEOF_SCROLL_OFFSET);
        for (int k = 0; k < scroll.size(); k++) {
            final float[] e = scroll.get(k);
            final int at = k * NveRuntimeAbi.SIZEOF_SCROLL_OFFSET;
            scrollBuf.putInt(at + NveRuntimeAbi.SCROLL_OFFSET_OFFSET_NODE_ID, Float.floatToRawIntBits(e[0]));
            scrollBuf.putFloat(at + NveRuntimeAbi.SCROLL_OFFSET_OFFSET_X, e[1]);
            scrollBuf.putFloat(at + NveRuntimeAbi.SCROLL_OFFSET_OFFSET_Y, e[2]);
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
        final ByteBuffer paraBuf = buf(paragraphs.size() * NveRuntimeAbi.SIZEOF_PARAGRAPH_SPAN);
        for (int p = 0; p < paragraphs.size(); p++) {
            final ParagraphSpec sp = paragraphs.get(p);
            final int at = p * NveRuntimeAbi.SIZEOF_PARAGRAPH_SPAN;
            paraBuf.putInt(at + NveRuntimeAbi.PARAGRAPH_SPAN_OFFSET_OWNER_NODE_ID, nodeId(sp.ownerIndex));
            paraBuf.putInt(at + NveRuntimeAbi.PARAGRAPH_SPAN_OFFSET_TEXT_OFF, sp.textOff);
            paraBuf.putInt(at + NveRuntimeAbi.PARAGRAPH_SPAN_OFFSET_TEXT_LEN, sp.textLen);
            paraBuf.putInt(at + NveRuntimeAbi.PARAGRAPH_SPAN_OFFSET_RUN_OFF, sp.runOff);
            paraBuf.putInt(at + NveRuntimeAbi.PARAGRAPH_SPAN_OFFSET_RUN_LEN, sp.runLen);
            paraBuf.putInt(at + NveRuntimeAbi.PARAGRAPH_SPAN_OFFSET_MAX_LINES, sp.maxLines);
            paraBuf.put(at + NveRuntimeAbi.PARAGRAPH_SPAN_OFFSET_TEXT_ALIGN, (byte) sp.textAlign);
            paraBuf.put(at + NveRuntimeAbi.PARAGRAPH_SPAN_OFFSET_WHITE_SPACE, (byte) sp.whiteSpace);
            paraBuf.put(at + NveRuntimeAbi.PARAGRAPH_SPAN_OFFSET_WORD_BREAK, (byte) sp.wordBreak);
            paraBuf.put(at + NveRuntimeAbi.PARAGRAPH_SPAN_OFFSET_OVERFLOW_WRAP, (byte) sp.overflowWrap);
            paraBuf.put(at + NveRuntimeAbi.PARAGRAPH_SPAN_OFFSET_BASE_DIRECTION, (byte) sp.baseDirection);
            paraBuf.put(at + NveRuntimeAbi.PARAGRAPH_SPAN_OFFSET_FLAGS, (byte) sp.flags);
        }
        final ByteBuffer runsBuf = buf(paragraphRuns.size() * NveRuntimeAbi.SIZEOF_TEXT_RUN);
        for (int k = 0; k < paragraphRuns.size(); k++) {
            final BuiltRun r = paragraphRuns.get(k);
            final int at = k * NveRuntimeAbi.SIZEOF_TEXT_RUN;
            runsBuf.putInt(at + NveRuntimeAbi.TEXT_RUN_OFFSET_TEXT_OFF, r.textOff);
            runsBuf.putInt(at + NveRuntimeAbi.TEXT_RUN_OFFSET_TEXT_LEN, r.textLen);
            runsBuf.putInt(at + NveRuntimeAbi.TEXT_RUN_OFFSET_NODE_ID, r.nodeIndex > 0 ? nodeId(r.nodeIndex) : 0);
            runsBuf.putInt(at + NveRuntimeAbi.TEXT_RUN_OFFSET_COLOR, r.color);
            runsBuf.putInt(at + NveRuntimeAbi.TEXT_RUN_OFFSET_BACKGROUND, r.background);
            runsBuf.putFloat(at + NveRuntimeAbi.TEXT_RUN_OFFSET_FONT_SIZE, r.fontSize);
            runsBuf.putFloat(at + NveRuntimeAbi.TEXT_RUN_OFFSET_LETTER_SPACING, r.letterSpacing);
            runsBuf.putFloat(at + NveRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT, r.lineHeight);
            runsBuf.putInt(at + NveRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_OFF, r.ffOff);
            runsBuf.putInt(at + NveRuntimeAbi.TEXT_RUN_OFFSET_FONT_FAMILY_LEN, r.ffLen);
            runsBuf.putShort(at + NveRuntimeAbi.TEXT_RUN_OFFSET_FONT_WEIGHT, (short) r.fontWeight);
            runsBuf.put(at + NveRuntimeAbi.TEXT_RUN_OFFSET_LINE_HEIGHT_UNIT, (byte) r.lineHeightUnit);
            runsBuf.put(at + NveRuntimeAbi.TEXT_RUN_OFFSET_FONT_STYLE, (byte) r.fontStyle);
            runsBuf.put(at + NveRuntimeAbi.TEXT_RUN_OFFSET_TEXT_DECORATION, (byte) r.textDecoration);
            runsBuf.put(at + NveRuntimeAbi.TEXT_RUN_OFFSET_VERTICAL_ALIGN, (byte) r.verticalAlign);
            runsBuf.put(at + NveRuntimeAbi.TEXT_RUN_OFFSET_RUN_FLAGS, (byte) r.runFlags);
        }
        final byte[] pTextBytes = paragraphText.toByteArray();
        final ByteBuffer pTextBuf = buf(pTextBytes.length);
        for (int k = 0; k < pTextBytes.length; k++) pTextBuf.put(k, pTextBytes[k]);
        s[S_PARAGRAPHS] = paraBuf;
        s[S_PARAGRAPH_RUNS] = runsBuf;
        s[S_PARAGRAPH_TEXT] = pTextBuf;
        final ByteBuffer cmdBuf = buf(commands.size() * NveRuntimeAbi.SIZEOF_TABLE_COMMAND);
        for (int k = 0; k < commands.size(); k++) {
            final BuiltCommand c = commands.get(k);
            final int at = k * NveRuntimeAbi.SIZEOF_TABLE_COMMAND;
            cmdBuf.putInt(at + NveRuntimeAbi.TABLE_COMMAND_OFFSET_TABLE_KEY_LO, (int) c.tableKey.value());
            cmdBuf.putInt(at + NveRuntimeAbi.TABLE_COMMAND_OFFSET_TABLE_KEY_HI, (int) (c.tableKey.value() >>> 32));
            cmdBuf.putInt(at + NveRuntimeAbi.TABLE_COMMAND_OFFSET_NODE, c.nodeId);
            cmdBuf.putInt(at + NveRuntimeAbi.TABLE_COMMAND_OFFSET_OP, c.op);
            cmdBuf.putInt(at + NveRuntimeAbi.TABLE_COMMAND_OFFSET_PAYLOAD_OFF, c.payloadOff);
            cmdBuf.putInt(at + NveRuntimeAbi.TABLE_COMMAND_OFFSET_PAYLOAD_LEN, c.payloadLen);
        }
        final byte[] cmdPayloadBytes = commandBytes.toByteArray();
        final ByteBuffer cmdBytesBuf = buf(cmdPayloadBytes.length);
        for (int k = 0; k < cmdPayloadBytes.length; k++) cmdBytesBuf.put(k, cmdPayloadBytes[k]);
        s[S_COMMANDS] = cmdBuf;
        s[S_COMMAND_BYTES] = cmdBytesBuf;
        final ByteBuffer ovBuf = buf(overlays.size() * NveRuntimeAbi.SIZEOF_OVERLAY_ITEM);
        for (int k = 0; k < overlays.size(); k++) {
            final BuiltOverlay o = overlays.get(k);
            final int at = k * NveRuntimeAbi.SIZEOF_OVERLAY_ITEM;
            ovBuf.putInt(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_NODE_ID, nodeId(o.nodeIndex));
            ovBuf.putFloat(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_X, o.x);
            ovBuf.putFloat(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_Y, o.y);
            ovBuf.putFloat(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_WIDTH, o.width);
            ovBuf.putFloat(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_HEIGHT, o.height);
            ovBuf.putShort(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_FLAGS, (short) o.flags);
            ovBuf.put(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_LAYER, (byte) o.layer);
            ovBuf.put(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_PAD, (byte) 0);
            ovBuf.putInt(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_BACKDROP_COLOR, o.backdropColor);
            ovBuf.putInt(at + NveRuntimeAbi.OVERLAY_ITEM_OFFSET_ANCHOR_NODE_ID, o.anchorIndex == 0 ? 0 : nodeId(o.anchorIndex));
        }
        s[S_OVERLAYS] = ovBuf;
        final ByteBuffer tlBuf = buf(capacity);
        for (int idx : hiddenOverlays) tlBuf.put(idx, (byte) NveRuntimeAbi.TOP_LAYER_STATE_HIDDEN);
        for (BuiltOverlay o : overlays) tlBuf.put(o.nodeIndex, (byte) NveRuntimeAbi.TOP_LAYER_STATE_HOISTED);
        s[S_FACT_TOP_LAYER_STATES] = tlBuf;
        s[S_FACT_CLOSE_TARGET] = buf(4).putInt(0, closeTargetIndex == 0 ? 0 : nodeId(closeTargetIndex));
        s[S_FACT_TOPMOST_MODAL] = buf(4).putInt(0, topmostModalIndex == 0 ? 0 : nodeId(topmostModalIndex));
        for (int t = 0; t < tables.size(); t++) {
            final Table tb = tables.get(t);
            final int at = S_TABLES + t * TABLE_SLAB_STRIDE;
            final int rowCount = tb.dense ? capacity : tb.rows.size();
            final int[] words = new int[rowCount * tb.words];
            final int[] owners = new int[tb.rows.size()];
            int r = 0;
            for (Map.Entry<Integer, int[]> e : tb.rows.entrySet()) {
                final int row = tb.dense ? e.getKey() : r;
                System.arraycopy(e.getValue(), 0, words, row * tb.words, tb.words);
                owners[r++] = nodeId(e.getKey());
            }
            s[at + TS_ROWS] = ints(words);
            s[at + TS_DIRTY_ROWS] = ints(tb.dirtyRows);
            if (!tb.dense) {
                final int[][] index = rowIndex(tb);
                s[at + TS_OWNERS] = ints(owners);
                s[at + TS_ROW_INDEX_DIR] = ints(index[0]);
                s[at + TS_ROW_INDEX_PAGES] = ints(index[1]);
            }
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

    /** {@code {dir, pages}}: the runtime's paged node-index → {@code row + 1} index of a sparse table. */
    private int[][] rowIndex(Table tb) {
        int maxIndex = -1;
        for (int i : tb.rows.keySet()) maxIndex = Math.max(maxIndex, i);
        final int dirLen = maxIndex < 0 ? 0 : (maxIndex >>> PAGE_BITS) + 1;
        final int[] dir = new int[dirLen];
        java.util.Arrays.fill(dir, NveAbi.ROW_INDEX_NO_PAGE);
        final List<int[]> pages = new ArrayList<>();
        int r = 0;
        for (int i : tb.rows.keySet()) {
            final int d = i >>> PAGE_BITS;
            if (dir[d] == NveAbi.ROW_INDEX_NO_PAGE) {
                dir[d] = pages.size();
                pages.add(new int[PAGE_LEN]);
            }
            pages.get(dir[d])[i & (PAGE_LEN - 1)] = ++r;
        }
        final int[] flat = new int[pages.size() * PAGE_LEN];
        for (int p = 0; p < pages.size(); p++) System.arraycopy(pages.get(p), 0, flat, p * PAGE_LEN, PAGE_LEN);
        return new int[][] {dir, flat};
    }

    private static ByteBuffer buf(int n) {
        return ByteBuffer.allocateDirect(n).order(ByteOrder.LITTLE_ENDIAN);
    }

    private static ByteBuffer ints(int[] v) {
        final ByteBuffer b = buf(v.length * 4);
        for (int i = 0; i < v.length; i++) b.putInt(i * 4, v[i]);
        return b;
    }
}
