package io.github.nativeview.modules.segmented_control;

import io.github.nativeview.host.OptionList;
import io.github.nativeview.host.OptionList.Option;
import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.segmented_control.generated.NvSegmentedControlPolicy;
import io.github.nativeview.modules.segmented_control.generated.NvSegmentedControlTables;

import java.nio.ByteBuffer;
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
    public static final OptionList.Spec OPTIONS_SPEC = new OptionList.Spec(
            NvSegmentedControlTables.SegmentedControl.OPTIONS_RESOURCE_KIND, MAX_SEGMENTS, MAX_SEGMENT_STR_BYTES);
    public static final int SEGMENT_OPTION_FLAG_DISABLED = OptionList.FLAG_DISABLED;
    public static final int SEGMENT_NONE = -1; // 0xFFFF_FFFF unsigned
    public static final float DISABLED_OPACITY =
            NvSegmentedControlPolicy.SEGMENTED_CONTROL_DISABLED_ALPHA_PCT / 100f;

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
        return measureLeaf(in, (int) labels[3], labels[0], Math.max(minHeight, labels[2] + innerInsetDp() * 2f), outWh);
    }

    /** Segment label font size of a measured leaf: the resolved size, else 13 dp. */
    public static float measureFontSizeDp(LeafMeasure.Input in) {
        return Float.isFinite(in.fontSize) && in.fontSize > 0f ? in.fontSize : 13f;
    }

    /** Strictly validates and decodes an {@code nv.res.segmented_options} LE word buffer. */
    public static List<Option> decodeOptions(ByteBuffer buf) {
        return OptionList.decode(buf, MAX_SEGMENTS, MAX_SEGMENT_STR_BYTES);
    }

    /** Convenience overload validating and decoding a byte array. */
    public static List<Option> decodeOptions(byte[] bytes) {
        if (bytes == null) return null;
        return decodeOptions(ByteBuffer.wrap(bytes));
    }

    /** Encodes {@code options} into canonical {@code nv.res.segmented_options} LE bytes. */
    public static byte[] encodeOptions(List<Option> options) {
        return OptionList.encode(options, MAX_SEGMENTS, MAX_SEGMENT_STR_BYTES);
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

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof SegmentedControlModel)) return false;
        final SegmentedControlModel m = (SegmentedControlModel) o;
        return optionsResourceId == m.optionsResourceId && selectedIndex == m.selectedIndex
                && disabled == m.disabled && hasTint == m.hasTint && tintRgba == m.tintRgba
                && label.equals(m.label);
    }

    @Override
    public int hashCode() {
        return Objects.hash(optionsResourceId, selectedIndex, disabled, label, hasTint, tintRgba);
    }
}
