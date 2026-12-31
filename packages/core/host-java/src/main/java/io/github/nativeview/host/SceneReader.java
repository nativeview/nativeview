package io.github.nativeview.host;

import static io.github.nativeview.host.FrameSlabs.*;
import static io.github.nativeview.host.generated.NvJniFrame.*;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvSceneFacts;
import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;

/**
 * Reusable validated zero-copy reader over one acquired {@code NvSceneView} frame, packed
 * by the JNI layer into the generated {@link io.github.nativeview.host.generated.NvJniFrame} layout: a
 * {@code long[]} header and direct-buffer slabs over the runtime's own memory.
 *
 * <p>Slabs: {@code rows} ({@code node_capacity} 32-byte {@code NvNodeRow}s), {@code rects}
 * ({@code node_capacity} 16-byte {@code NvLayoutRect}s), the UTF-8 {@code text_slab}, the
 * {@code u32} {@code children_slab}, per-frame {@code dirty_indices} (content changed) /
 * {@code moved_indices} (geometry only) / {@code removed_ids} / {@code dirty_resources}, the
 * sorted {@code scroll_offsets}, and the published word tables. {@link #attach} validates the
 * schema hash, every slab against its count, every delta index, the sort order of scroll offsets
 * and dirty resources, and every table (slot range, unique slots) once; later reads are O(1)
 * bounds checks. Table readers are pooled: attaching and reading a frame allocates nothing except
 * decoded strings.
 *
 * <p>Node ids are raw {@code NodeId}s ({@code generation << 24 | index}); node indexes address
 * {@code rows} / {@code rects} / dense table rows. UTF-8 validity of the text slab is checked by
 * the native {@code nv::host::SceneReader::open} before the frame is handed out; Java
 * decoding is memory-safe regardless.
 */
public final class SceneReader {
    /** {@code NV_RUNTIME_SCHEMA_HASH}: fingerprint of the runtime scene + vtable layout read here. */
    public static final Key64 SCHEMA = Key64.of(NvRuntimeAbi.RUNTIME_SCHEMA_HASH);
    public static final int INDEX_BITS = 24;
    public static final int INDEX_MASK = (1 << INDEX_BITS) - 1;

    /** {@link #relationTo}: the same frame again (nothing new to apply). */
    public static final int FRAME_SAME = 0;
    /** {@link #relationTo}: the frame right after the previous one in its epoch (apply the deltas). */
    public static final int FRAME_NEXT = 1;
    /** {@link #relationTo}: a new epoch, a skipped frame, or no previous frame (reconcile everything). */
    public static final int FRAME_RESET = 2;

    private static final int ROW_SIZE = NvRuntimeAbi.SIZEOF_NODE_ROW;
    private static final int RECT_SIZE = NvRuntimeAbi.SIZEOF_LAYOUT_RECT;
    private static final int SCROLL_SIZE = NvRuntimeAbi.SIZEOF_SCROLL_OFFSET;
    private static final int PARAGRAPH_SPAN_SIZE = NvRuntimeAbi.SIZEOF_PARAGRAPH_SPAN;
    private static final int TEXT_RUN_SIZE = NvRuntimeAbi.SIZEOF_TEXT_RUN;

    private long frameId;
    private int sceneEpoch;
    private long textSlabEpoch;
    private long paragraphEpoch;
    private int capacity;
    private ByteBuffer rows;
    private int rowsBase;
    private ByteBuffer rects;
    private int rectsBase;
    private ByteBuffer text;
    private int textBase;
    private int textLen;
    private ByteBuffer children;
    private int childrenBase;
    private int childrenLen;
    private final IdSlab dirty = new IdSlab();
    private final IdSlab moved = new IdSlab();
    private final IdSlab removed = new IdSlab();
    private final IdSlab dirtyResources = new IdSlab();
    private ByteBuffer scroll;
    private int scrollBase, scrollCount;
    private ByteBuffer paramOverrides;
    private int paramOverridesBase, paramOverrideCount;
    private final ParagraphSlabs paragraphs = new ParagraphSlabs();
    private final OverlaySlab overlaySlab = new OverlaySlab(this);
    private final NvSceneFacts facts = new NvSceneFacts();
    /** {@code NodeId} liveness for {@link NvSceneFacts#resolve}, allocated once. */
    private final java.util.function.IntPredicate liveId = id -> resolve(id) >= 0;
    /** Lazily grown pool of reusable {@link TableReader} instances sized to active {@code tableCount}. */
    private TableReader[] pool = new TableReader[0];
    /** Pool readers attached at least once since the last {@link #detach} (all detached there). */
    private int poolUsed;
    private int tableCount;
    /** 64-bit fingerprint of the published {@code (slot, table.key())} set for O(1) registry checks. */
    private long tableLayoutHash;
    /** Table index by slot, {@code -1} when the slot is not published this frame. */
    private final int[] bySlot = new int[MAX_TABLES];
    private byte[] textScratch = new byte[256];
    /** Epoch-stamped validation cache surviving {@link #detach} across steady-state frames. */
    private final SceneValidationCache validationCache = new SceneValidationCache();

    public SceneReader() {
        java.util.Arrays.fill(bySlot, -1);
    }

    /**
     * Rebinds this reader to a packed JNI frame ({@code NvJniFrame}). A rejected frame leaves the
     * reader {@link #detach detached}, never half old / half new.
     *
     * @throws SceneException when the header, a slab, a delta index, or a table is invalid
     */
    public SceneReader attach(long[] header, ByteBuffer[] slabs) {
        try {
            return attachPacked(header, slabs);
        } catch (SceneException e) {
            validationCache.reset();
            overlaySlab.clear();
            detach();
            throw e;
        }
    }

    /** Clears cached validation epochs so the next {@link #attach} runs full validation. */
    public void resetValidationCache() {
        validationCache.reset();
    }

    /** {@code true} when the most recent successful {@link #attach} skipped {@code text_slab} UTF-8 validation. */
    public boolean lastTextSlabValidationCached() { return validationCache.lastTextSlabCached; }
    /** {@code true} when the most recent successful {@link #attach} skipped paragraph slab validation. */
    public boolean lastParagraphValidationCached() { return validationCache.lastParagraphCached; }

    private SceneReader attachPacked(long[] h, ByteBuffer[] s) {
        if (h == null || s == null || h.length < H_TABLES || s.length < S_TABLES) {
            throw new SceneException(SceneException.Kind.MISSING_SLAB, "packed frame arrays shorter than NvJniFrame base");
        }
        if (h[H_SCHEMA] != SCHEMA.value()) {
            throw new SceneException(SceneException.Kind.SCHEMA_MISMATCH,
                    "expected " + SCHEMA + ", got " + Key64.of(h[H_SCHEMA]));
        }
        final int cap = count(h[H_NODE_CAPACITY], "nodeCapacity");
        if (cap > INDEX_MASK + 1) throw new SceneException(SceneException.Kind.MISSING_SLAB, "nodeCapacity " + cap);
        final int tables = count(h[H_TABLE_COUNT], "tableCount");
        if (tables > MAX_TABLES) throw new SceneException(SceneException.Kind.INVALID_TABLE, "tableCount " + tables);
        if (h.length < headerLen(tables) || s.length < slabsLen(tables)) {
            throw new SceneException(SceneException.Kind.MISSING_SLAB,
                    "packed frame arrays shorter than NvJniFrame for tableCount " + tables);
        }
        final int textN = count(h[H_TEXT_LEN], "textLen");
        final int childrenN = count(h[H_CHILDREN_LEN], "childrenLen");
        final int scrollN = count(h[H_SCROLL_COUNT], "scrollCount");
        final int paraN = count(h[H_PARAGRAPH_COUNT], "paragraphCount");
        final int paraRunN = count(h[H_PARAGRAPH_RUN_COUNT], "paragraphRunCount");
        final int paraTextN = count(h[H_PARAGRAPH_TEXT_LEN], "paragraphTextLen");
        final int overlayN = count(h[H_OVERLAY_COUNT], "overlayCount");
        final int paramN = count(h[H_PARAM_OVERRIDE_COUNT], "paramOverrideCount");
        final int epoch = (int) h[H_SCENE_EPOCH];
        final long tEpoch = h[H_TEXT_SLAB_EPOCH];
        final long pEpoch = h[H_PARAGRAPH_EPOCH];
        requireBytes(s[S_ROWS], (long) cap * ROW_SIZE, "rows");
        requireBytes(s[S_RECTS], (long) cap * RECT_SIZE, "rects");
        requireBytes(s[S_TEXT], textN, "textSlab");
        final int tBase = base(s[S_TEXT]);
        final boolean textSlabMatched = validationCache.validateTextSlab(epoch, tEpoch, s[S_TEXT], tBase, textN);
        requireBytes(s[S_CHILDREN], (long) childrenN * 4, "childrenSlab");
        requireBytes(s[S_SCROLL_OFFSETS], (long) scrollN * SCROLL_SIZE, "scrollOffsets");
        final int n2pN = (paraN > 0 || s[S_NODE_TO_PARAGRAPH] != null) ? cap : 0;
        if (n2pN > 0) requireBytes(s[S_NODE_TO_PARAGRAPH], (long) n2pN * 4, "nodeToParagraph");
        requireBytes(s[S_PARAGRAPHS], (long) paraN * PARAGRAPH_SPAN_SIZE, "paragraphs");
        requireBytes(s[S_PARAGRAPH_RUNS], (long) paraRunN * TEXT_RUN_SIZE, "paragraphRuns");
        requireBytes(s[S_PARAGRAPH_TEXT], paraTextN, "paragraphText");
        final int dirtyN = idSlab(s[S_DIRTY], h[H_DIRTY_COUNT], "dirtyIndices");
        final int movedN = idSlab(s[S_MOVED], h[H_MOVED_COUNT], "movedIndices");
        final int removedN = idSlab(s[S_REMOVED], h[H_REMOVED_COUNT], "removedIds");
        final int dirtyResN = idSlab(s[S_DIRTY_RESOURCES], h[H_DIRTY_RESOURCE_COUNT], "dirtyResources");
        requireNodeIndexes(s[S_DIRTY], dirtyN, cap, "dirty");
        requireNodeIndexes(s[S_MOVED], movedN, cap, "moved");
        requireAscending(s[S_DIRTY_RESOURCES], 0, 4, dirtyResN, "dirty resource ids");
        requireAscending(s[S_SCROLL_OFFSETS], NvRuntimeAbi.SCROLL_OFFSET_OFFSET_NODE_ID, SCROLL_SIZE, scrollN,
                "scroll offset node ids");
        requireParamOverrides(s[S_PARAM_OVERRIDES], paramN);
        final boolean paragraphMatched = validationCache.matchesParagraphSlabs(
                textSlabMatched, pEpoch, cap, s, n2pN, paraN, paraRunN, paraTextN);
        paragraphs.attach(s[S_NODE_TO_PARAGRAPH], n2pN, s[S_PARAGRAPHS], paraN, s[S_PARAGRAPH_RUNS], paraRunN,
                s[S_PARAGRAPH_TEXT], paraTextN, le(s[S_TEXT]), tBase, textN, paragraphMatched);

        if (tables > pool.length) {
            pool = java.util.Arrays.copyOf(pool, Math.min(MAX_TABLES, Math.max(tables, pool.length * 2)));
        }
        java.util.Arrays.fill(bySlot, -1);
        long layoutHash = (long) tables * Xxh64.PRIME5;
        for (int t = 0; t < tables; t++) {
            final int th = H_TABLES + t * TABLE_HEADER_STRIDE;
            final int ts = S_TABLES + t * TABLE_SLAB_STRIDE;
            if (pool[t] == null) pool[t] = new TableReader();
            poolUsed = Math.max(poolUsed, t + 1);
            final TableReader r = pool[t];
            final Key64 key = r.key().value() == h[th + TH_KEY] ? r.key() : Key64.of(h[th + TH_KEY]);
            final int slot = count(h[th + TH_SLOT], "slot");
            try {
                r.attach(key, slot, count(h[th + TH_WORDS], "words"), count(h[th + TH_ROW_COUNT], "rowCount"),
                        s[ts + TS_ROWS], s[ts + TS_OWNERS],
                        s[ts + TS_DIRTY_OWNERS], count(h[th + TH_DIRTY_COUNT], "dirtyCount"),
                        s[ts + TS_DETACHED_OWNERS], count(h[th + TH_DETACHED_COUNT], "detachedCount"),
                        s[ts + TS_ROW_INDEX_DIR], count(h[th + TH_ROW_INDEX_DIR_LEN], "rowIndexDirLen"),
                        s[ts + TS_ROW_INDEX_PAGES], count(h[th + TH_ROW_INDEX_PAGE_COUNT], "rowIndexPageCount"));
            } catch (IllegalArgumentException e) {
                throw new SceneException(SceneException.Kind.INVALID_TABLE, "table " + t + ": " + e.getMessage());
            }
            if (slot >= MAX_TABLES || bySlot[slot] != -1) {
                throw new SceneException(SceneException.Kind.INVALID_TABLE, "table " + t + " slot " + slot);
            }
            if (!r.isSparse() && r.rowCount() > cap) {
                throw new SceneException(SceneException.Kind.INVALID_TABLE,
                        "dense table " + t + " holds " + r.rowCount() + " rows for capacity " + cap);
            }
            bySlot[slot] = t;
            layoutHash ^= mixTableEntry(slot, key.value());
        }
        for (int t = tables; t < poolUsed; t++) pool[t].detach();

        frameId = h[H_FRAME_ID];
        sceneEpoch = epoch;
        textSlabEpoch = tEpoch;
        paragraphEpoch = pEpoch;
        capacity = cap;
        rows = le(s[S_ROWS]);
        rowsBase = base(s[S_ROWS]);
        rects = le(s[S_RECTS]);
        rectsBase = base(s[S_RECTS]);
        text = le(s[S_TEXT]);
        textBase = tBase;
        textLen = textN;
        children = le(s[S_CHILDREN]);
        childrenBase = base(s[S_CHILDREN]);
        childrenLen = childrenN;
        dirty.bind(s[S_DIRTY], dirtyN);
        moved.bind(s[S_MOVED], movedN);
        removed.bind(s[S_REMOVED], removedN);
        dirtyResources.bind(s[S_DIRTY_RESOURCES], dirtyResN);
        scroll = le(s[S_SCROLL_OFFSETS]);
        scrollBase = base(s[S_SCROLL_OFFSETS]);
        scrollCount = scrollN;
        paramOverrides = le(s[S_PARAM_OVERRIDES]);
        paramOverridesBase = base(s[S_PARAM_OVERRIDES]);
        paramOverrideCount = paramN;
        tableCount = tables;
        tableLayoutHash = layoutHash;
        attachFacts(s, overlayN, cap);
        overlaySlab.capture();
        validationCache.commitFrame(
                epoch, tEpoch, pEpoch, cap, s, textN, n2pN, paraN, paraRunN, paraTextN,
                textSlabMatched, paragraphMatched);
        return this;
    }

    /**
     * Resolves the frame's scene facts (rows attached: {@link #liveId} reads them), then validates
     * the overlay items against them: every overlay item, the close target and the topmost modal
     * are {@code HOISTED} top-layer roots.
     */
    private void attachFacts(ByteBuffer[] s, int overlayN, int cap) {
        final NvSceneFacts.Error error = facts.resolve(s, cap, liveId);
        if (error != null) {
            throw new SceneException(SceneException.Kind.INVALID_SCENE_FACT, error + " " + facts.detail());
        }
        overlaySlab.attach(s[S_OVERLAYS], overlayN, facts, s[S_ROWS], cap);
        requireHoisted(facts.closeTarget(), "close target");
        requireHoisted(facts.topmostModal(), "topmost modal");
    }

    private void requireHoisted(int nodeId, String what) {
        if (nodeId != 0 && facts.topLayerStatesAt(indexOf(nodeId)) != NvRuntimeAbi.TOP_LAYER_STATE_HOISTED) {
            throw new SceneException(SceneException.Kind.INVALID_TOP_LAYER_STATE, what + " not hoisted");
        }
    }

    /**
     * The frame's validated scene facts ({@code closeTarget()}, {@code topmostModal()},
     * {@code topLayerStatesAt(i)}): the runtime's answers, never re-derived from overlay flags.
     */
    public NvSceneFacts facts() {
        return facts;
    }

    /**
     * Drops every reference to the frame's native buffers, in this reader and every pooled
     * {@link TableReader} a caller may have retained (call before {@code releaseScene}): any later
     * read throws instead of touching freed memory.
     */
    public void detach() {
        frameId = 0L;
        sceneEpoch = 0;
        textSlabEpoch = 0L;
        paragraphEpoch = 0L;
        capacity = 0;
        rows = rects = text = children = scroll = paramOverrides = null;
        rowsBase = rectsBase = textBase = childrenBase = scrollBase = paramOverridesBase = 0;
        textLen = childrenLen = scrollCount = paramOverrideCount = 0;
        facts.clear();
        paragraphs.detach();
        overlaySlab.detach();
        dirty.bind(null, 0);
        moved.bind(null, 0);
        removed.bind(null, 0);
        dirtyResources.bind(null, 0);
        for (int t = 0; t < poolUsed; t++) pool[t].detach();
        tableCount = 0;
        tableLayoutHash = 0L;
        java.util.Arrays.fill(bySlot, -1);
    }

    public long frameId() { return frameId; }

    /** {@code NvSceneView::scene_epoch}: changes on every runtime scene reset. */
    public int sceneEpoch() { return sceneEpoch; }
    /** {@code NvSceneView::text_slab_epoch}: monotonic {@code text_slab} epoch ({@code 0} = uncached). */
    public long textSlabEpoch() { return textSlabEpoch; }
    /** {@code NvSceneView::paragraph_epoch}: monotonic paragraph slab epoch ({@code 0} = uncached). */
    public long paragraphEpoch() { return paragraphEpoch; }

    /**
     * How this frame follows the last one a consumer applied ({@code prevFrameId == 0}: none):
     * {@link #FRAME_SAME}, {@link #FRAME_NEXT} (its deltas are exactly what changed since), or
     * {@link #FRAME_RESET} (another epoch or a skipped frame: reconcile everything).
     */
    public int relationTo(long prevFrameId, int prevEpoch) {
        if (prevFrameId == 0L || prevEpoch != sceneEpoch) return FRAME_RESET;
        if (frameId == prevFrameId) return FRAME_SAME;
        return frameId == prevFrameId + 1 ? FRAME_NEXT : FRAME_RESET;
    }

    /** Slot capacity of {@code rows} / {@code rects}; index 0 is the reserved null slot. */
    public int nodeCapacity() { return capacity; }
    public int textSlabLen() { return textLen; }
    public int childrenSlabLen() { return childrenLen; }
    public int tableCount() { return tableCount; }
    /** 64-bit hash over every published table's {@code (slot, key)} pair. */
    public long tableLayoutHash() { return tableLayoutHash; }

    private static long mixTableEntry(int slot, long key) {
        long h = Long.rotateLeft(key ^ ((long) (slot + 1) * Xxh64.PRIME1), 31) * Xxh64.PRIME2;
        h = (h ^ (h >>> 33)) * Xxh64.PRIME3;
        return h ^ (h >>> 29);
    }

    // ---- node ids ------------------------------------------------------------------------------

    public static int indexOf(int nodeId) { return nodeId & INDEX_MASK; }
    public static int generationOf(int nodeId) { return nodeId >>> INDEX_BITS; }
    /** Raw {@code NodeId} of live slot {@code index}, or {@code 0} when the slot is free. */
    public int nodeId(int index) { return isLive(index) ? (generation(index) << INDEX_BITS) | index : 0; }

    /** Index of live {@code nodeId} whose generation matches, or {@code -1} (stale / free / out of range). */
    public int resolve(int nodeId) {
        final int index = indexOf(nodeId);
        return index > 0 && index < capacity && isLive(index) && generation(index) == generationOf(nodeId) ? index : -1;
    }

    // ---- node rows -----------------------------------------------------------------------------

    public boolean isLive(int index) {
        return index > 0 && index < capacity && (rowU8(index, NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS) & NvRuntimeAbi.NODE_ROW_FLAG_LIVE) != 0;
    }

    public boolean isInline(int index) {
        return isLive(index) && (rowU8(index, NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS) & NvRuntimeAbi.NODE_ROW_FLAG_INLINE) != 0;
    }

    public ParagraphSlabs paragraphs() {
        return paragraphs;
    }

    public int paragraphCount() {
        return paragraphs.count();
    }

    /** Compact paragraph slot for live node {@code index}, or {@code -1} when not a paragraph root. */
    public int paragraphSlot(int index) {
        return isLive(index) ? paragraphs.slotOf(index, nodeId(index)) : -1;
    }

    /** Contiguous UTF-8 text of compiled paragraph {@code slot}. */
    public String paragraphText(int slot) { return paragraphs.text(slot); }
    /** Logical (untruncated) UTF-8 text of compiled paragraph {@code slot} for accessibility. */
    public String paragraphFullText(int slot) { return paragraphs.fullText(slot); }

    public int flags(int index) {
        return rowU8(index, NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS);
    }

    public int generation(int index) {
        return rowU8(index, NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION);
    }

    public int primarySlot(int index) {
        return rowU8(index, NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT);
    }

    /** Per-transaction scratch effect mask on {@code NvNodeRow} (cleared to {@code 0} at commit in published scenes). */
    public int effects(int index) {
        return rowU8(index, NvRuntimeAbi.NODE_ROW_OFFSET_EFFECTS);
    }

    /** Raw parent {@code NodeId} ({@code 0} = root / detached). */
    public int parent(int index) {
        return rows.getInt(rowAt(index, NvRuntimeAbi.NODE_ROW_OFFSET_PARENT));
    }

    public int childCount(int index) {
        return checkedChildSpan(index);
    }

    /** Raw {@code NodeId} of child {@code k} of node {@code index}. */
    public int childId(int index, int k) {
        final int len = checkedChildSpan(index);
        if (k < 0 || k >= len) throw new IndexOutOfBoundsException("child " + k + " of " + len);
        return children.getInt(childrenBase + (rows.getInt(rowAt(index, NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF)) + k) * 4);
    }

    private int checkedChildSpan(int index) {
        final int off = rows.getInt(rowAt(index, NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF));
        final int len = rows.getInt(rowAt(index, NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_LEN));
        if (off < 0 || len < 0 || len > childrenLen - off) {
            throw new IndexOutOfBoundsException("children [" + Integer.toUnsignedString(off) + ", +"
                    + Integer.toUnsignedString(len) + ") of " + childrenLen);
        }
        return len;
    }

    public boolean hasTable(int index, int slot) {
        if (slot < 0 || slot >= MAX_TABLES) return false;
        final int word = rows.getInt(rowAt(index, NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET + (slot >>> 5) * 4));
        return (word & (1 << (slot & 31))) != 0;
    }

    /** Low 64 bits (slots {@code 0..63}) of live node {@code index}'s 128-bit table membership bitset. */
    public long tableSetLo(int index) {
        return rows.getLong(rowAt(index, NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET));
    }

    /** High 64 bits (slots {@code 64..127}) of live node {@code index}'s 128-bit table membership bitset. */
    public long tableSetHi(int index) {
        return rows.getLong(rowAt(index, NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET + 8));
    }

    private int rowU8(int index, int offset) {
        return rows.get(rowAt(index, offset)) & 0xFF;
    }

    private int rowAt(int index, int offset) {
        if (index < 0 || index >= capacity) throw new IndexOutOfBoundsException("node " + index + " of " + capacity);
        return rowsBase + index * ROW_SIZE + offset;
    }

    // ---- layout rects --------------------------------------------------------------------------

    public float x(int index) { return rects.getFloat(rectAt(index, NvRuntimeAbi.LAYOUT_RECT_OFFSET_X)); }
    public float y(int index) { return rects.getFloat(rectAt(index, NvRuntimeAbi.LAYOUT_RECT_OFFSET_Y)); }
    public float width(int index) { return rects.getFloat(rectAt(index, NvRuntimeAbi.LAYOUT_RECT_OFFSET_WIDTH)); }
    public float height(int index) { return rects.getFloat(rectAt(index, NvRuntimeAbi.LAYOUT_RECT_OFFSET_HEIGHT)); }

    private int rectAt(int index, int offset) {
        if (index < 0 || index >= capacity) throw new IndexOutOfBoundsException("rect " + index + " of " + capacity);
        return rectsBase + index * RECT_SIZE + offset;
    }

    // ---- scroll offsets ------------------------------------------------------------------------

    /** Number of scrolled containers in {@code scroll_offsets} (sorted by node id). */
    public int scrollCount() {
        return scrollCount;
    }

    /** Raw {@code NodeId} of scroll offset {@code i}. */
    public int scrollNodeId(int i) {
        return scroll.getInt(scrollAt(i, NvRuntimeAbi.SCROLL_OFFSET_OFFSET_NODE_ID));
    }

    /** Index of {@code nodeId}'s scroll offset, or {@code -1} when it is not scrolled (O(log n)). */
    public int scrollIndexOf(int nodeId) {
        return indexOfAscending(scroll, scrollBase + NvRuntimeAbi.SCROLL_OFFSET_OFFSET_NODE_ID, SCROLL_SIZE, scrollCount, nodeId);
    }

    /** Horizontal visual shift of scroll container {@code nodeId} ({@code 0} when not scrolled). */
    public float scrollX(int nodeId) {
        final int i = scrollIndexOf(nodeId);
        return i < 0 ? 0f : scroll.getFloat(scrollAt(i, NvRuntimeAbi.SCROLL_OFFSET_OFFSET_X));
    }

    /** Vertical visual shift of scroll container {@code nodeId} ({@code 0} when not scrolled). */
    public float scrollY(int nodeId) {
        final int i = scrollIndexOf(nodeId);
        return i < 0 ? 0f : scroll.getFloat(scrollAt(i, NvRuntimeAbi.SCROLL_OFFSET_OFFSET_Y));
    }

    private int scrollAt(int i, int offset) {
        if (i < 0 || i >= scrollCount) throw new IndexOutOfBoundsException("scroll offset " + i + " of " + scrollCount);
        return scrollBase + i * SCROLL_SIZE + offset;
    }

    // ---- parameter overrides -------------------------------------------------------------------

    public int paramOverrideCount() { return paramOverrideCount; }
    public int paramOverrideNodeId(int idx) { return paramOverrides.getInt(paramAt(idx, NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_NODE_ID)); }
    public int paramOverrideKind(int idx) { return paramOverrides.getInt(paramAt(idx, NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_KIND)); }
    public long paramOverrideKey(int idx) { return paramOverrides.getLong(paramAt(idx, NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_KEY)); }
    public float paramOverrideFloat(int idx, int lane) {
        if (lane < 0 || lane > 3) throw new IndexOutOfBoundsException("param lane " + lane);
        return paramOverrides.getFloat(paramAt(idx, NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_VALUES + lane * 4));
    }
    public int paramOverrideInt(int idx) { return paramOverrides.getInt(paramAt(idx, NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_VALUES)); }
    /** O(log N) packed {@code (start << 32) | end} range for {@code nodeId} (zero allocations). */
    public long paramOverridesRange(int nodeId) {
        return FrameSlabs.paramOverridesRange(paramOverrides, paramOverridesBase, paramOverrideCount, nodeId);
    }
    private int paramAt(int idx, int offset) {
        if (idx < 0 || idx >= paramOverrideCount) throw new IndexOutOfBoundsException("param override " + idx + " of " + paramOverrideCount);
        return paramOverridesBase + idx * NvRuntimeAbi.SIZEOF_PARAM_OVERRIDE + offset;
    }

    // ---- top-layer overlays --------------------------------------------------------------------

    /** The frame's validated top-layer overlays, {@code top_layer_states}, and shared overlay policy. */
    public OverlaySlab overlays() {
        return overlaySlab;
    }

    // ---- per-frame deltas ----------------------------------------------------------------------

    /** Live nodes whose content changed this frame (see {@link #dirtyIndex}). */
    public int dirtyCount() {
        return dirty.count();
    }

    /**
     * Node index whose content changed this frame (created, row / table / child list changed, or
     * something that it inherits changed); validated {@code 1 .. nodeCapacity)} at attach. Its rect may
     * have changed too.
     */
    public int dirtyIndex(int i) {
        return dirty.get(i, "dirty");
    }

    /** Live nodes (disjoint from the dirty ones) whose geometry alone changed this frame. */
    public int movedCount() {
        return moved.count();
    }

    /** Node index whose rect or parent-relative origin changed this frame; re-apply its frame only. */
    public int movedIndex(int i) {
        return moved.get(i, "moved");
    }

    public int removedCount() {
        return removed.count();
    }

    /** Raw {@code NodeId} removed this frame. */
    public int removedId(int i) {
        return removed.get(i, "removed");
    }

    /** Number of resource ids (re)defined on this frame (see {@link #dirtyResource}). */
    public int dirtyResourceCount() {
        return dirtyResources.count();
    }

    /**
     * {@code i}-th live resource id whose bytes changed on this frame (created, recycled, or
     * rewritten), strictly ascending: caches keyed by resource id must drop it. Ids not listed
     * kept their bytes.
     */
    public int dirtyResource(int i) {
        return dirtyResources.get(i, "dirty resource");
    }

    /** {@code true} when resource {@code id} is in {@link #dirtyResource} (O(log n)). */
    public boolean isResourceDirty(int id) {
        return dirtyResources.containsAscending(id);
    }

    // ---- text ----------------------------------------------------------------------------------

    /**
     * {@code textSlab[offset .. offset + len)} as a String; throws {@link IndexOutOfBoundsException}
     * when out of range or not on UTF-8 boundaries.
     */
    public String text(int offset, int len) {
        if (offset < 0 || len < 0 || offset > textLen || len > textLen - offset || !isBoundary(offset)
                || !isBoundary(offset + len)) {
            throw new IndexOutOfBoundsException("text [" + offset + ", +" + len + ") of " + textLen);
        }
        if (len == 0) return "";
        if (text.hasArray()) {
            return new String(text.array(), text.arrayOffset() + textBase + offset, len, StandardCharsets.UTF_8);
        }
        if (textScratch.length < len) textScratch = new byte[Math.max(len, textScratch.length * 2)];
        final int prevPos = ((Buffer) text).position();
        ((Buffer) text).position(textBase + offset);
        try {
            text.get(textScratch, 0, len);
        } finally {
            ((Buffer) text).position(prevPos);
        }
        return new String(textScratch, 0, len, StandardCharsets.UTF_8);
    }

    /** String of {@code STR} field {@code f} in row {@code row} of {@code table}. */
    public String text(TableReader table, int row, FieldSpec f) {
        return text(table.strOffset(row, f), table.strLen(row, f));
    }

    private boolean isBoundary(int at) {
        return at == textLen || (text.get(textBase + at) & 0xC0) != 0x80;
    }

    // ---- tables --------------------------------------------------------------------------------

    public TableReader table(int i) {
        if (i < 0 || i >= tableCount) throw new IndexOutOfBoundsException("table " + i + " of " + tableCount);
        return pool[i];
    }

    /** Published table with {@code key}, or {@code null} (O(tables), allocation-free). */
    public TableReader findTable(Key64 key) {
        for (int i = 0; i < tableCount; i++) {
            if (pool[i].key().equals(key)) return pool[i];
        }
        return null;
    }

    /** Published table in {@code slot}, or {@code null}. */
    public TableReader tableAtSlot(int slot) {
        if (slot < 0 || slot >= MAX_TABLES) return null;
        final int i = bySlot[slot];
        return i < 0 ? null : pool[i];
    }

    /** Table realizing node {@code index} ({@code primary_slot}), or {@code null} for plain containers. */
    public TableReader primaryTable(int index) {
        final int slot = primarySlot(index);
        return slot == NvAbi.PRIMARY_SLOT_NONE ? null : tableAtSlot(slot);
    }

    /**
     * Row of live node {@code index} in {@code table}, or {@code -1} when the node has none; O(1)
     * for dense and sparse tables (the published row index), owner generation checked.
     */
    public int rowOf(TableReader table, int index) {
        if (table == null || !isLive(index) || !hasTable(index, table.slot())) return -1;
        final int r = table.rowOfNode(index);
        if (r < 0 || !table.isSparse()) return r;
        final int owner = table.owner(r);
        return indexOf(owner) == index && generationOf(owner) == generation(index) ? r : -1;
    }
}
