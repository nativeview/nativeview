package io.github.nativeview.modules.charts;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import io.github.nativeview.host.Xxh64;
import io.github.nativeview.modules.charts.generated.NvChartSpec;
import java.io.File;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/**
 * Shared {@code testFixtures} builder for valid signed {@code nv.res.chart_spec} and
 * {@code nv.res.chart_palette} wire payloads used across Android Views, Compose, and pack tests.
 */
public final class ChartTestFixtures {
    private ChartTestFixtures() {}

    public static int packRgba(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
    }

    public static int f(float v) {
        return Float.floatToRawIntBits(v);
    }

    public static void appendStr(List<Integer> out, String s) {
        final byte[] utf8 = s.getBytes(StandardCharsets.UTF_8);
        out.add(utf8.length);
        final int padded = ((utf8.length + 3) >> 2) * 4;
        for (int i = 0; i < padded; i += 4) {
            int w = 0;
            for (int b = 0; b < 4; b++) {
                if (i + b < utf8.length) w |= (utf8[i + b] & 0xFF) << (b * 8);
            }
            out.add(w);
        }
    }

    /** Signs a chart spec payload with its canonical XXH64 content hash. */
    public static byte[] encodeSpec(
            int kind,
            int flags,
            int yScale,
            int yFormat,
            int weighting,
            float yMin,
            float yMax,
            int opCount,
            List<Integer> ops) {
        final ByteBuffer buf = ByteBuffer.allocate((10 + ops.size()) * 4).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(0, opCount);
        buf.putInt(12, kind);
        buf.putInt(16, flags);
        buf.putInt(20, yScale);
        buf.putInt(24, yFormat);
        buf.putInt(28, weighting);
        buf.putFloat(32, yMin);
        buf.putFloat(36, yMax);
        for (int i = 0; i < ops.size(); i++) {
            buf.putInt(40 + i * 4, ops.get(i));
        }
        final byte[] bytes = buf.array();
        final long hash = Xxh64.hash(bytes, 12, bytes.length - 12, 0L);
        buf.putInt(4, (int) hash);
        buf.putInt(8, (int) (hash >>> 32));
        return bytes;
    }

    /** Builds a representative valid spec for any of the 7 {@link ChartModel.Kind}s. */
    public static byte[] sampleSpec(ChartModel.Kind kind) {
        final List<Integer> ops = new ArrayList<>();
        int count = 0;
        if (kind == ChartModel.Kind.TREEMAP) {
            ops.add(NvChartSpec.OP_TREEMAP_GROUP); ops.add(0); ops.add(0); ops.add(0); appendStr(ops, "Core"); count++;
            ops.add(NvChartSpec.OP_TREEMAP_TILE); ops.add(0); ops.add(f(25f)); ops.add(ChartModel.ColorSlot.SERIES0.wireValue); ops.add(0); appendStr(ops, "charts"); appendStr(ops, "L2"); count++;
            ops.add(NvChartSpec.OP_TREEMAP_TILE); ops.add(0); ops.add(f(16f)); ops.add(ChartModel.ColorSlot.SERIES1.wireValue); ops.add(0); appendStr(ops, "gauge"); appendStr(ops, "L2"); count++;
        } else if (kind == ChartModel.Kind.HEATMAP) {
            ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(0); appendStr(ops, "C0"); count++;
            ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_Y); ops.add(0); appendStr(ops, "R0"); count++;
            ops.add(NvChartSpec.OP_HEATMAP_CELL); ops.add(0); ops.add(0); ops.add(f(2f)); ops.add(ChartModel.ColorSlot.SERIES0.wireValue); ops.add(0); appendStr(ops, "L2"); count++;
        } else if (kind == ChartModel.Kind.STACKED_BAR) {
            return stackedBarSpec();
        } else {
            ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(0); appendStr(ops, "Q1"); count++;
            ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(1); appendStr(ops, "Q2"); count++;
            ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(2); appendStr(ops, "Q3"); count++;
            final int seriesFlags = (kind == ChartModel.Kind.AREA) ? ChartModel.SERIES_FLAG_AREA_FILL : 0;
            ops.add(NvChartSpec.OP_SERIES_META); ops.add(0); ops.add(ChartModel.ColorSlot.SERIES0.wireValue); ops.add(seriesFlags); appendStr(ops, "S0"); count++;
            ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(0f)); ops.add(f(30f)); appendStr(ops, ""); count++;
            ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(1f)); ops.add(f(80f)); appendStr(ops, ""); count++;
            ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(2f)); ops.add(f(55f)); appendStr(ops, ""); count++;
        }
        final int flags = ChartModel.FLAG_SHOW_AXES | ChartModel.FLAG_SHOW_GRID;
        return encodeSpec(
                kind.wireValue,
                flags,
                ChartModel.AxisScale.LINEAR.wireValue,
                ChartModel.AxisFormat.AUTO.wireValue,
                ChartModel.TreemapWeighting.SQRT.wireValue,
                0f,
                0f,
                count,
                ops);
    }

    /** Multi-series {@code StackedBar} using distinct {@code SERIES0} and {@code SERIES1} slots. */
    public static byte[] stackedBarSpec() {
        final List<Integer> ops = new ArrayList<>();
        int count = 0;
        ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(0); appendStr(ops, "Q1"); count++;
        ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(1); appendStr(ops, "Q2"); count++;
        ops.add(NvChartSpec.OP_SERIES_META); ops.add(0); ops.add(ChartModel.ColorSlot.SERIES0.wireValue); ops.add(0); appendStr(ops, "A"); count++;
        ops.add(NvChartSpec.OP_SERIES_META); ops.add(1); ops.add(ChartModel.ColorSlot.SERIES1.wireValue); ops.add(0); appendStr(ops, "B"); count++;
        ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(0f)); ops.add(f(30f)); appendStr(ops, ""); count++;
        ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(1f)); ops.add(f(50f)); appendStr(ops, ""); count++;
        ops.add(NvChartSpec.OP_DATA_POINT); ops.add(1); ops.add(f(0f)); ops.add(f(40f)); appendStr(ops, ""); count++;
        ops.add(NvChartSpec.OP_DATA_POINT); ops.add(1); ops.add(f(1f)); ops.add(f(30f)); appendStr(ops, ""); count++;
        final int flags = ChartModel.FLAG_SHOW_AXES | ChartModel.FLAG_SHOW_GRID;
        return encodeSpec(
                ChartModel.Kind.STACKED_BAR.wireValue,
                flags,
                ChartModel.AxisScale.LINEAR.wireValue,
                ChartModel.AxisFormat.AUTO.wireValue,
                ChartModel.TreemapWeighting.SQRT.wireValue,
                0f,
                0f,
                count,
                ops);
    }

    /** Builds a {@code BAR} spec with custom flags, axis scale, optional forced yMin/yMax, and values. */
    public static byte[] barSpec(
            int flags, ChartModel.AxisScale yScale, float yMin, float yMax, float... ys) {
        final List<Integer> ops = new ArrayList<>();
        int count = 0;
        ops.add(NvChartSpec.OP_SERIES_META); ops.add(0); ops.add(ChartModel.ColorSlot.SERIES0.wireValue); ops.add(0); appendStr(ops, "S0"); count++;
        for (int i = 0; i < ys.length; i++) {
            ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(i); appendStr(ops, "C" + i); count++;
            ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(i)); ops.add(f(ys[i])); appendStr(ops, ""); count++;
        }
        return encodeSpec(
                ChartModel.Kind.BAR.wireValue,
                flags,
                yScale.wireValue,
                ChartModel.AxisFormat.NUMBER.wireValue,
                ChartModel.TreemapWeighting.SQRT.wireValue,
                yMin,
                yMax,
                count,
                ops);
    }

    /** Encodes a full 14-word palette with distinct background and series colors. */
    public static byte[] palette(int bgRgba, int series0Rgba, int series1Rgba) {
        return palette(bgRgba, series0Rgba, series1Rgba, series0Rgba);
    }

    /** Default {@link ChartModel.ColorSlot#SURFACE} RGBA written by {@link #palette}. */
    public static final int DEFAULT_SURFACE_RGBA = packRgba(36, 36, 44, 255);

    /** Encodes a full 14-word palette with distinct background, series, and focus colors. */
    public static byte[] palette(int bgRgba, int series0Rgba, int series1Rgba, int focusRgba) {
        final ByteBuffer buf = ByteBuffer.allocate(ChartModel.Palette.BYTE_COUNT).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(0, bgRgba);
        buf.putInt(4, DEFAULT_SURFACE_RGBA); // surface
        buf.putInt(8, packRgba(60, 60, 70, 255)); // grid
        buf.putInt(12, packRgba(120, 120, 130, 255)); // axis
        buf.putInt(16, packRgba(240, 240, 245, 255)); // text
        buf.putInt(20, packRgba(160, 160, 175, 255)); // textMuted
        buf.putInt(24, focusRgba); // focus
        buf.putInt(28, series1Rgba); // threshold
        buf.putInt(32, series0Rgba); // series0
        buf.putInt(36, series1Rgba); // series1
        for (int i = 10; i < ChartModel.Palette.WORD_COUNT; i++) {
            buf.putInt(i * 4, series0Rgba);
        }
        return buf.array();
    }

    /** Source-over blends an opaque {@code srcArgb} at {@code alpha} over opaque {@code dstArgb}. */
    public static int blendOver(int dstArgb, int srcArgb, float alpha) {
        final int a = Math.max(0, Math.min(255, Math.round(255f * alpha)));
        final int inv = 255 - a;
        final int r = (((srcArgb >>> 16) & 0xFF) * a + ((dstArgb >>> 16) & 0xFF) * inv + 127) / 255;
        final int g = (((srcArgb >>> 8) & 0xFF) * a + ((dstArgb >>> 8) & 0xFF) * inv + 127) / 255;
        final int b = ((srcArgb & 0xFF) * a + (dstArgb & 0xFF) * inv + 127) / 255;
        return 0xFF00_0000 | (r << 16) | (g << 8) | b;
    }

    /** Returns true when every RGB channel of {@code a} and {@code b} is within {@code tol}. */
    public static boolean argbNear(int a, int b, int tol) {
        return Math.abs(((a >>> 16) & 0xFF) - ((b >>> 16) & 0xFF)) <= tol
                && Math.abs(((a >>> 8) & 0xFF) - ((b >>> 8) & 0xFF)) <= tol
                && Math.abs((a & 0xFF) - (b & 0xFF)) <= tol;
    }

    /** Counts pixels inside {@code plot} matching {@code expectedArgb} (or any non-{@code bgArgb} when {@code expectedArgb == 0}). */
    public static int countPlotPixels(Bitmap bmp, ChartLayout.Rect plot, int bgArgb, int exactArgb) {
        return countPlotPixels(bmp, plot, bgArgb, exactArgb, 0);
    }

    /** Counts pixels inside {@code plot} within per-channel {@code tol} of {@code targetArgb} (or non-{@code bgArgb} when {@code targetArgb == 0}). */
    public static int countPlotPixels(Bitmap bmp, ChartLayout.Rect plot, int bgArgb, int targetArgb, int tol) {
        final int x0 = Math.max(0, (int) Math.floor(plot.x));
        final int y0 = Math.max(0, (int) Math.floor(plot.y));
        final int x1 = Math.min(bmp.getWidth(), (int) Math.ceil(plot.right()));
        final int y1 = Math.min(bmp.getHeight(), (int) Math.ceil(plot.bottom()));
        int count = 0;
        for (int y = y0; y < y1; y++) {
            for (int x = x0; x < x1; x++) {
                final int px = bmp.getPixel(x, y);
                if (targetArgb != 0 ? (tol == 0 ? px == targetArgb : argbNear(px, targetArgb, tol)) : px != bgArgb) {
                    count++;
                }
            }
        }
        return count;
    }

    public static final int PARITY_WIDTH = 160;
    public static final int PARITY_HEIGHT = 96;

    /** Canonical {@code ChartPalette::DEFAULT_DARK} wire bytes matching Rust/C++/Swift/Dart. */
    public static byte[] canonicalDarkPaletteBytes() {
        final ByteBuffer buf = ByteBuffer.allocate(ChartModel.Palette.BYTE_COUNT).order(ByteOrder.LITTLE_ENDIAN);
        final int[] words = {
            packRgba(0x09, 0x09, 0x0b, 0xff), // bg
            packRgba(0x18, 0x18, 0x1b, 0xff), // surface
            packRgba(0xfa, 0xfa, 0xfa, 0x24), // grid
            packRgba(0x52, 0x52, 0x5b, 0xff), // axis
            packRgba(0xf4, 0xf4, 0xf5, 0xff), // text
            packRgba(0xa1, 0xa1, 0xaa, 0xff), // textMuted
            packRgba(0x38, 0xbd, 0xf8, 0xff), // focus
            packRgba(0xf5, 0x9e, 0x0b, 0xff), // threshold
            packRgba(0x38, 0xbd, 0xf8, 0xff), // series0
            packRgba(0x34, 0xd3, 0x99, 0xff), // series1
            packRgba(0xfb, 0xbf, 0x24, 0xff), // series2
            packRgba(0xa7, 0x8b, 0xfa, 0xff), // series3
            packRgba(0xfb, 0x71, 0x85, 0xff), // series4
            packRgba(0x94, 0xa3, 0xb8, 0xff), // series5
        };
        for (int i = 0; i < words.length; i++) buf.putInt(i * 4, words[i]);
        return buf.array();
    }

    /** Canonical 160x96 {@code StackedBar} spec matching {@code nativeview_charts::parity}. */
    public static byte[] canonicalStackedBarSpec() {
        final List<Integer> ops = new ArrayList<>();
        ops.add(NvChartSpec.OP_SERIES_META); ops.add(0); ops.add(ChartModel.ColorSlot.SERIES0.wireValue); ops.add(0); appendStr(ops, "");
        ops.add(NvChartSpec.OP_SERIES_META); ops.add(1); ops.add(ChartModel.ColorSlot.SERIES1.wireValue); ops.add(0); appendStr(ops, "");
        ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(0f)); ops.add(f(40f)); appendStr(ops, "");
        ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(1f)); ops.add(f(20f)); appendStr(ops, "");
        ops.add(NvChartSpec.OP_DATA_POINT); ops.add(1); ops.add(f(0f)); ops.add(f(40f)); appendStr(ops, "");
        ops.add(NvChartSpec.OP_DATA_POINT); ops.add(1); ops.add(f(1f)); ops.add(f(60f)); appendStr(ops, "");
        ops.add(NvChartSpec.OP_REFERENCE_LINE); ops.add(ChartModel.AXIS_Y); ops.add(f(90f)); ops.add(ChartModel.ColorSlot.THRESHOLD.wireValue); ops.add(0); appendStr(ops, "");
        final int flags = ChartModel.FLAG_SHOW_GRID | ChartModel.FLAG_HAS_Y_MIN | ChartModel.FLAG_HAS_Y_MAX;
        return encodeSpec(ChartModel.Kind.STACKED_BAR.wireValue, flags, ChartModel.AxisScale.LINEAR.wireValue,
                ChartModel.AxisFormat.AUTO.wireValue, ChartModel.TreemapWeighting.SQRT.wireValue, 0f, 100f, 7, ops);
    }

    /** Canonical 160x96 {@code Area} spec matching {@code nativeview_charts::parity}. */
    public static byte[] canonicalAreaSpec() {
        final List<Integer> ops = new ArrayList<>();
        ops.add(NvChartSpec.OP_SERIES_META); ops.add(0); ops.add(ChartModel.ColorSlot.SERIES0.wireValue); ops.add(ChartModel.SERIES_FLAG_AREA_FILL); appendStr(ops, "");
        ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(0f)); ops.add(f(20f)); appendStr(ops, "");
        ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(1f)); ops.add(f(80f)); appendStr(ops, "");
        ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(2f)); ops.add(f(80f)); appendStr(ops, "");
        final int flags = ChartModel.FLAG_HAS_Y_MIN | ChartModel.FLAG_HAS_Y_MAX;
        return encodeSpec(ChartModel.Kind.AREA.wireValue, flags, ChartModel.AxisScale.LINEAR.wireValue,
                ChartModel.AxisFormat.AUTO.wireValue, ChartModel.TreemapWeighting.SQRT.wireValue, 0f, 100f, 4, ops);
    }

    /** Canonical 160x96 {@code Heatmap} spec matching {@code nativeview_charts::parity}. */
    public static byte[] canonicalHeatmapSpec() {
        final List<Integer> ops = new ArrayList<>();
        ops.add(NvChartSpec.OP_HEATMAP_CELL); ops.add(0); ops.add(0); ops.add(f(1f)); ops.add(ChartModel.ColorSlot.SERIES0.wireValue); ops.add(0); appendStr(ops, "");
        ops.add(NvChartSpec.OP_HEATMAP_CELL); ops.add(0); ops.add(1); ops.add(f(2f)); ops.add(ChartModel.ColorSlot.SERIES1.wireValue); ops.add(0); appendStr(ops, "");
        ops.add(NvChartSpec.OP_HEATMAP_CELL); ops.add(1); ops.add(0); ops.add(f(3f)); ops.add(ChartModel.ColorSlot.SERIES2.wireValue); ops.add(0); appendStr(ops, "");
        ops.add(NvChartSpec.OP_HEATMAP_CELL); ops.add(1); ops.add(1); ops.add(f(4f)); ops.add(ChartModel.ColorSlot.SERIES4.wireValue); ops.add(0); appendStr(ops, "");
        return encodeSpec(ChartModel.Kind.HEATMAP.wireValue, 0, ChartModel.AxisScale.LINEAR.wireValue,
                ChartModel.AxisFormat.AUTO.wireValue, ChartModel.TreemapWeighting.SQRT.wireValue, 0f, 0f, 4, ops);
    }

    private static void checkProbe(String chart, String label, Bitmap bmp, int x, int y, int expArgb, int tol) {
        final int got = bmp.getPixel(x, y);
        final int da = Math.abs(((got >>> 24) & 0xFF) - ((expArgb >>> 24) & 0xFF));
        final int dr = Math.abs(((got >>> 16) & 0xFF) - ((expArgb >>> 16) & 0xFF));
        final int dg = Math.abs(((got >>> 8) & 0xFF) - ((expArgb >>> 8) & 0xFF));
        final int db = Math.abs((got & 0xFF) - (expArgb & 0xFF));
        if (da > tol || dr > tol || dg > tol || db > tol) {
            throw new AssertionError(chart + " probe '" + label + "' at (" + x + "," + y + "): got 0x"
                    + Integer.toHexString(got) + " expected 0x" + Integer.toHexString(expArgb) + " +/-" + tol);
        }
    }

    /** Verifies probes and full-image pixel parity against Skia's blessed {@code <kind>_160x96.png}. */
    public static void verifyCanonicalChartParity(String kind, Bitmap bmp) {
        if (bmp.getWidth() != PARITY_WIDTH || bmp.getHeight() != PARITY_HEIGHT) {
            throw new AssertionError(kind + ": expected 160x96, got " + bmp.getWidth() + "x" + bmp.getHeight());
        }
        final int bg = 0xFF09090B;
        final int s0 = 0xFF38BDF8;
        final int s1 = 0xFF34D399;
        final int s2 = 0xFFFBBF24;
        final int s4 = 0xFFFB7185;
        final int th = 0xFFF59E0B;
        checkProbe(kind, "corner_transparent", bmp, 0, 0, 0x00000000, 4);
        checkProbe(kind, "top_bg_strip", bmp, 80, 4, bg, 4);
        if ("stacked_bar".equals(kind)) {
            checkProbe(kind, "sky_above_bars", bmp, 43, 15, bg, 4);
            checkProbe(kind, "cat0_series0", bmp, 43, 71, s0, 4);
            checkProbe(kind, "cat0_series1", bmp, 43, 41, s1, 4);
            checkProbe(kind, "cat1_series0", bmp, 110, 79, s0, 4);
            checkProbe(kind, "cat1_series1", bmp, 110, 49, s1, 4);
            checkProbe(kind, "inter_bar_bg", bmp, 77, 60, bg, 4);
            checkProbe(kind, "threshold_line", bmp, 110, 19, th, 4);
        } else if ("area".equals(kind)) {
            checkProbe(kind, "above_ramp_bg", bmp, 24, 20, bg, 4);
            checkProbe(kind, "flat_top_stroke", bmp, 110, 26, s0, 4);
            checkProbe(kind, "area_fill_interior", bmp, 110, 56, blendOver(bg, s0, 0.16f), 4);
            checkProbe(kind, "below_plot_bg", bmp, 110, 91, bg, 4);
        } else if ("heatmap".equals(kind)) {
            checkProbe(kind, "cell_0_0_series0", bmp, 45, 29, blendOver(bg, s0, 0.28f), 4);
            checkProbe(kind, "cell_0_1_series1", bmp, 114, 29, blendOver(bg, s1, 0.28f), 4);
            checkProbe(kind, "cell_1_0_series2", bmp, 45, 66, blendOver(bg, s2, 0.28f), 4);
            checkProbe(kind, "cell_1_1_series4", bmp, 114, 66, blendOver(bg, s4, 0.28f), 4);
            checkProbe(kind, "center_gap_bg", bmp, 79, 47, bg, 4);
        } else {
            throw new IllegalArgumentException("Unknown canonical chart kind: " + kind);
        }
        final File golden = findGoldenPng(kind + "_160x96.png");
        if (golden == null) {
            throw new AssertionError("Missing Skia golden PNG for " + kind + "_160x96.png");
        }
        final Bitmap ref = BitmapFactory.decodeFile(golden.getAbsolutePath());
        if (ref == null || ref.getWidth() != PARITY_WIDTH || ref.getHeight() != PARITY_HEIGHT) {
            throw new AssertionError("Failed decoding golden PNG: " + golden.getAbsolutePath());
        }
        int diffPx = 0, major = 0;
        long sumAbs = 0;
        final int total = PARITY_WIDTH * PARITY_HEIGHT;
        for (int y = 0; y < PARITY_HEIGHT; y++) {
            for (int x = 0; x < PARITY_WIDTH; x++) {
                final int a = bmp.getPixel(x, y);
                final int b = ref.getPixel(x, y);
                final int da = Math.abs(((a >>> 24) & 0xFF) - ((b >>> 24) & 0xFF));
                final int dr = Math.abs(((a >>> 16) & 0xFF) - ((b >>> 16) & 0xFF));
                final int dg = Math.abs(((a >>> 8) & 0xFF) - ((b >>> 8) & 0xFF));
                final int db = Math.abs((a & 0xFF) - (b & 0xFF));
                final int maxCh = Math.max(Math.max(da, dr), Math.max(dg, db));
                if (maxCh > 2) diffPx++;
                if (maxCh > 32) major++;
                sumAbs += da + dr + dg + db;
            }
        }
        final double diffRatio = (double) diffPx / total;
        final double meanAbs = (double) sumAbs / (total * 4.0);
        if (diffRatio > 0.04 || major > 128 || meanAbs > 2.0) {
            throw new AssertionError(kind + " Skia golden diff exceeded budget: diffRatio=" + diffRatio
                    + " (" + diffPx + "/" + total + "), major=" + major + ", meanAbs=" + meanAbs);
        }
    }

    private static File findGoldenPng(String filename) {
        File dir = new File(System.getProperty("user.dir", ".")).getAbsoluteFile();
        for (int i = 0; i < 6 && dir != null; i++) {
            final File direct = new File(dir, "skia/tests/goldens/" + filename);
            if (direct.isFile()) return direct;
            final File fromRoot = new File(dir, "packages/modules/charts/skia/tests/goldens/" + filename);
            if (fromRoot.isFile()) return fromRoot;
            dir = dir.getParentFile();
        }
        return null;
    }
}
