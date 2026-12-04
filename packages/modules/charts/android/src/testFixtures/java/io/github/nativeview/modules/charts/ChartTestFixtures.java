package io.github.nativeview.modules.charts;

import android.graphics.Bitmap;
import io.github.nativeview.host.Xxh64;
import io.github.nativeview.modules.charts.generated.NvChartSpec;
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
}
