package io.github.nativeview.charts.example

import android.content.Context
import android.graphics.Bitmap
import android.view.View
import android.widget.FrameLayout
import io.github.nativeview.android.NvAndroidComponentRegistry
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.host.PackedSceneBuilder
import io.github.nativeview.host.SceneReader
import io.github.nativeview.modules.charts.NvChartsAndroidComponent
import io.github.nativeview.modules.charts.generated.NvChartsTables
import io.github.nativeview.showcase.LocalFrameHost
import io.github.nativeview.showcase.snapshotView
import kotlin.math.max
import kotlin.math.roundToInt

/**
 * Hosts a live [NvSceneRenderer] + [NvChartsAndroidComponent] pair rendering `nv.chart` onto a
 * real Android [FrameLayout] stage via `NvAndroidPaintView` and `ChartPainter`.
 */
class StageHost(
    context: Context,
    val stageRoot: FrameLayout,
    rawDensity: Float,
) {
    val density: Float = if (rawDensity.isFinite() && rawDensity > 0f) rawDensity else 1f
    val component: NvChartsAndroidComponent = NvChartsAndroidComponent()
    private val registry: NvAndroidComponentRegistry = NvAndroidComponentRegistry().register(component)
    private val renderer: NvSceneRenderer = NvSceneRenderer(context, stageRoot, this.density, registry)
    private val frameHost = LocalFrameHost()

    private var frameId: Long = 0L
    private var lastSpecKey: SpecKey? = null

    var specBuildCount: Int = 0
        private set
    var paletteUpdateCount: Int = 0
        private set
    var lastWidthDp: Float = DEFAULT_STAGE_WIDTH_DP
        private set
    var lastHeightDp: Float = DEFAULT_STAGE_HEIGHT_DP
        private set
    var lastMetrics: SpecMetrics = SpecMetrics(0, 0, 0)
        private set
    var lastSpecBytes: ByteArray = ByteArray(0)
        private set
    var lastPaletteBytes: ByteArray = ByteArray(0)
        private set
    var isDisposed: Boolean = false
        private set

    fun chartView(): View? = renderer.viewOf(CHART_NODE_ID)

    /**
     * Reconciles [config] into a real `NvSceneView` frame. Palette switches update only
     * `nv.res.chart_palette` without rebuilding `nv.res.chart_spec`.
     */
    fun apply(config: ShowcaseConfig, widthDp: Float = lastWidthDp, heightDp: Float = lastHeightDp) {
        if (isDisposed) return
        val w = if (widthDp.isFinite() && widthDp > 0f) max(1f, widthDp) else DEFAULT_STAGE_WIDTH_DP
        val h = if (heightDp.isFinite() && heightDp > 0f) max(1f, heightDp) else DEFAULT_STAGE_HEIGHT_DP
        val sizeChanged = frameId > 0L && (w != lastWidthDp || h != lastHeightDp)
        lastWidthDp = w
        lastHeightDp = h

        val specKey = config.specKey()
        var specDirty = false
        if (specKey != lastSpecKey) {
            lastSpecKey = specKey
            val encoded = ShowcaseSpecs.encodeSpec(specKey)
            lastSpecBytes = encoded.bytes
            lastMetrics = encoded.metrics
            specBuildCount += 1
            specDirty = frameHost.put(
                SPEC_RESOURCE_ID,
                NvChartsTables.Chart.SPEC_RESOURCE_KIND,
                encoded.bytes,
            )
        }

        val paletteBytes = ShowcaseSpecs.encodePalette(config.palette.toChartPalette())
        val paletteDirty = frameHost.put(
            PALETTE_RESOURCE_ID,
            NvChartsTables.Chart.PALETTE_RESOURCE_KIND,
            paletteBytes,
        )
        if (paletteDirty) {
            lastPaletteBytes = paletteBytes
            paletteUpdateCount += 1
        }

        frameId += 1L
        val dirtyResources = ArrayList<Int>(2)
        if (frameId > 1L) {
            if (specDirty) dirtyResources.add(SPEC_RESOURCE_ID)
            if (paletteDirty) dirtyResources.add(PALETTE_RESOURCE_ID)
        }
        val rowDirty = frameId == 1L || specDirty
        val reader = buildChartFrame(
            frameId = frameId,
            widthDp = w,
            heightDp = h,
            title = config.kind.title,
            rowDirty = rowDirty,
            moved = frameId == 1L || sizeChanged,
            dirtyResources = dirtyResources.toIntArray(),
        )
        renderer.apply(reader, frameHost)
    }

    /** Renders the live `NvAndroidPaintView` into a software ARGB_8888 [Bitmap] for verification. */
    internal fun renderSnapshot(
        widthPx: Int = (lastWidthDp * density).roundToInt(),
        heightPx: Int = (lastHeightDp * density).roundToInt(),
    ): Bitmap = snapshotView(
        checkNotNull(chartView()) { "nv.chart view is not realized" },
        widthPx,
        heightPx,
    )

    fun dispose() {
        if (isDisposed) return
        isDisposed = true
        renderer.clear()
        frameHost.clear()
    }

    companion object {
        const val DEFAULT_STAGE_WIDTH_DP: Float = 360f
        const val DEFAULT_STAGE_HEIGHT_DP: Float = 220f
        private const val CAPACITY: Int = 4
        private const val SCENE_EPOCH: Int = 1
        private const val ROOT_INDEX: Int = 1
        private const val CHART_INDEX: Int = 2
        private const val SPEC_RESOURCE_ID: Int = 20
        private const val PALETTE_RESOURCE_ID: Int = 21
        const val CHART_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or CHART_INDEX

        /** Builds a one-node `nv.chart` sparse-table `NvSceneView` frame: root -> chart node. */
        private fun buildChartFrame(
            frameId: Long,
            widthDp: Float,
            heightDp: Float,
            title: String,
            rowDirty: Boolean,
            moved: Boolean,
            dirtyResources: IntArray,
        ): SceneReader {
            val chartTableSlot = 0
            val scene = PackedSceneBuilder(CAPACITY, frameId, SCENE_EPOCH)
                .node(CHART_INDEX, ROOT_INDEX, 0f, 0f, widthDp, heightDp)
                .rect(ROOT_INDEX, 0f, 0f, widthDp, heightDp)
                .primary(CHART_INDEX, chartTableSlot)
                .dirty(*if (rowDirty) intArrayOf(CHART_INDEX) else IntArray(0))
                .moved(*if (moved) intArrayOf(CHART_INDEX) else IntArray(0))
                .dirtyResources(*dirtyResources)
            val chart = scene.table(NvChartsTables.Chart.KEY, chartTableSlot, NvChartsTables.Chart.WORDS, false)
                .withDefaults(NvChartsTables.Chart.defaults())
                .set(CHART_INDEX, NvChartsTables.Chart.SPEC, SPEC_RESOURCE_ID)
                .set(CHART_INDEX, NvChartsTables.Chart.PALETTE, PALETTE_RESOURCE_ID)
                .set(CHART_INDEX, NvChartsTables.Chart.TITLE, title)
                .set(CHART_INDEX, NvChartsTables.Chart.ARIA_LABEL, title)
            if (rowDirty) chart.dirtyOwners(CHART_NODE_ID)
            return scene.attach(SceneReader())
        }
    }
}
