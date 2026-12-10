package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;

/**
 * Shared pure-JVM wire codec for {@code nv.res.box_shadows} flat slabs, bit-identical to
 * {@code nativeview_tables::BoxShadows}. Used by Android Views and Jetpack Compose hosts.
 */
public final class BoxShadows {
    public static final Key64 KIND = NvTables.Visual.BOX_SHADOWS_RESOURCE_KIND;
    public static final float SIGMA_PER_BLUR = 0.5f;
    public static final float MAX_BLUR = 256f;
    public static final float MAX_REACH = 4096f;
    private static final int MAX_ITEMS = 4096;
    private static final int STRIDE_WORDS = 6;

    /** One immutable box-shadow entry (`RGBA8888` color, dp lengths). */
    public static final class Entry {
        public final float offsetX;
        public final float offsetY;
        public final float blurRadius;
        public final float spreadRadius;
        public final int rgba;
        public final boolean inset;

        public Entry(float offsetX, float offsetY, float blurRadius, float spreadRadius, int rgba, boolean inset) {
            this.offsetX = clampReach(offsetX);
            this.offsetY = clampReach(offsetY);
            this.blurRadius = clampBlur(blurRadius);
            this.spreadRadius = clampReach(spreadRadius);
            this.rgba = rgba;
            this.inset = inset;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Entry)) return false;
            final Entry e = (Entry) o;
            return rgba == e.rgba
                    && inset == e.inset
                    && Float.floatToRawIntBits(offsetX) == Float.floatToRawIntBits(e.offsetX)
                    && Float.floatToRawIntBits(offsetY) == Float.floatToRawIntBits(e.offsetY)
                    && Float.floatToRawIntBits(blurRadius) == Float.floatToRawIntBits(e.blurRadius)
                    && Float.floatToRawIntBits(spreadRadius) == Float.floatToRawIntBits(e.spreadRadius);
        }

        @Override
        public int hashCode() {
            int h = rgba;
            h = 31 * h + (inset ? 1 : 0);
            h = 31 * h + Float.floatToRawIntBits(offsetX);
            h = 31 * h + Float.floatToRawIntBits(offsetY);
            h = 31 * h + Float.floatToRawIntBits(blurRadius);
            return 31 * h + Float.floatToRawIntBits(spreadRadius);
        }
    }

    private final Entry[] entries;
    public final boolean hasOuter;
    public final boolean hasInset;

    public BoxShadows(Entry[] entries) {
        this.entries = entries.clone();
        boolean outer = false;
        boolean ins = false;
        for (Entry e : this.entries) {
            if (Rgba.a(e.rgba) == 0) continue;
            if (e.inset) ins = true;
            else outer = true;
        }
        this.hasOuter = outer;
        this.hasInset = ins;
    }

    public int count() { return entries.length; }
    public boolean isEmpty() { return entries.length == 0; }
    public Entry get(int index) { return entries[index]; }

    /** Strictly decodes canonical {@code nv.res.box_shadows} little-endian words, or {@code null}. */
    public static BoxShadows decode(ByteBuffer raw) {
        if (raw == null) return null;
        final ByteBuffer buf = raw.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int rem = buf.remaining();
        if ((rem & 3) != 0 || rem < 4) return null;
        final int count = buf.getInt();
        if (count < 0 || count > MAX_ITEMS || rem != (1 + count * STRIDE_WORDS) * 4) return null;
        final Entry[] out = new Entry[count];
        for (int i = 0; i < count; i++) {
            final float ox = buf.getFloat();
            final float oy = buf.getFloat();
            final float blur = buf.getFloat();
            final float spread = buf.getFloat();
            final int rgba = buf.getInt();
            final int insetRaw = buf.getInt();
            if (!Float.isFinite(ox) || !Float.isFinite(oy) || !Float.isFinite(blur)
                    || blur < 0f || !Float.isFinite(spread) || insetRaw < 0 || insetRaw > 1) {
                return null;
            }
            out[i] = new Entry(ox, oy, blur, spread, rgba, insetRaw != 0);
        }
        return out.length == 0 ? null : new BoxShadows(out);
    }

    /** Encodes entries into canonical {@code nv.res.box_shadows} little-endian words. */
    public static byte[] encode(Entry... items) {
        final int n = items == null ? 0 : items.length;
        final ByteBuffer buf = ByteBuffer.allocate((1 + n * STRIDE_WORDS) * 4).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(n);
        if (items != null) {
            for (Entry e : items) {
                buf.putFloat(e.offsetX)
                        .putFloat(e.offsetY)
                        .putFloat(e.blurRadius)
                        .putFloat(e.spreadRadius)
                        .putInt(e.rgba)
                        .putInt(e.inset ? 1 : 0);
            }
        }
        return buf.array();
    }

    private static float clampReach(float v) {
        return Float.isFinite(v) ? Math.max(-MAX_REACH, Math.min(MAX_REACH, v)) : 0f;
    }

    private static float clampBlur(float v) {
        return Float.isFinite(v) ? Math.max(0f, Math.min(MAX_BLUR, v)) : 0f;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof BoxShadows)) return false;
        return Arrays.equals(entries, ((BoxShadows) o).entries);
    }

    @Override
    public int hashCode() {
        return Arrays.hashCode(entries);
    }
}
