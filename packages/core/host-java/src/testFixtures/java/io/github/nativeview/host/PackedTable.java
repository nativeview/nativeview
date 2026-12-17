package io.github.nativeview.host;

import static io.github.nativeview.host.PackedSceneBuilder.ints;
import static io.github.nativeview.host.generated.NvJniFrame.*;

import io.github.nativeview.host.generated.NvAbi;
import java.io.ByteArrayOutputStream;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.function.IntUnaryOperator;

/**
 * One published word table under construction by a {@link PackedSceneBuilder}: typed field writes
 * (with {@link OptEncoding} and explicit bits), dirty rows, and its packed header words and slabs.
 * Sparse tables publish the same paged row index the runtime does.
 */
public final class PackedTable {
    private static final int PAGE_BITS = NvAbi.ROW_INDEX_PAGE_BITS;
    private static final int PAGE_LEN = NvAbi.ROW_INDEX_PAGE_LEN;

    final Key64 key;
    final int slot;
    final int words;
    final boolean dense;
    final Map<Integer, int[]> rows = new LinkedHashMap<>();
    /** Row a node starts from ({@code null} = zeroed), e.g. a generated {@code Table.defaults()}. */
    private int[] defaults;
    int[] dirtyOwners = new int[0];
    int[] detachedOwners = new int[0];
    /** The owning builder's text slab, which {@code STR} fields point into. */
    private final ByteArrayOutputStream text;

    PackedTable(Key64 key, int slot, int words, boolean dense, ByteArrayOutputStream text) {
        this.key = key;
        this.slot = slot;
        this.words = words;
        this.dense = dense;
        this.text = text;
    }

    /** Starts every row created afterwards from {@code row} (a generated {@code Table.defaults()}). */
    public PackedTable withDefaults(int[] row) {
        if (row.length != words) throw new IllegalArgumentException("defaults have " + row.length + " words, table has " + words);
        this.defaults = row.clone();
        return this;
    }

    /** Row words of node {@code index} (created from the defaults, else zeroed; sets the node's table bit). */
    public int[] row(int index) {
        return rows.computeIfAbsent(index, i -> defaults != null ? defaults.clone() : new int[words]);
    }

    /** Writes {@code value} into field {@code f} of node {@code index} (applies {@link OptEncoding} and explicit bit). */
    public PackedTable set(int index, FieldSpec f, int value) {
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
    public PackedTable setNone(int index, FieldSpec f) {
        final int[] row = row(index);
        final int mask = f.bits >= 32 ? -1 : (1 << f.bits) - 1;
        row[f.word] &= ~(mask << f.shift);
        if (f.optEncoding == OptEncoding.WIDE_BIT) row[f.valWord] = 0;
        if (f.hasExplicitBit()) row[0] |= f.explicitMask();
        return this;
    }

    public PackedTable set(int index, FieldSpec f, float value) {
        return set(index, f, Float.floatToRawIntBits(value));
    }

    public PackedTable set(int index, FieldSpec f, boolean value) {
        return set(index, f, value ? 1 : 0);
    }

    /** Writes a 64-bit field ({@code U64}, {@code I64}, {@code F64}) of node {@code index}. */
    public PackedTable set(int index, FieldSpec f, long value) {
        if (f.kind != FieldKind.U64 && f.kind != FieldKind.I64 && f.kind != FieldKind.F64) {
            throw new IllegalArgumentException(f.kind + " is not 64-bit");
        }
        final int[] row = row(index);
        row[f.word] = (int) value;
        row[f.word + 1] = (int) (value >>> 32);
        if (f.hasExplicitBit()) row[0] |= f.explicitMask();
        return this;
    }

    public PackedTable set(int index, FieldSpec f, double value) {
        return set(index, f, Double.doubleToRawLongBits(value));
    }

    /** Appends {@code value} to the text slab and points {@code STR} field {@code f} at it. */
    public PackedTable set(int index, FieldSpec f, String value) {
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
    public PackedTable setEvents(int index, int eventsWord, int eventMask) {
        row(index)[eventsWord] = eventMask;
        return this;
    }

    /** Published {@code dirty_owners} (raw {@code NodeId}s) of this frame. */
    public PackedTable dirtyOwners(int... owners) {
        dirtyOwners = owners.clone();
        return this;
    }

    /** Published {@code detached_owners} (raw {@code NodeId}s) of this frame. */
    public PackedTable detachedOwners(int... owners) {
        detachedOwners = owners.clone();
        return this;
    }

    /** Writes this table's header words at {@code at} (a {@code TABLE_HEADER_STRIDE} block). */
    void writeHeader(long[] h, int at, int capacity) {
        h[at + TH_KEY] = key.value();
        h[at + TH_SLOT] = slot;
        h[at + TH_WORDS] = words;
        h[at + TH_ROW_COUNT] = dense ? capacity : rows.size();
        h[at + TH_DIRTY_COUNT] = dirtyOwners.length;
        h[at + TH_DETACHED_COUNT] = detachedOwners.length;
        if (!dense) {
            final int[][] index = rowIndex();
            h[at + TH_ROW_INDEX_DIR_LEN] = index[0].length;
            h[at + TH_ROW_INDEX_PAGE_COUNT] = index[1].length / PAGE_LEN;
        }
    }

    /** Writes this table's slabs at {@code at} (a {@code TABLE_SLAB_STRIDE} block). */
    void writeSlabs(ByteBuffer[] s, int at, int capacity, IntUnaryOperator nodeId) {
        final int rowCount = dense ? capacity : rows.size();
        final int[] packed = new int[rowCount * words];
        final int[] owners = new int[rows.size()];
        int r = 0;
        for (Map.Entry<Integer, int[]> e : rows.entrySet()) {
            final int row = dense ? e.getKey() : r;
            System.arraycopy(e.getValue(), 0, packed, row * words, words);
            owners[r++] = nodeId.applyAsInt(e.getKey());
        }
        s[at + TS_ROWS] = ints(packed);
        s[at + TS_DIRTY_OWNERS] = ints(dirtyOwners);
        s[at + TS_DETACHED_OWNERS] = ints(detachedOwners);
        if (!dense) {
            final int[][] index = rowIndex();
            s[at + TS_OWNERS] = ints(owners);
            s[at + TS_ROW_INDEX_DIR] = ints(index[0]);
            s[at + TS_ROW_INDEX_PAGES] = ints(index[1]);
        }
    }

    /** {@code {dir, pages}}: the runtime's paged node-index → {@code row + 1} index of a sparse table. */
    private int[][] rowIndex() {
        int maxIndex = -1;
        for (int i : rows.keySet()) maxIndex = Math.max(maxIndex, i);
        final int dirLen = maxIndex < 0 ? 0 : (maxIndex >>> PAGE_BITS) + 1;
        final int[] dir = new int[dirLen];
        java.util.Arrays.fill(dir, NvAbi.ROW_INDEX_NO_PAGE);
        final List<int[]> pages = new ArrayList<>();
        int r = 0;
        for (int i : rows.keySet()) {
            final int d = i >>> PAGE_BITS;
            if (dir[d] == NvAbi.ROW_INDEX_NO_PAGE) {
                dir[d] = pages.size();
                pages.add(new int[PAGE_LEN]);
            }
            pages.get(dir[d])[i & (PAGE_LEN - 1)] = ++r;
        }
        final int[] flat = new int[pages.size() * PAGE_LEN];
        for (int p = 0; p < pages.size(); p++) System.arraycopy(pages.get(p), 0, flat, p * PAGE_LEN, PAGE_LEN);
        return new int[][] {dir, flat};
    }
}
