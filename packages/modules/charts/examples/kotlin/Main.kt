package io.github.nativeview.examples.charts

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AxisFormat
import io.github.nativeview.hybrid.AxisScale
import io.github.nativeview.hybrid.ChartColorSlot
import io.github.nativeview.hybrid.ChartKind
import io.github.nativeview.hybrid.ChartPoint
import io.github.nativeview.hybrid.ChartSeries
import io.github.nativeview.hybrid.ChartSpec
import io.github.nativeview.hybrid.ChartTheme
import io.github.nativeview.hybrid.ChartsClient
import io.github.nativeview.hybrid.ChartsDirectConstants
import io.github.nativeview.hybrid.NormRect
import io.github.nativeview.hybrid.TreemapGroupInput
import io.github.nativeview.hybrid.TreemapGroupLayout
import io.github.nativeview.hybrid.TreemapLayout
import io.github.nativeview.hybrid.TreemapTileInput
import io.github.nativeview.hybrid.TreemapTileLayout
import io.github.nativeview.hybrid.TreemapWeighting

private class LocalChartsTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != ChartsDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val w = WireCodec.Writer()
        return when (methodId) {
            ChartsDirectConstants.METHOD_RENDER_STANDALONE_SVG_THEMED -> {
                val r = WireCodec.Reader(request)
                val spec = ChartSpec.decodeWire(r)
                r.readU32(); r.readF32(); r.readF32(); r.requireEnd()
                val title = spec.series.firstOrNull()?.name ?: "Chart"
                "<svg xmlns=\"http://www.w3.org/2000/svg\"><text>$title</text></svg>".toByteArray(Charsets.UTF_8)
            }
            ChartsDirectConstants.METHOD_LAYOUT_TREEMAP -> {
                val r = WireCodec.Reader(request)
                val gn = r.readU32()
                val groups = List(gn) { TreemapGroupInput.decodeWire(r) }
                val tn = r.readU32()
                val tiles = List(tn) { TreemapTileInput.decodeWire(r) }
                r.readU32(); r.readF32(); r.readF32(); r.requireEnd()
                val out = TreemapLayout(
                    groups = groups.map {
                        TreemapGroupLayout(
                            groupIdx = it.groupIdx,
                            rect = NormRect(0f, 0f, 1f, 1f),
                            headerRect = NormRect(0f, 0f, 1f, 0.1f),
                            contentRect = NormRect(0f, 0.1f, 1f, 0.9f),
                            colorSlot = it.colorSlot,
                            showHeader = true,
                            tileStart = 0,
                            tileEnd = tiles.size,
                        )
                    },
                    tiles = tiles.map {
                        TreemapTileLayout(
                            groupIdx = it.groupIdx,
                            itemIdx = it.itemIdx,
                            rect = NormRect(0f, 0.1f, 0.5f, 0.9f),
                            colorSlot = it.colorSlot,
                            hatched = it.hatched,
                            showLabel = true,
                            showDetail = true,
                        )
                    },
                )
                out.encodeWire(w)
                w.toByteArray()
            }
            ChartsDirectConstants.METHOD_FORMAT_AXIS_VALUE -> {
                val r = WireCodec.Reader(request)
                r.readF64(); r.readU32(); r.requireEnd()
                "2KB".toByteArray(Charsets.UTF_8)
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

fun main() {
    NvServiceRegistry.setDefaultTransport(LocalChartsTransport())

    // #region quickstart
    val charts = ChartsClient()

    val spec = ChartSpec(
        kind = ChartKind.Bar,
        horizontal = false,
        showGrid = true,
        showAxes = true,
        showLegend = true,
        yScale = AxisScale.Linear,
        yFormat = AxisFormat.Number,
        weighting = TreemapWeighting.Sqrt,
        yMin = null,
        yMax = null,
        xTitle = "",
        yTitle = "",
        xLabels = listOf("Q1", "Q2", "Q3", "Q4"),
        yLabels = emptyList(),
        series = listOf(
            ChartSeries(
                name = "Revenue",
                colorSlot = ChartColorSlot.Series0,
                areaFill = false,
                dashed = false,
                points = listOf(
                    ChartPoint(0f, 42f, ""),
                    ChartPoint(1f, 58f, ""),
                    ChartPoint(2f, 71f, ""),
                    ChartPoint(3f, 84f, ""),
                ),
            ),
        ),
        referenceLines = emptyList(),
        treemapGroups = emptyList(),
        heatmapCells = emptyList(),
    )

    val svg = charts.renderStandaloneSvgThemed(spec, ChartTheme.Dark, 640f, 320f)
    check(svg.startsWith("<svg ") && svg.contains("Revenue"))

    val treemap = charts.layoutTreemap(
        groups = listOf(TreemapGroupInput(0, ChartColorSlot.Series0, "Core")),
        items = listOf(TreemapTileInput(0, 0, 60f, ChartColorSlot.Series0, false, "runtime", "60 KB")),
        weighting = TreemapWeighting.Sqrt,
        refWidth = 640f,
        refHeight = 360f,
    )
    check(treemap.tiles.size == 1)

    val label = charts.formatAxisValue(2048.0, AxisFormat.Bytes)
    check(label == "2KB")
    // #endregion quickstart

    println("Kotlin ChartsClient example passed (${svg.length} B SVG)")
}
