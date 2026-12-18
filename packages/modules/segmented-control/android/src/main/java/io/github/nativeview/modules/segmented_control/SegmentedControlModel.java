package io.github.nativeview.modules.segmented_control;

import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.segmented_control.generated.NvSegmentedControlPolicy;
import io.github.nativeview.modules.segmented_control.generated.NvSegmentedControlTables;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.CharBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.CharsetDecoder;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Objects;

/**
 * Pure Java row decoder, strict {@code nv.res.segmented_options} flat-word codec, and
 * single-source {@link NvSegmentedControlPolicy} helpers for {@code nv.segmented_control},
 * shared by Android Views and Jetpack Compose.
 */
public final class SegmentedControlModel {
    public static final int MAX_SEGMENTS = 32;
    public static final int MAX_SEGMENT_STR_BYTES = 1024;
    public static final int SEGMENT_OPTION_FLAG_DISABLED = 1 << 0;
    public static final int SEGMENT_NONE = -1; // 0xFFFF_FFFF unsigned
    public static final float DISABLED_OPACITY =
            NvSegmentedControlPolicy.SEGMENTED_CONTROL_DISABLED_ALPHA_PCT / 100f;

    /** Immutable decoded entry from {@code nv.res.segmented_options}. */
    public static final class Option {
        private final String value;
        private final String label;
        private final boolean disabled;

        public Option(String value, String label, boolean disabled) {
            this.value = value != null ? value : "";
            this.label = label != null ? label : "";
            this.disabled = disabled;
        }

        public String value() {
            return value;
        }

        public String label() {
            return label;
        }

        public boolean disabled() {
            return disabled;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Option)) return false;
            final Option other = (Option) o;
            return disabled == other.disabled
                    && value.equals(other.value)
                    && label.equals(other.label);
        }

        @Override
        public int hashCode() {
            return Objects.hash(value, label, disabled);
        }
    }

    private final int optionsResourceId;
    private final int selectedIndex;
    private final boolean disabled;
    private final String label;
    private final boolean hasTint;
    private final int tintRgba;

    private SegmentedControlModel(
            int optionsResourceId,
            int selectedIndex,
            boolean disabled,
            String label,
            boolean hasTint,
            int tintRgba) {
        this.optionsResourceId = optionsResourceId;
        this.selectedIndex = selectedIndex;
        this.disabled = disabled;
        this.label = label;
        this.hasTint = hasTint;
        this.tintRgba = tintRgba;
    }

    /** Encodes a segment index ({@code < 0} -> {@link #SEGMENT_NONE}) into {@code payload[0]}. */
    public static int encodeSegmentIndex(int index) {
        return index >= 0 ? index : SEGMENT_NONE;
    }

    /** Decodes {@code payload[0]} into a zero-based segment index, or {@code -1} for none. */
    public static int decodeSegmentIndex(int word) {
        return word == SEGMENT_NONE || word < 0 ? -1 : word;
    }

    public static float defaultHeightDp() {
        return (float) NvSegmentedControlPolicy.SEGMENTED_CONTROL_DEFAULT_HEIGHT_PX;
    }

    public static float minSegmentWidthDp() {
        return (float) NvSegmentedControlPolicy.SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX;
    }

    public static float segmentPaddingXDp() {
        return (float) NvSegmentedControlPolicy.SEGMENTED_CONTROL_SEGMENT_PADDING_X_PX;
    }

    public static float outerRadiusDp() {
        return (float) NvSegmentedControlPolicy.SEGMENTED_CONTROL_OUTER_RADIUS_PX;
    }

    public static float pillRadiusDp() {
        return (float) NvSegmentedControlPolicy.SEGMENTED_CONTROL_PILL_RADIUS_PX;
    }

    public static float innerInsetDp() {
        return (float) NvSegmentedControlPolicy.SEGMENTED_CONTROL_INNER_INSET_PX;
    }

    public static int trackRgba(boolean dark) {
        return (int) NvSegmentedControlPolicy.segmentedControlTrackRgba(dark ? 1 : 0);
    }

    public static int pillRgba(boolean dark) {
        return (int) NvSegmentedControlPolicy.segmentedControlPillRgba(dark ? 1 : 0);
    }

    public static int borderRgba(boolean dark) {
        return (int) NvSegmentedControlPolicy.segmentedControlBorderRgba(dark ? 1 : 0);
    }

    public static int textRgba(boolean dark) {
        return (int) NvSegmentedControlPolicy.segmentedControlTextRgba(dark ? 1 : 0);
    }

    public static int accentRgba(boolean dark) {
        return (int) NvSegmentedControlPolicy.segmentedControlAccentRgba(dark ? 1 : 0);
    }

    /** Returns high-contrast dark (#0F172A) or white (#FFFFFF) text RGBA on {@code bgRgba}. */
    public static int contrastingTextRgba(int bgRgba) {
        return contrastingTextRgba(bgRgba, 0xFFFFFFFF);
    }

    /**
     * Returns high-contrast dark (#0F172A) or white (#FFFFFF) text RGBA after alpha-compositing
     * translucent {@code bgRgba} over {@code underRgba}.
     */
    public static int contrastingTextRgba(int bgRgba, int underRgba) {
        final int a = Rgba.a(bgRgba);
        final int inv = 255 - a;
        final int r = (Rgba.r(bgRgba) * a + Rgba.r(underRgba) * inv + 127) / 255;
        final int g = (Rgba.g(bgRgba) * a + Rgba.g(underRgba) * inv + 127) / 255;
        final int b = (Rgba.b(bgRgba) * a + Rgba.b(underRgba) * inv + 127) / 255;
        final int luma = (r * 299 + g * 587 + b * 114) / 1000;
        return luma >= 150 ? 0xFF2A170F : 0xFFFFFFFF;
    }

    /**
     * Resolves intrinsic leaf content-box size for {@code segmentCount} equal segments the widest
     * {@code widestLabelDp} wide ({@code segmentCount <= 0}: one empty segment). Mirrors C++
     * {@code nv::segmented_control::segment_widths}, {@code minHeight} tall (the native control's
     * height; the policy height by default).
     */
    public static boolean measureLeaf(
            LeafMeasure.Input in, int segmentCount, float widestLabelDp, float[] outWh) {
        return measureLeaf(in, segmentCount, widestLabelDp, defaultHeightDp(), outWh);
    }

    /** {@link #measureLeaf(LeafMeasure.Input, int, float, float[])} {@code minHeight} tall. */
    public static boolean measureLeaf(
            LeafMeasure.Input in, int segmentCount, float widestLabelDp, float minHeight, float[] outWh) {
        if (LeafMeasure.hasVisualChildren(in.flags)) return false;
        final int count = Math.max(1, Math.min(segmentCount > 0 ? segmentCount : 1, MAX_SEGMENTS));
        final float minSegW = minSegmentWidthDp();
        final float padX = segmentPaddingXDp();
        final float inset = innerInsetDp();
        final float maxSegW = segmentCount > 0 && Float.isFinite(widestLabelDp) && widestLabelDp > 0f
                ? Math.max(minSegW, (float) Math.ceil(widestLabelDp) + padX * 2f)
                : minSegW;
        final float preferredW = count * maxSegW + inset * 2f;
        final float minW = count * minSegW + inset * 2f;
        return LeafMeasure.clampedBox(in, preferredW, minHeight, minW, outWh);
    }

    /**
     * Resolves intrinsic leaf content-box size from the row's {@code sizing_labels} (every segment
     * label, one per line) measured by {@code textMeasurer} ({@code null}: minimum segment widths),
     * the same rule as Rust {@code SegmentedControlMeasureHook}.
     */
    public static boolean measureLeaf(NativeRuntime.TextMeasurer textMeasurer, LeafMeasure.Input in, float[] outWh) {
        return measureLeaf(textMeasurer, in, defaultHeightDp(), outWh);
    }

    /** {@link #measureLeaf(NativeRuntime.TextMeasurer, LeafMeasure.Input, float[])} {@code minHeight} tall. */
    public static boolean measureLeaf(
            NativeRuntime.TextMeasurer textMeasurer, LeafMeasure.Input in, float minHeight, float[] outWh) {
        final float fontSize = measureFontSizeDp(in);
        final int fontWeight = in.fontWeight > 0 ? in.fontWeight : 500;
        final float[] labels = new float[4];
        LeafMeasure.measureLines(textMeasurer,
                LeafMeasure.rowStr(in.rowWords, in.textSlab, NvSegmentedControlTables.SegmentedControl.SIZING_LABELS),
                fontSize, fontWeight, labels);
        return measureLeaf(in, (int) labels[3], labels[0], minHeight, outWh);
    }

    /** Segment label font size of a measured leaf: the resolved size, else 13 dp. */
    public static float measureFontSizeDp(LeafMeasure.Input in) {
        return Float.isFinite(in.fontSize) && in.fontSize > 0f ? in.fontSize : 13f;
    }

    /** Strictly validates and decodes an {@code nv.res.segmented_options} LE word buffer. */
    public static List<Option> decodeOptions(ByteBuffer buf) {
        if (buf == null) return null;
        final int rem = buf.remaining();
        if (rem < 4 || (rem & 3) != 0) return null;
        final ByteBuffer le = buf.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int base = le.position();
        final int totalWords = rem >>> 2;
        final int count = le.getInt(base);
        if (count < 0 || count > MAX_SEGMENTS) return null;
        if (count == 0) {
            return totalWords == 1 ? Collections.emptyList() : null;
        }
        final CharsetDecoder utf8 = StandardCharsets.UTF_8
                .newDecoder()
                .onMalformedInput(CodingErrorAction.REPORT)
                .onUnmappableCharacter(CodingErrorAction.REPORT);
        final List<Option> out = new ArrayList<>(count);
        int pos = 1;
        for (int i = 0; i < count; i++) {
            if (pos >= totalWords) return null;
            final int flags = le.getInt(base + (pos << 2));
            if ((flags & ~SEGMENT_OPTION_FLAG_DISABLED) != 0) return null;
            pos++;

            final String value = readStrWords(le, base, totalWords, pos, utf8);
            if (value == null) return null;
            final int vLen = le.getInt(base + (pos << 2));
            pos += 1 + ((vLen + 3) >>> 2);

            final String label = readStrWords(le, base, totalWords, pos, utf8);
            if (label == null) return null;
            final int lLen = le.getInt(base + (pos << 2));
            pos += 1 + ((lLen + 3) >>> 2);

            out.add(new Option(value, label, (flags & SEGMENT_OPTION_FLAG_DISABLED) != 0));
        }
        if (pos != totalWords) return null;
        return Collections.unmodifiableList(out);
    }

    /** Convenience overload validating and decoding a byte array. */
    public static List<Option> decodeOptions(byte[] bytes) {
        if (bytes == null) return null;
        return decodeOptions(ByteBuffer.wrap(bytes));
    }

    private static String readStrWords(
            ByteBuffer le, int base, int totalWords, int pos, CharsetDecoder utf8) {
        if (pos >= totalWords) return null;
        final int byteLen = le.getInt(base + (pos << 2));
        if (byteLen < 0 || byteLen > MAX_SEGMENT_STR_BYTES) return null;
        final int wordLen = (byteLen + 3) >>> 2;
        if (pos + 1 + wordLen > totalWords) return null;
        if (byteLen == 0) return "";
        final int startByte = base + ((pos + 1) << 2);
        final int tail = byteLen & 3;
        if (tail != 0) {
            final int lastWord = le.getInt(startByte + ((wordLen - 1) << 2));
            final int padMask = 0xFFFF_FFFF << (tail << 3);
            if ((lastWord & padMask) != 0) return null;
        }
        final ByteBuffer slice = le.duplicate();
        slice.position(startByte);
        slice.limit(startByte + byteLen);
        utf8.reset();
        try {
            final CharBuffer chars = utf8.decode(slice);
            return chars.toString();
        } catch (CharacterCodingException e) {
            return null;
        }
    }

    /** Encodes {@code options} into canonical {@code nv.res.segmented_options} LE bytes. */
    public static byte[] encodeOptions(List<Option> options) {
        if (options == null || options.size() > MAX_SEGMENTS) return null;
        final byte[][] vals = new byte[options.size()][];
        final byte[][] lbls = new byte[options.size()][];
        int totalWords = 1;
        for (int i = 0; i < options.size(); i++) {
            final Option o = options.get(i);
            final byte[] vb = o.value().getBytes(StandardCharsets.UTF_8);
            final byte[] lb = o.label().getBytes(StandardCharsets.UTF_8);
            if (vb.length > MAX_SEGMENT_STR_BYTES || lb.length > MAX_SEGMENT_STR_BYTES) return null;
            vals[i] = vb;
            lbls[i] = lb;
            totalWords += 1 + (1 + ((vb.length + 3) >>> 2)) + (1 + ((lb.length + 3) >>> 2));
        }
        final byte[] out = new byte[totalWords << 2];
        final ByteBuffer buf = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(options.size());
        for (int i = 0; i < options.size(); i++) {
            buf.putInt(options.get(i).disabled() ? SEGMENT_OPTION_FLAG_DISABLED : 0);
            putStrWords(buf, vals[i]);
            putStrWords(buf, lbls[i]);
        }
        return out;
    }

    private static void putStrWords(ByteBuffer buf, byte[] utf8) {
        buf.putInt(utf8.length);
        buf.put(utf8);
        final int pad = (4 - (utf8.length & 3)) & 3;
        for (int p = 0; p < pad; p++) {
            buf.put((byte) 0);
        }
    }

    /** Decodes the {@code nv.segmented_control} row for {@code nodeIndex}, or {@code null}. */
    public static SegmentedControlModel decode(SceneReader scene, TableReader table, int nodeIndex) {
        if (scene == null || table == null || nodeIndex <= 0) return null;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return null;
        final int optionsResId = table.u32(row, NvSegmentedControlTables.SegmentedControl.OPTIONS);
        final int selectedIndex = table.i32(row, NvSegmentedControlTables.SegmentedControl.SELECTED_INDEX);
        final boolean disabled = table.bool(row, NvSegmentedControlTables.SegmentedControl.DISABLED);
        final String label = scene.text(table, row, NvSegmentedControlTables.SegmentedControl.LABEL);
        final boolean hasTint = table.isPresent(row, NvSegmentedControlTables.SegmentedControl.TINT);
        final int tintRgba = hasTint ? table.color(row, NvSegmentedControlTables.SegmentedControl.TINT) : 0;
        return new SegmentedControlModel(
                optionsResId,
                selectedIndex,
                disabled,
                label != null ? label : "",
                hasTint,
                tintRgba);
    }

    public static boolean hasVisualChildren(SceneReader scene, int nodeIndex, TableReader layoutTable) {
        if (scene == null || nodeIndex <= 0) return false;
        final int count = scene.childCount(nodeIndex);
        for (int k = 0; k < count; k++) {
            final int childId = scene.childId(nodeIndex, k);
            final int childIdx = scene.resolve(childId);
            if (childIdx <= 0 || !scene.isLive(childIdx)) continue;
            if (isNonVisualChild(scene, childIdx, layoutTable)) continue;
            return true;
        }
        return false;
    }

    private static boolean isNonVisualChild(SceneReader scene, int childIdx, TableReader layoutTable) {
        if (scene.isInline(childIdx) || SceneSemantics.isHoisted(scene, childIdx)) return true;
        if (SceneSemantics.displayNone(scene, childIdx)) return true;
        if (layoutTable != null) {
            final int layoutRow = scene.rowOf(layoutTable, childIdx);
            if (layoutRow >= 0
                    && layoutTable.u32(layoutRow, NvTables.Layout.DISPLAY) == NvTables.Values.Display.NONE) {
                return true;
            }
        }
        return false;
    }

    public static boolean isExplicitZeroRadius(
            TableReader visual, int vr, boolean hasBg, boolean hasBorder, boolean hasOpacity) {
        if (visual == null || vr < 0) return false;
        final float r = SceneSemantics.finite(visual.f32(vr, NvTables.Visual.BORDER_RADIUS), 0f);
        if (r != 0f) return false;
        return !hasBg
                && visual.u32(vr, NvTables.Visual.BACKGROUND_FILL) == 0
                && !hasBorder
                && !hasOpacity
                && !visual.isPresent(vr, NvTables.Visual.Z_INDEX)
                && visual.u32(vr, NvTables.Visual.BOX_SHADOWS) == 0
                && SceneSemantics.finite(visual.f32(vr, NvTables.Visual.OUTLINE_WIDTH), 0f) <= 0f
                && visual.u32(vr, NvTables.Visual.VISIBILITY) == NvTables.Values.Visibility.INHERIT
                && visual.u32(vr, NvTables.Visual.OVERFLOW_X) == NvTables.Values.Overflow.VISIBLE
                && visual.u32(vr, NvTables.Visual.OVERFLOW_Y) == NvTables.Values.Overflow.VISIBLE
                && visual.u32(vr, NvTables.Visual.COLOR_SCHEME) == NvTables.Values.ColorSchemeHint.AUTO;
    }

    public int optionsResourceId() {
        return optionsResourceId;
    }

    public int selectedIndex() {
        return selectedIndex;
    }

    public boolean disabled() {
        return disabled;
    }

    public String label() {
        return label;
    }

    public boolean hasTint() {
        return hasTint;
    }

    public int tintRgba() {
        return tintRgba;
    }
}
