package io.github.nativeview.modules.color_picker;

import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.color_picker.generated.NvColorPickerPolicy;
import io.github.nativeview.modules.color_picker.generated.NvColorPickerTables;

/**
 * Pure Java RGBA8888 / hex codec, alpha normalization, row decoder, and single-source
 * {@link NvColorPickerPolicy} helpers for {@code nv.color_picker}, shared by Android Views
 * and Jetpack Compose.
 */
public final class ColorPickerModel {
    public static final float HEX_LABEL_MIN_WIDTH_DP = 100f;
    public static final float DISABLED_OPACITY =
            NvColorPickerPolicy.COLOR_PICKER_DISABLED_ALPHA_PCT / 100f;

    /** Curated preset color swatches (packed engine RGBA8888) shared by native picker dialogs. */
    public static final int[] PRESET_SWATCHES = {
        0xFF2626DC, // #dc2626 red
        0xFF1673F9, // #f97316 orange
        0xFF08B3EA, // #eab308 yellow
        0xFF4AA316, // #16a34a green
        0xFF81B910, // #10b981 emerald
        0xFFE9A50E, // #0ea5e9 sky
        0xFFEB6325, // #2563eb blue
        0xFFE5464F, // #4f46e5 indigo
        0xFFED3A7C, // #7c3aed violet
        0xFF9948EC, // #ec4899 pink
        0xFF2A170F, // #0f172a slate-900
        0xFFFFFFFF, // #ffffff white
    };

    private static final char[] HEX_LOWER = "0123456789abcdef".toCharArray();

    private final int valueRgba;
    private final boolean supportsAlpha;
    private final boolean disabled;
    private final String label;
    private final boolean hasTint;
    private final int tintRgba;

    private ColorPickerModel(
            int valueRgba,
            boolean supportsAlpha,
            boolean disabled,
            String label,
            boolean hasTint,
            int tintRgba) {
        this.valueRgba = valueRgba;
        this.supportsAlpha = supportsAlpha;
        this.disabled = disabled;
        this.label = label;
        this.hasTint = hasTint;
        this.tintRgba = tintRgba;
    }

    /** Preserves alpha when {@code supportsAlpha} is true, else forces {@code 0xFF}. */
    public static int normalizeAlpha(int rgba, boolean supportsAlpha) {
        return supportsAlpha ? rgba : ((rgba & 0x00FFFFFF) | 0xFF000000);
    }

    /** Encodes color into {@code payload[0]}, clamping alpha to {@code 0xFF} when {@code !supportsAlpha}. */
    public static int encodeColorPayload(int rgba, boolean supportsAlpha) {
        return normalizeAlpha(rgba, supportsAlpha);
    }

    /** Formats {@code rgba} as lowercase {@code #rrggbb}. */
    public static String formatHexRgb(int rgba) {
        final char[] buf = new char[7];
        buf[0] = '#';
        writeHexByte(Rgba.r(rgba), buf, 1);
        writeHexByte(Rgba.g(rgba), buf, 3);
        writeHexByte(Rgba.b(rgba), buf, 5);
        return new String(buf);
    }

    /** Formats {@code rgba} as lowercase {@code #rrggbbaa}. */
    public static String formatHexRgba(int rgba) {
        final char[] buf = new char[9];
        buf[0] = '#';
        writeHexByte(Rgba.r(rgba), buf, 1);
        writeHexByte(Rgba.g(rgba), buf, 3);
        writeHexByte(Rgba.b(rgba), buf, 5);
        writeHexByte(Rgba.a(rgba), buf, 7);
        return new String(buf);
    }

    /** Formats {@code #rrggbbaa} when {@code supportsAlpha && alpha < 255}, else {@code #rrggbb}. */
    public static String formatPickerHex(int rgba, boolean supportsAlpha) {
        final int norm = normalizeAlpha(rgba, supportsAlpha);
        return (supportsAlpha && Rgba.a(norm) < 255) ? formatHexRgba(norm) : formatHexRgb(norm);
    }

    private static void writeHexByte(int v, char[] buf, int pos) {
        buf[pos] = HEX_LOWER[(v >>> 4) & 0xF];
        buf[pos + 1] = HEX_LOWER[v & 0xF];
    }

    public static float defaultWidthDp() {
        return (float) NvColorPickerPolicy.COLOR_PICKER_DEFAULT_WIDTH_PX;
    }

    public static float defaultHeightDp() {
        return (float) NvColorPickerPolicy.COLOR_PICKER_DEFAULT_HEIGHT_PX;
    }

    public static float cornerRadiusDp() {
        return (float) NvColorPickerPolicy.COLOR_PICKER_CORNER_RADIUS_PX;
    }

    public static float borderWidthDp() {
        return (float) NvColorPickerPolicy.COLOR_PICKER_BORDER_WIDTH_PX;
    }

    public static float checkerSizeDp() {
        return (float) NvColorPickerPolicy.COLOR_PICKER_CHECKER_SIZE_PX;
    }

    public static int borderRgba(boolean dark) {
        return (int) NvColorPickerPolicy.colorPickerBorderRgba(dark ? 1 : 0);
    }

    public static int borderRgba(boolean hasTint, int tintRgba, boolean dark) {
        return hasTint ? tintRgba : borderRgba(dark);
    }

    public static int surfaceRgba(boolean dark) {
        return (int) NvColorPickerPolicy.colorPickerSurfaceRgba(dark ? 1 : 0);
    }

    public static int textRgba(boolean dark) {
        return (int) NvColorPickerPolicy.colorPickerTextRgba(dark ? 1 : 0);
    }

    public static int checkerLightRgba(boolean dark) {
        return (int) NvColorPickerPolicy.colorPickerCheckerLightRgba(dark ? 1 : 0);
    }

    public static int checkerDarkRgba(boolean dark) {
        return (int) NvColorPickerPolicy.colorPickerCheckerDarkRgba(dark ? 1 : 0);
    }

    /** Resolves intrinsic leaf content-box size for standalone {@code nv.color_picker}. */
    public static boolean measureLeaf(LeafMeasure.Input in, float[] outWh) {
        return LeafMeasure.clampedBox(in, defaultWidthDp(), defaultHeightDp(), defaultWidthDp(), outWh);
    }

    /** Decodes the {@code nv.color_picker} row for {@code nodeIndex}, or {@code null}. */
    public static ColorPickerModel decode(SceneReader scene, TableReader table, int nodeIndex) {
        if (scene == null || table == null || nodeIndex <= 0) return null;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return null;
        final int valueRgba = table.color(row, NvColorPickerTables.ColorPicker.VALUE);
        final boolean supportsAlpha = table.bool(row, NvColorPickerTables.ColorPicker.SUPPORTS_ALPHA);
        final boolean disabled = table.bool(row, NvColorPickerTables.ColorPicker.DISABLED);
        final String label = scene.text(table, row, NvColorPickerTables.ColorPicker.LABEL);
        final boolean hasTint = table.isPresent(row, NvColorPickerTables.ColorPicker.TINT);
        final int tintRgba = hasTint ? table.color(row, NvColorPickerTables.ColorPicker.TINT) : 0;
        return new ColorPickerModel(
                valueRgba,
                supportsAlpha,
                disabled,
                label != null ? label : "",
                hasTint,
                tintRgba);
    }

    public int valueRgba() {
        return valueRgba;
    }

    public int effectiveValueRgba() {
        return normalizeAlpha(valueRgba, supportsAlpha);
    }

    public boolean supportsAlpha() {
        return supportsAlpha;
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
