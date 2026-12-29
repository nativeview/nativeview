package io.github.nativeview.modules.select;

import io.github.nativeview.host.OptionList;
import io.github.nativeview.host.OptionList.Option;
import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.modules.select.generated.NvSelectPolicy;
import io.github.nativeview.modules.select.generated.NvSelectTables;

import java.nio.ByteBuffer;
import java.util.List;
import java.util.Objects;

/**
 * Pure Java row decoder, strict {@code nv.res.select_options} flat-word codec, and single-source
 * {@link NvSelectPolicy} helpers for {@code nv.select}, shared by Android Views and Jetpack Compose.
 */
public final class SelectModel {
    public static final int MAX_SELECT_OPTIONS = 2048;
    public static final int MAX_SELECT_STR_BYTES = 1024;
    public static final OptionList.Spec OPTIONS_SPEC = new OptionList.Spec(
            NvSelectTables.Select.OPTIONS_RESOURCE_KIND, MAX_SELECT_OPTIONS, MAX_SELECT_STR_BYTES);
    public static final int SELECT_OPTION_FLAG_DISABLED = OptionList.FLAG_DISABLED;
    public static final int SELECT_NONE = -1; // 0xFFFF_FFFF unsigned
    public static final float DISABLED_OPACITY = NvSelectPolicy.SELECT_DISABLED_ALPHA_PCT / 100f;

    private final int optionsResourceId;
    private final int selectedIndex;
    private final String placeholder;
    private final boolean disabled;
    private final String label;
    private final boolean hasTint;
    private final int tintRgba;

    private SelectModel(
            int optionsResourceId,
            int selectedIndex,
            String placeholder,
            boolean disabled,
            String label,
            boolean hasTint,
            int tintRgba) {
        this.optionsResourceId = optionsResourceId;
        this.selectedIndex = selectedIndex;
        this.placeholder = placeholder;
        this.disabled = disabled;
        this.label = label;
        this.hasTint = hasTint;
        this.tintRgba = tintRgba;
    }

    /** Encodes an option index ({@code < 0} → {@link #SELECT_NONE}) into a {@code payload[0]} word. */
    public static int encodeSelectIndex(int index) {
        return index >= 0 ? index : SELECT_NONE;
    }

    /** Decodes a {@code payload[0]} word back into a zero-based option index, or {@code -1} for none. */
    public static int decodeSelectIndex(int word) {
        return word == SELECT_NONE || word < 0 ? -1 : word;
    }

    /** Default trigger height in logical dp from generated {@link NvSelectPolicy}. */
    public static float defaultHeightDp() {
        return (float) NvSelectPolicy.SELECT_DEFAULT_HEIGHT_PX;
    }

    /** Minimum trigger width in logical dp from generated {@link NvSelectPolicy}. */
    public static float minWidthDp() {
        return (float) NvSelectPolicy.SELECT_MIN_WIDTH_PX;
    }

    /** Default corner radius in logical dp from generated {@link NvSelectPolicy}. */
    public static float defaultCornerRadiusDp() {
        return (float) NvSelectPolicy.SELECT_CORNER_RADIUS_PX;
    }

    /** Default horizontal content padding in logical dp from generated {@link NvSelectPolicy}. */
    public static float defaultPaddingXDp() {
        return (float) NvSelectPolicy.SELECT_PADDING_X_PX;
    }

    /** Default trailing chevron size in logical dp from generated {@link NvSelectPolicy}. */
    public static float defaultChevronSizeDp() {
        return (float) NvSelectPolicy.SELECT_CHEVRON_SIZE_PX;
    }

    /** Gap between the trigger label and the chevron in logical dp from generated {@link NvSelectPolicy}. */
    public static float defaultChevronGapDp() {
        return (float) NvSelectPolicy.SELECT_CHEVRON_GAP_PX;
    }

    /** Trigger label font size in logical dp when not authored, from generated {@link NvSelectPolicy}. */
    public static float defaultFontSizeDp() {
        return (float) NvSelectPolicy.SELECT_FONT_SIZE_PX;
    }

    /**
     * Preferred border-box trigger width for a label {@code textWidth} wide: the label, chevron, gap
     * and default padding (topped up past explicit {@code paddingX}), plus explicit padding and
     * border, floored at {@link #minWidthDp()}. Mirrors Rust {@code select_preferred_width}.
     */
    public static float preferredTriggerWidthDp(float textWidth, float paddingX, float borderWidth) {
        final float toppedUpPadding = Math.max(0f, defaultPaddingXDp() * 2f - paddingX);
        final float chrome = defaultChevronSizeDp() + defaultChevronGapDp() + toppedUpPadding;
        return Math.max(Math.max(0f, textWidth) + chrome + paddingX + borderWidth * 2f, minWidthDp());
    }

    /** Default trigger background RGBA word from generated {@link NvSelectPolicy}. */
    public static int defaultBgRgba() {
        return (int) NvSelectPolicy.SELECT_BG_RGBA;
    }

    /** Scheme-aware default trigger background RGBA word from generated {@link NvSelectPolicy}. */
    public static int defaultBgRgba(boolean dark) {
        return (int) (dark ? NvSelectPolicy.SELECT_DARK_BG_RGBA : NvSelectPolicy.SELECT_BG_RGBA);
    }

    /** Default trigger border stroke RGBA word from generated {@link NvSelectPolicy}. */
    public static int defaultBorderRgba() {
        return (int) NvSelectPolicy.SELECT_BORDER_RGBA;
    }

    /** Scheme-aware default trigger border stroke RGBA word from generated {@link NvSelectPolicy}. */
    public static int defaultBorderRgba(boolean dark) {
        return (int) (dark ? NvSelectPolicy.SELECT_DARK_BORDER_RGBA : NvSelectPolicy.SELECT_BORDER_RGBA);
    }

    /** Default selected text RGBA word from generated {@link NvSelectPolicy}. */
    public static int defaultTextRgba() {
        return (int) NvSelectPolicy.SELECT_TEXT_RGBA;
    }

    /** Scheme-aware default selected text RGBA word from generated {@link NvSelectPolicy}. */
    public static int defaultTextRgba(boolean dark) {
        return (int) (dark ? NvSelectPolicy.SELECT_DARK_TEXT_RGBA : NvSelectPolicy.SELECT_TEXT_RGBA);
    }

    /** Default placeholder text RGBA word from generated {@link NvSelectPolicy}. */
    public static int defaultPlaceholderRgba() {
        return (int) NvSelectPolicy.SELECT_PLACEHOLDER_RGBA;
    }

    /** Scheme-aware default placeholder text RGBA word from generated {@link NvSelectPolicy}. */
    public static int defaultPlaceholderRgba(boolean dark) {
        return (int) (dark ? NvSelectPolicy.SELECT_DARK_PLACEHOLDER_RGBA : NvSelectPolicy.SELECT_PLACEHOLDER_RGBA);
    }

    /** Maximum popup corner radius in logical dp from generated {@link NvSelectPolicy}. */
    public static float popupMaxRadiusDp() {
        return (float) NvSelectPolicy.SELECT_POPUP_MAX_RADIUS_PX;
    }

    /** Default accent tint RGBA word from generated {@link NvSelectPolicy}. */
    public static int defaultTintRgba() {
        return (int) NvSelectPolicy.SELECT_TINT_RGBA;
    }

    /** Resolved border RGBA word preferring explicit {@code tint} over {@link NvSelectPolicy}. */
    public static int borderRgba(boolean hasTint, int tintRgba) {
        return hasTint ? tintRgba : defaultBorderRgba();
    }

    /** Scheme-aware border RGBA word preferring explicit {@code tint} over {@link NvSelectPolicy}. */
    public static int borderRgba(boolean hasTint, int tintRgba, boolean dark) {
        return hasTint ? tintRgba : defaultBorderRgba(dark);
    }

    /**
     * Resolves an always-opaque popup surface RGBA word: composites translucent {@code visBg}
     * over a dark/light surface chosen from {@code dark} (or light text luminance when {@code visBg}
     * is translucent), and returns the scheme-aware default surface when {@code visBg} is unset.
     */
    public static int popupBgRgba(int visBg, boolean dark, int resolvedTextRgba) {
        final int a = Rgba.a(visBg);
        if (a >= 255) return visBg;
        if (a <= 0) return defaultBgRgba(dark);
        final boolean darkBase = dark || Rgba.luma(resolvedTextRgba) > 128;
        return Rgba.compositeOverOpaque(visBg, defaultBgRgba(darkBase));
    }

    /**
     * Resolves intrinsic leaf content-box size for standalone {@code nv.select}: the trigger fits the
     * widest of its option labels ({@code sizing_labels}), and its placeholder while unselected, measured by
     * {@code textMeasurer} (may be {@code null}: chrome and floor only), the same rule as Rust
     * {@code SelectMeasureHook}, at least {@code minHeight} tall (the native trigger's height; the
     * policy height by default).
     */
    public static boolean measureLeaf(NativeRuntime.TextMeasurer textMeasurer, LeafMeasure.Input in, float[] outWh) {
        return measureLeaf(textMeasurer, in, defaultHeightDp(), outWh);
    }

    /** Trigger label font size of a measured leaf: the authored size, else the policy default. */
    public static float measureFontSizeDp(LeafMeasure.Input in) {
        return (in.flags & NvRuntimeAbi.LEAF_MEASURE_FONT_SIZE_EXPLICIT) != 0
                        && Float.isFinite(in.fontSize) && in.fontSize > 0f
                ? in.fontSize
                : defaultFontSizeDp();
    }

    /**
     * Whether a measured trigger shows (and so is sized by) its placeholder: no valid selection
     * among its {@code optionCount} {@code sizing_labels} lines.
     */
    public static boolean showsPlaceholder(LeafMeasure.Input in, int optionCount) {
        final int selected = LeafMeasure.rowBits(in.rowWords, NvSelectTables.Select.SELECTED_INDEX, -1);
        return selected < 0 || selected >= optionCount;
    }

    /** {@link #measureLeaf(NativeRuntime.TextMeasurer, LeafMeasure.Input, float[])} at least {@code minHeight} tall. */
    public static boolean measureLeaf(
            NativeRuntime.TextMeasurer textMeasurer, LeafMeasure.Input in, float minHeight, float[] outWh) {
        if (LeafMeasure.hasVisualChildren(in.flags)) return false;
        final float fontSize = measureFontSizeDp(in);
        final int fontWeight = (in.flags & NvRuntimeAbi.LEAF_MEASURE_FONT_WEIGHT_EXPLICIT) != 0 && in.fontWeight > 0
                ? in.fontWeight
                : 400;
        final float[] labels = new float[4];
        final float[] placeholder = new float[4];
        LeafMeasure.measureLines(textMeasurer,
                LeafMeasure.rowStr(in.rowWords, in.textSlab, NvSelectTables.Select.SIZING_LABELS),
                fontSize, fontWeight, labels);
        if (showsPlaceholder(in, (int) labels[3])) {
            LeafMeasure.measureLines(textMeasurer,
                    LeafMeasure.rowStr(in.rowWords, in.textSlab, NvSelectTables.Select.PLACEHOLDER),
                    fontSize, fontWeight, placeholder);
        }
        final float textW = Math.max(labels[0], placeholder[0]);
        final float textH = Math.max(labels[2], placeholder[2]);
        final float paddingX = LeafMeasure.clampNonNeg(in.paddingX);
        final float borderWidth = LeafMeasure.clampNonNeg(in.borderWidth);
        final float insetY = LeafMeasure.clampNonNeg(in.paddingY) + borderWidth * 2f;
        return LeafMeasure.clampedBox(
                in,
                preferredTriggerWidthDp(textW, paddingX, borderWidth),
                Math.max(minHeight, textH + insetY),
                minWidthDp(),
                outWh);
    }

    /**
     * Strictly validates and decodes an {@code nv.res.select_options} little-endian word buffer
     * matching {@code SelectOptions::validate}, returning an unmodifiable option list or
     * {@code null} when malformed.
     */
    public static List<Option> decodeOptions(ByteBuffer buf) {
        return OptionList.decode(buf, MAX_SELECT_OPTIONS, MAX_SELECT_STR_BYTES);
    }

    /** Convenience overload validating and decoding a byte array. */
    public static List<Option> decodeOptions(byte[] bytes) {
        if (bytes == null) return null;
        return decodeOptions(ByteBuffer.wrap(bytes));
    }

    /** Encodes {@code options} into canonical {@code nv.res.select_options} little-endian bytes. */
    public static byte[] encodeOptions(List<Option> options) {
        return OptionList.encode(options, MAX_SELECT_OPTIONS, MAX_SELECT_STR_BYTES);
    }

    /** Decodes the {@code nv.select} row for {@code nodeIndex}, or {@code null} if absent. */
    public static SelectModel decode(SceneReader scene, TableReader table, int nodeIndex) {
        if (scene == null || table == null || nodeIndex <= 0) return null;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return null;
        final int optionsResId = table.u32(row, NvSelectTables.Select.OPTIONS);
        final int selectedIndex = table.i32(row, NvSelectTables.Select.SELECTED_INDEX);
        final String placeholder = scene.text(table, row, NvSelectTables.Select.PLACEHOLDER);
        final boolean disabled = table.bool(row, NvSelectTables.Select.DISABLED);
        final String label = scene.text(table, row, NvSelectTables.Select.LABEL);
        final boolean hasTint = table.isPresent(row, NvSelectTables.Select.TINT);
        final int tintRgba = hasTint ? table.color(row, NvSelectTables.Select.TINT) : 0;
        return new SelectModel(
                optionsResId,
                selectedIndex,
                placeholder != null ? placeholder : "",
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

    public String placeholder() {
        return placeholder;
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
        if (!(o instanceof SelectModel)) return false;
        final SelectModel m = (SelectModel) o;
        return optionsResourceId == m.optionsResourceId && selectedIndex == m.selectedIndex
                && disabled == m.disabled && hasTint == m.hasTint && tintRgba == m.tintRgba
                && placeholder.equals(m.placeholder) && label.equals(m.label);
    }

    @Override
    public int hashCode() {
        return Objects.hash(optionsResourceId, selectedIndex, placeholder, disabled, label, hasTint, tintRgba);
    }
}
