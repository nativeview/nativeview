package io.github.nativeview.modules.select;

import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.select.generated.NvSelectPolicy;
import io.github.nativeview.modules.select.generated.NvSelectTables;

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
 * Pure Java row decoder, strict {@code nv.res.select_options} flat-word codec, and single-source
 * {@link NvSelectPolicy} helpers for {@code nv.select}, shared by Android Views and Jetpack Compose.
 */
public final class SelectModel {
    public static final int MAX_SELECT_OPTIONS = 2048;
    public static final int MAX_SELECT_STR_BYTES = 1024;
    public static final int SELECT_OPTION_FLAG_DISABLED = 1 << 0;
    public static final int SELECT_NONE = -1; // 0xFFFF_FFFF unsigned
    public static final float DISABLED_OPACITY = NvSelectPolicy.SELECT_DISABLED_ALPHA_PCT / 100f;

    /** Immutable decoded entry from {@code nv.res.select_options}. */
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
        if (buf == null) return null;
        final int rem = buf.remaining();
        if (rem < 4 || (rem & 3) != 0) return null;
        final ByteBuffer le = buf.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int base = le.position();
        final int totalWords = rem >>> 2;
        final int count = le.getInt(base);
        if (count < 0 || count > MAX_SELECT_OPTIONS) return null;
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
            if ((flags & ~SELECT_OPTION_FLAG_DISABLED) != 0) return null;
            pos++;

            final String value = readStrWords(le, base, totalWords, pos, utf8);
            if (value == null) return null;
            final int vLen = le.getInt(base + (pos << 2));
            pos += 1 + ((vLen + 3) >>> 2);

            final String label = readStrWords(le, base, totalWords, pos, utf8);
            if (label == null) return null;
            final int lLen = le.getInt(base + (pos << 2));
            pos += 1 + ((lLen + 3) >>> 2);

            out.add(new Option(value, label, (flags & SELECT_OPTION_FLAG_DISABLED) != 0));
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
        if (byteLen < 0 || byteLen > MAX_SELECT_STR_BYTES) return null;
        final int wordLen = (byteLen + 3) >>> 2;
        if (pos + 1 + wordLen > totalWords) return null;
        if (byteLen == 0) return "";
        final int startByte = base + ((pos + 1) << 2);
        // Verify trailing padding bytes inside the final 32-bit word are zero.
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

    /** Encodes {@code options} into canonical {@code nv.res.select_options} little-endian bytes. */
    public static byte[] encodeOptions(List<Option> options) {
        if (options == null || options.size() > MAX_SELECT_OPTIONS) return null;
        final byte[][] vals = new byte[options.size()][];
        final byte[][] lbls = new byte[options.size()][];
        int totalWords = 1;
        for (int i = 0; i < options.size(); i++) {
            final Option o = options.get(i);
            final byte[] vb = o.value().getBytes(StandardCharsets.UTF_8);
            final byte[] lb = o.label().getBytes(StandardCharsets.UTF_8);
            if (vb.length > MAX_SELECT_STR_BYTES || lb.length > MAX_SELECT_STR_BYTES) return null;
            vals[i] = vb;
            lbls[i] = lb;
            totalWords += 1 + (1 + ((vb.length + 3) >>> 2)) + (1 + ((lb.length + 3) >>> 2));
        }
        final byte[] out = new byte[totalWords << 2];
        final ByteBuffer buf = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(options.size());
        for (int i = 0; i < options.size(); i++) {
            buf.putInt(options.get(i).disabled() ? SELECT_OPTION_FLAG_DISABLED : 0);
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

    /**
     * Returns {@code true} when {@code nodeIndex} owns at least one visual child that should defer
     * standalone select rendering, skipping inline, hoisted, and {@code display:none} children.
     */
    public static boolean hasVisualChildren(
            SceneReader scene, int nodeIndex, TableReader layoutTable) {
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

    private static boolean isNonVisualChild(
            SceneReader scene, int childIdx, TableReader layoutTable) {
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

    /** Detects an explicit {@code Visual.border_radius == 0} override without other visual chrome. */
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
                && visual.u32(vr, NvTables.Visual.OVERFLOW_Y) == NvTables.Values.Overflow.VISIBLE;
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
}
