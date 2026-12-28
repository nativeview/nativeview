package io.github.nativeview.charts.example

import io.github.nativeview.host.Xxh64
import io.github.nativeview.modules.charts.ChartModel
import io.github.nativeview.modules.charts.generated.NvChartSpec
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets
import java.util.Locale
import kotlin.math.max
import kotlin.math.roundToInt

/** Encoded `nv.res.chart_spec` payload paired with its datum/op telemetry. */
data class EncodedChartSpec(
    val bytes: ByteArray,
    val metrics: SpecMetrics,
)

/**
 * Encodes canonical XXH64-signed `nv.res.chart_spec` and 56-byte `nv.res.chart_palette` wire
 * payloads matching the Rust charts showcase across all 7 [ChartModel.Kind]s.
 */
object ShowcaseSpecs {

    /** Encodes a 14-word (56-byte) little-endian `nv.res.chart_palette` payload. */
    fun encodePalette(palette: ChartModel.Palette): ByteArray {
        val buf = ByteBuffer.allocate(ChartModel.Palette.BYTE_COUNT).order(ByteOrder.LITTLE_ENDIAN)
        buf.putInt(0, palette.bg)
        buf.putInt(4, palette.surface)
        buf.putInt(8, palette.grid)
        buf.putInt(12, palette.axis)
        buf.putInt(16, palette.text)
        buf.putInt(20, palette.textMuted)
        buf.putInt(24, palette.focus)
        buf.putInt(28, palette.threshold)
        buf.putInt(32, palette.colorRgba(ChartModel.ColorSlot.SERIES0))
        buf.putInt(36, palette.colorRgba(ChartModel.ColorSlot.SERIES1))
        buf.putInt(40, palette.colorRgba(ChartModel.ColorSlot.SERIES2))
        buf.putInt(44, palette.colorRgba(ChartModel.ColorSlot.SERIES3))
        buf.putInt(48, palette.colorRgba(ChartModel.ColorSlot.SERIES4))
        buf.putInt(52, palette.colorRgba(ChartModel.ColorSlot.SERIES5))
        return buf.array()
    }

    /** Deterministic strictly-positive multiplier for dataset perturbation revision [rev]. */
    private fun perturb(base: Float, rev: Int, salt: Int): Float {
        if (rev == 0) return base
        val phase = Math.floorMod(rev * 5 + salt * 3, 7)
        val factor = when (phase) {
            0 -> 0.62f
            1 -> 1.38f
            2 -> 0.78f
            3 -> 1.55f
            4 -> 0.85f
            5 -> 1.24f
            else -> 0.70f
        }
        return max(4f, (base * factor)).roundToInt().toFloat()
    }

    private fun perturbSeries(values: FloatArray, rev: Int, offset: Int): FloatArray =
        FloatArray(values.size) { i -> perturb(values[i], rev, offset + i) }

    /** Encodes the active `nv.res.chart_spec` for [key]. */
    fun encodeSpec(key: SpecKey): EncodedChartSpec {
        val b = SpecBuilder(key.kind.chartKind)
        val rev = key.revision
        when (key.kind) {
            ShowcaseKind.Line -> {
                val primary = perturbSeries(floatArrayOf(12f, 48f, 155f, 460f, 1020f, 1880f), rev, 0)
                val secondary = perturbSeries(floatArrayOf(8f, 26f, 88f, 240f, 620f, 1240f), rev, 11)
                b.flags = ChartModel.FLAG_SHOW_GRID or ChartModel.FLAG_SHOW_AXES or ChartModel.FLAG_SHOW_LEGEND
                b.yScale = key.yScale.axisScale
                b.yFormat = ChartModel.AxisFormat.NUMBER
                b.axisTitle(ChartModel.AXIS_X_TITLE, "Load Tier")
                b.axisTitle(ChartModel.AXIS_Y_TITLE, "Req/s")
                b.xLabels("T1", "T2", "T3", "T4", "T5", "T6")
                b.series(0, "Edge", ChartModel.ColorSlot.SERIES0, 0, primary)
                b.series(1, "Origin", ChartModel.ColorSlot.SERIES1, ChartModel.SERIES_FLAG_DASHED, secondary)
                b.yThreshold(500f, "SLA")
            }

            ShowcaseKind.Area -> {
                val inbound = perturbSeries(floatArrayOf(18f, 64f, 190f, 520f, 940f, 1480f), rev, 3)
                val cached = perturbSeries(floatArrayOf(10f, 36f, 110f, 290f, 540f, 880f), rev, 17)
                b.flags = ChartModel.FLAG_SHOW_GRID or ChartModel.FLAG_SHOW_AXES or ChartModel.FLAG_SHOW_LEGEND
                b.yScale = key.yScale.axisScale
                b.yFormat = ChartModel.AxisFormat.AUTO
                b.axisTitle(ChartModel.AXIS_X_TITLE, "Window")
                b.axisTitle(ChartModel.AXIS_Y_TITLE, "Ops")
                b.xLabels("00h", "04h", "08h", "12h", "16h", "20h")
                b.series(0, "Total", ChartModel.ColorSlot.SERIES0, ChartModel.SERIES_FLAG_AREA_FILL, inbound)
                b.series(1, "Cached", ChartModel.ColorSlot.SERIES3, ChartModel.SERIES_FLAG_AREA_FILL, cached)
                b.yThreshold(600f, "Target")
            }

            ShowcaseKind.Bar -> {
                val desktop = perturbSeries(floatArrayOf(24f, 120f, 380f, 890f, 1340f), rev, 5)
                val web = perturbSeries(floatArrayOf(16f, 84f, 260f, 640f, 1020f), rev, 19)
                b.flags = ChartModel.FLAG_SHOW_GRID or ChartModel.FLAG_SHOW_AXES or ChartModel.FLAG_SHOW_LEGEND
                b.yScale = key.yScale.axisScale
                b.yFormat = ChartModel.AxisFormat.NUMBER
                b.axisTitle(ChartModel.AXIS_X_TITLE, "Region")
                b.axisTitle(ChartModel.AXIS_Y_TITLE, "Sessions")
                b.xLabels("US-E", "US-W", "EU-C", "AP-N", "SA-E")
                b.series(0, "Skia", ChartModel.ColorSlot.SERIES0, 0, desktop)
                b.series(1, "Web", ChartModel.ColorSlot.SERIES2, 0, web)
                b.yThreshold(700f, "Cap")
            }

            ShowcaseKind.StackedBar -> {
                val layout = perturbSeries(floatArrayOf(18f, 42f, 95f, 210f, 440f), rev, 7)
                val paint = perturbSeries(floatArrayOf(28f, 68f, 140f, 320f, 520f), rev, 23)
                val commit = perturbSeries(floatArrayOf(14f, 32f, 74f, 150f, 260f), rev, 31)
                b.flags = ChartModel.FLAG_SHOW_GRID or ChartModel.FLAG_SHOW_AXES or ChartModel.FLAG_SHOW_LEGEND
                b.yScale = key.yScale.axisScale
                b.yFormat = ChartModel.AxisFormat.NUMBER
                b.axisTitle(ChartModel.AXIS_X_TITLE, "Batch")
                b.axisTitle(ChartModel.AXIS_Y_TITLE, "Units")
                b.xLabels("B1", "B2", "B3", "B4", "B5")
                b.series(0, "Layout", ChartModel.ColorSlot.SERIES0, 0, layout)
                b.series(1, "Paint", ChartModel.ColorSlot.SERIES1, 0, paint)
                b.series(2, "Commit", ChartModel.ColorSlot.SERIES4, 0, commit)
                b.yThreshold(500f, "Budget")
            }

            ShowcaseKind.Sparkline -> {
                val samples = perturbSeries(
                    floatArrayOf(
                        42f, 48f, 45f, 56f, 61f, 58f, 72f, 69f,
                        84f, 79f, 92f, 88f, 96f, 91f, 108f, 114f,
                    ),
                    rev,
                    9,
                )
                b.flags = 0
                b.series(0, "FPS", ChartModel.ColorSlot.SERIES1, ChartModel.SERIES_FLAG_AREA_FILL, samples)
            }

            ShowcaseKind.Treemap -> {
                b.flags = 0
                b.treemapGroup(0, ChartModel.ColorSlot.SERIES0, "Core")
                b.treemapTile(0, perturb(120f, rev, 1), ChartModel.ColorSlot.SERIES0, 0, "store")
                b.treemapTile(0, perturb(92f, rev, 2), ChartModel.ColorSlot.SERIES1, 0, "layout")
                b.treemapTile(0, perturb(58f, rev, 3), ChartModel.ColorSlot.SERIES5, ChartModel.TILE_FLAG_HATCHED, "abi")

                b.treemapGroup(1, ChartModel.ColorSlot.SERIES2, "Backends")
                b.treemapTile(1, perturb(145f, rev, 4), ChartModel.ColorSlot.SERIES2, 0, "skia")
                b.treemapTile(1, perturb(84f, rev, 5), ChartModel.ColorSlot.SERIES3, 0, "web")

                b.treemapGroup(2, ChartModel.ColorSlot.SERIES4, "Modules")
                b.treemapTile(2, perturb(76f, rev, 6), ChartModel.ColorSlot.SERIES4, 0, "charts")
                b.treemapTile(2, perturb(38f, rev, 7), ChartModel.ColorSlot.SERIES1, 0, "gauge")
            }

            ShowcaseKind.Heatmap -> {
                val rows = arrayOf("Line", "Bar", "Tree", "Heat")
                val cols = arrayOf("Skia", "Web", "Apple", "Qt", "GTK")
                val baseVals = arrayOf(
                    floatArrayOf(12f, 18f, 14f, 22f, 26f),
                    floatArrayOf(16f, 15f, 19f, 28f, 31f),
                    floatArrayOf(34f, 29f, 38f, 44f, 48f),
                    floatArrayOf(21f, 24f, 27f, 36f, 41f),
                )
                b.flags = 0
                b.axisTitle(ChartModel.AXIS_X_TITLE, "Host")
                b.axisTitle(ChartModel.AXIS_Y_TITLE, "Kind")
                b.xLabels(*cols)
                b.yLabels(*rows)
                for (r in baseVals.indices) {
                    for (c in baseVals[r].indices) {
                        val value = perturb(baseVals[r][c], rev, r * 5 + c)
                        val slot = when {
                            value < 20f -> ChartModel.ColorSlot.SERIES1
                            value < 32f -> ChartModel.ColorSlot.SERIES0
                            value < 44f -> ChartModel.ColorSlot.SERIES2
                            else -> ChartModel.ColorSlot.SERIES4
                        }
                        b.heatmapCell(r, c, value, slot, String.format(Locale.US, "%.0fms", value))
                    }
                }
            }

            ShowcaseKind.Pie, ShowcaseKind.Donut -> {
                b.flags = ChartModel.FLAG_SHOW_LEGEND
                val slices = perturbSeries(floatArrayOf(42f, 26f, 16f, 10f, 6f), rev, 13)
                b.series(0, "Split", ChartModel.ColorSlot.SERIES0, 0, slices)
            }

            ShowcaseKind.Composed -> {
                val orders = perturbSeries(floatArrayOf(120f, 185f, 210f, 260f), rev, 17)
                val conv = perturbSeries(floatArrayOf(14f, 22f, 27f, 35f), rev, 21)
                b.flags = ChartModel.FLAG_SHOW_GRID or ChartModel.FLAG_SHOW_AXES or ChartModel.FLAG_SHOW_LEGEND
                b.yScale = key.yScale.axisScale
                b.yFormat = ChartModel.AxisFormat.NUMBER
                b.xLabels("Q1", "Q2", "Q3", "Q4")
                b.series(0, "Orders", ChartModel.ColorSlot.SERIES0, 1 shl 4, orders)
                b.series(1, "Conv", ChartModel.ColorSlot.SERIES1, (3 shl 4) or ChartModel.SERIES_FLAG_SECONDARY_AXIS, conv)
            }
        }
        return b.finish()
    }

    private class SpecBuilder(private val kind: ChartModel.Kind) {
        var flags: Int = 0
        var yScale: ChartModel.AxisScale = ChartModel.AxisScale.LINEAR
        var yFormat: ChartModel.AxisFormat = ChartModel.AxisFormat.AUTO
        var weighting: ChartModel.TreemapWeighting = ChartModel.TreemapWeighting.SQRT
        var yMin: Float = 0f
        var yMax: Float = 0f

        private val ops = ArrayList<Int>(128)
        private var opCount = 0
        private var datumCount = 0

        fun axisTitle(axis: Int, title: String) {
            ops.add(NvChartSpec.OP_AXIS_LABEL)
            ops.add(axis)
            ops.add(0)
            appendString(title)
            opCount++
        }

        fun xLabels(vararg labels: String) {
            for (i in labels.indices) {
                ops.add(NvChartSpec.OP_AXIS_LABEL)
                ops.add(ChartModel.AXIS_X)
                ops.add(i)
                appendString(labels[i])
                opCount++
            }
        }

        fun yLabels(vararg labels: String) {
            for (i in labels.indices) {
                ops.add(NvChartSpec.OP_AXIS_LABEL)
                ops.add(ChartModel.AXIS_Y)
                ops.add(i)
                appendString(labels[i])
                opCount++
            }
        }

        fun series(
            seriesIdx: Int,
            name: String,
            slot: ChartModel.ColorSlot,
            seriesFlags: Int,
            ys: FloatArray,
        ) {
            ops.add(NvChartSpec.OP_SERIES_META)
            ops.add(seriesIdx)
            ops.add(slot.wireValue)
            ops.add(seriesFlags)
            appendString(name)
            opCount++
            for (i in ys.indices) {
                ops.add(NvChartSpec.OP_DATA_POINT)
                ops.add(seriesIdx)
                ops.add(java.lang.Float.floatToRawIntBits(i.toFloat()))
                ops.add(java.lang.Float.floatToRawIntBits(ys[i]))
                appendString("")
                opCount++
                datumCount++
            }
        }

        fun yThreshold(value: Float, label: String) {
            ops.add(NvChartSpec.OP_REFERENCE_LINE)
            ops.add(ChartModel.AXIS_Y)
            ops.add(java.lang.Float.floatToRawIntBits(value))
            ops.add(ChartModel.ColorSlot.THRESHOLD.wireValue)
            ops.add(ChartModel.REF_LINE_FLAG_DASHED)
            appendString(label)
            opCount++
        }

        fun treemapGroup(groupIdx: Int, slot: ChartModel.ColorSlot, label: String) {
            ops.add(NvChartSpec.OP_TREEMAP_GROUP)
            ops.add(groupIdx)
            ops.add(slot.wireValue)
            ops.add(0)
            appendString(label)
            opCount++
        }

        fun treemapTile(
            groupIdx: Int,
            weight: Float,
            slot: ChartModel.ColorSlot,
            tileFlags: Int,
            label: String,
        ) {
            ops.add(NvChartSpec.OP_TREEMAP_TILE)
            ops.add(groupIdx)
            ops.add(java.lang.Float.floatToRawIntBits(weight))
            ops.add(slot.wireValue)
            ops.add(tileFlags)
            appendString(label)
            appendString(String.format(Locale.US, "%.0f KB", weight))
            opCount++
            datumCount++
        }

        fun heatmapCell(row: Int, col: Int, value: Float, slot: ChartModel.ColorSlot, label: String) {
            ops.add(NvChartSpec.OP_HEATMAP_CELL)
            ops.add(row)
            ops.add(col)
            ops.add(java.lang.Float.floatToRawIntBits(value))
            ops.add(slot.wireValue)
            ops.add(0)
            appendString(label)
            opCount++
            datumCount++
        }

        private fun appendString(s: String) {
            val utf8 = s.toByteArray(StandardCharsets.UTF_8)
            ops.add(utf8.size)
            val padded = ((utf8.size + 3) ushr 2) shl 2
            var i = 0
            while (i < padded) {
                var w = 0
                for (b in 0 until 4) {
                    if (i + b < utf8.size) {
                        w = w or ((utf8[i + b].toInt() and 0xFF) shl (b * 8))
                    }
                }
                ops.add(w)
                i += 4
            }
        }

        fun finish(): EncodedChartSpec {
            val buf = ByteBuffer.allocate((10 + ops.size) * 4).order(ByteOrder.LITTLE_ENDIAN)
            buf.putInt(0, opCount)
            buf.putInt(12, kind.wireValue)
            buf.putInt(16, flags)
            buf.putInt(20, yScale.wireValue)
            buf.putInt(24, yFormat.wireValue)
            buf.putInt(28, weighting.wireValue)
            buf.putFloat(32, yMin)
            buf.putFloat(36, yMax)
            for (i in ops.indices) {
                buf.putInt(40 + i * 4, ops[i])
            }
            val bytes = buf.array()
            val hash = Xxh64.hash(bytes, 12, bytes.size - 12, 0L)
            buf.putInt(4, hash.toInt())
            buf.putInt(8, (hash ushr 32).toInt())
            return EncodedChartSpec(
                bytes = bytes,
                metrics = SpecMetrics(
                    datumCount = datumCount,
                    opCount = opCount,
                    byteCount = bytes.size,
                ),
            )
        }
    }
}
