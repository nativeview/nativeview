package io.github.nativeview.modules.charts

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AxisFormat
import io.github.nativeview.hybrid.AxisScale
import io.github.nativeview.hybrid.ChartAxis
import io.github.nativeview.hybrid.ChartColorSlot
import io.github.nativeview.hybrid.ChartHeatmapCell
import io.github.nativeview.hybrid.ChartKind
import io.github.nativeview.hybrid.ChartPoint
import io.github.nativeview.hybrid.ChartReferenceLine
import io.github.nativeview.hybrid.ChartSelection
import io.github.nativeview.hybrid.ChartSeries
import io.github.nativeview.hybrid.ChartSeriesKind
import io.github.nativeview.hybrid.ChartSpec
import io.github.nativeview.hybrid.ChartTheme
import io.github.nativeview.hybrid.ChartTreemapGroup
import io.github.nativeview.hybrid.ChartTreemapItem
import io.github.nativeview.hybrid.ChartYAxis
import io.github.nativeview.hybrid.ChartsClient
import io.github.nativeview.hybrid.ChartsDirectConstants
import io.github.nativeview.hybrid.NormRect
import io.github.nativeview.hybrid.TileLabelVisibility
import io.github.nativeview.hybrid.TreemapGroupInput
import io.github.nativeview.hybrid.TreemapGroupLayout
import io.github.nativeview.hybrid.TreemapLayout
import io.github.nativeview.hybrid.TreemapTileInput
import io.github.nativeview.hybrid.TreemapTileLayout
import io.github.nativeview.hybrid.TreemapWeighting
import io.github.nativeview.hybrid.WebSvgOptions
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import java.io.File

private fun findRepoRoot(): File? {
    var cur: File? = File(System.getProperty("user.dir") ?: ".").canonicalFile
    while (cur != null) {
        if (File(cur, "Cargo.lock").isFile) return cur
        cur = cur.parentFile
    }
    return null
}

private fun dylibName(stem: String): String {
    val os = (System.getProperty("os.name") ?: "").lowercase()
    return when {
        os.contains("win") -> "$stem.dll"
        os.contains("mac") -> "lib$stem.dylib"
        else -> "lib$stem.so"
    }
}

private fun sampleBarSpec(): ChartSpec = ChartSpec(
    kind = ChartKind.Bar,
    horizontal = false,
    showGrid = true,
    showAxes = true,
    showLegend = true,
    showBarLabels = false,
    showCrosshair = false,
    yScale = AxisScale.Linear,
    yFormat = AxisFormat.Number,
    y2Scale = AxisScale.Linear,
    y2Format = AxisFormat.Auto,
    weighting = TreemapWeighting.Sqrt,
    yMin = null,
    yMax = null,
    y2Min = null,
    y2Max = null,
    innerRadiusRatio = 0f,
    paddingAngle = 0f,
    centerMetric = "",
    centerLabel = "",
    xTitle = "Quarter",
    yTitle = "USD",
    y2Title = "",
    xLabels = listOf("Q1", "Q2", "Q3", "Q4"),
    yLabels = emptyList(),
    series = listOf(
        ChartSeries(
            name = "Revenue",
            colorSlot = ChartColorSlot.Series0,
            areaFill = false,
            dashed = false,
            kind = ChartSeriesKind.Inherit,
            yAxis = ChartYAxis.Left,
            smooth = false,
            points = listOf(
                ChartPoint(0f, 42f, "", null),
                ChartPoint(1f, 58f, "", null),
                ChartPoint(2f, 71f, "", null),
                ChartPoint(3f, 84f, "", null),
            ),
        ),
    ),
    referenceLines = listOf(
        ChartReferenceLine(ChartAxis.Y, 75f, ChartColorSlot.Threshold, true, "Goal"),
    ),
    treemapGroups = emptyList(),
    heatmapCells = emptyList(),
)

private class LocalChartsWireTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != ChartsDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val w = WireCodec.Writer()
        return when (methodId) {
            ChartsDirectConstants.METHOD_TILE_LABEL_VISIBILITY -> {
                val r = WireCodec.Reader(request)
                val pxW = r.readF32()
                val pxH = r.readF32()
                val hasDetail = r.readBool()
                r.requireEnd()
                val showLabel = pxW >= 34f && pxH >= 20f
                val showDetail = showLabel && hasDetail && pxW >= 68f && pxH >= 40f
                TileLabelVisibility(showLabel, showDetail).encodeWire(w)
                w.toByteArray()
            }
            ChartsDirectConstants.METHOD_RENDER_STANDALONE_SVG_THEMED -> {
                val r = WireCodec.Reader(request)
                val spec = ChartSpec.decodeWire(r)
                r.readU32(); r.readF32(); r.readF32(); r.requireEnd()
                val name = spec.series.firstOrNull()?.name ?: "Chart"
                "<svg xmlns=\"http://www.w3.org/2000/svg\"><text>$name</text></svg>".toByteArray(Charsets.UTF_8)
            }
            ChartsDirectConstants.METHOD_LAYOUT_TREEMAP -> {
                val r = WireCodec.Reader(request)
                val gn = r.readU32()
                val groups = List(gn) { TreemapGroupInput.decodeWire(r) }
                val tn = r.readU32()
                val tiles = List(tn) { TreemapTileInput.decodeWire(r) }
                r.readU32(); r.readF32(); r.readF32(); r.requireEnd()
                TreemapLayout(
                    groups = groups.map {
                        TreemapGroupLayout(
                            it.groupIdx,
                            NormRect(0f, 0f, 1f, 1f),
                            NormRect(0f, 0f, 1f, 0.1f),
                            NormRect(0f, 0.1f, 1f, 0.9f),
                            it.colorSlot,
                            true,
                            0,
                            tiles.size,
                        )
                    },
                    tiles = tiles.map {
                        TreemapTileLayout(
                            it.groupIdx,
                            it.itemIdx,
                            NormRect(0f, 0.1f, 0.5f, 0.9f),
                            it.colorSlot,
                            it.hatched,
                            true,
                            true,
                        )
                    },
                ).encodeWire(w)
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

class ChartsClientTest {
    @Test
    fun chartsClientWireRoundTripOverNvTransport() {
        ChartsClient(LocalChartsWireTransport()).use { client ->
            val vis = client.tileLabelVisibility(80f, 48f, true)
            assertTrue(vis.showLabel && vis.showDetail)
            assertFalse(client.tileLabelVisibility(20f, 12f, true).showLabel)

            val svg = client.renderStandaloneSvgThemed(sampleBarSpec(), ChartTheme.Dark, 640f, 320f)
            assertTrue(svg.startsWith("<svg ") && svg.contains("Revenue"))

            val layout = client.layoutTreemap(
                listOf(TreemapGroupInput(0, ChartColorSlot.Series0, "Core")),
                listOf(TreemapTileInput(0, 0, 60f, ChartColorSlot.Series0, false, "runtime", "60 KB")),
                TreemapWeighting.Sqrt,
                640f,
                360f,
            )
            assertEquals(1, layout.groups.size)
            assertEquals(1, layout.tiles.size)
            assertEquals("2KB", client.formatAxisValue(2048.0, AxisFormat.Bytes))
        }
    }

    @Test
    fun chartsClientOverLiveJniNvTransportCallsRustEngine() {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_CHARTS_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_charts")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build charts` to run live JniNvTransport test",
        )

        ChartsModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)
        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue(handle != 0L)

        try {
            JniNvTransport(handle).use { tx ->
                ChartsClient(tx).use { client ->
                    val dark = client.defaultPalette(ChartTheme.Dark)
                    val light = client.defaultPalette(ChartTheme.Light)
                    assertNotEquals(dark.bg, light.bg)

                    val svgDark = client.renderStandaloneSvgThemed(sampleBarSpec(), ChartTheme.Dark, 640f, 320f)
                    assertTrue(svgDark.startsWith("<svg ") && svgDark.endsWith("</svg>"))
                    assertTrue(svgDark.contains("Revenue") && svgDark.contains("Goal"))

                    val svgLight = client.renderStandaloneSvg(sampleBarSpec(), light, 640f, 320f)
                    assertTrue(svgLight.contains("#ffffff"))

                    val hm = ChartSpec(
                        kind = ChartKind.Heatmap,
                        horizontal = false,
                        showGrid = false,
                        showAxes = false,
                        showLegend = false,
                        showBarLabels = false,
                        showCrosshair = false,
                        yScale = AxisScale.Linear,
                        yFormat = AxisFormat.Auto,
                        y2Scale = AxisScale.Linear,
                        y2Format = AxisFormat.Auto,
                        weighting = TreemapWeighting.Sqrt,
                        yMin = null,
                        yMax = null,
                        y2Min = null,
                        y2Max = null,
                        innerRadiusRatio = 0f,
                        paddingAngle = 0f,
                        centerMetric = "",
                        centerLabel = "",
                        xTitle = "",
                        yTitle = "",
                        y2Title = "",
                        xLabels = listOf("Mon", "Tue"),
                        yLabels = listOf("API", "DB"),
                        series = emptyList(),
                        referenceLines = emptyList(),
                        treemapGroups = emptyList(),
                        heatmapCells = listOf(
                            ChartHeatmapCell(0, 0, 12f, ChartColorSlot.Series0, "12"),
                            ChartHeatmapCell(1, 1, 41f, ChartColorSlot.Series2, "41"),
                        ),
                    )
                    val webSvg = client.renderWebSvg(
                        hm,
                        "Errors",
                        "Service errors",
                        320f,
                        180f,
                        WebSvgOptions(true, ChartSelection(1, 1)),
                    )
                    assertTrue(webSvg.contains("var(--nv-chart-") && webSvg.contains("data-selected=\"true\""))

                    val tmSpec = ChartSpec(
                        kind = ChartKind.Treemap,
                        horizontal = false,
                        showGrid = false,
                        showAxes = false,
                        showLegend = false,
                        showBarLabels = false,
                        showCrosshair = false,
                        yScale = AxisScale.Linear,
                        yFormat = AxisFormat.Auto,
                        y2Scale = AxisScale.Linear,
                        y2Format = AxisFormat.Auto,
                        weighting = TreemapWeighting.Raw,
                        yMin = null,
                        yMax = null,
                        y2Min = null,
                        y2Max = null,
                        innerRadiusRatio = 0f,
                        paddingAngle = 0f,
                        centerMetric = "",
                        centerLabel = "",
                        xTitle = "",
                        yTitle = "",
                        y2Title = "",
                        xLabels = emptyList(),
                        yLabels = emptyList(),
                        series = emptyList(),
                        referenceLines = emptyList(),
                        treemapGroups = listOf(
                            ChartTreemapGroup(
                                "All",
                                ChartColorSlot.Series0,
                                listOf(ChartTreemapItem("Only", "100%", 100f, ChartColorSlot.Series0, false)),
                            ),
                        ),
                        heatmapCells = emptyList(),
                    )
                    assertEquals(ChartSelection(0, 0), client.hitTestChart(tmSpec, 400f, 300f, 200f, 150f))
                    assertNull(client.hitTestChart(tmSpec, 400f, 300f, -5f, -5f))
                    assertEquals("2KB", client.formatAxisValue(2048.0, AxisFormat.Bytes))
                }
            }
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}
