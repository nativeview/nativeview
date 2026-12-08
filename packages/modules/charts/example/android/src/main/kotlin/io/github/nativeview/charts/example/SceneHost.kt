package io.github.nativeview.charts.example

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.FrameLayout
import io.github.nativeview.android.NvAndroidComponentRegistry
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.host.FieldSpec
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.OptEncoding
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvJniFrame
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.modules.charts.NvChartsAndroidComponent
import io.github.nativeview.modules.charts.generated.NvChartsTables
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets
import java.util.Arrays
import kotlin.math.max
import kotlin.math.roundToInt

/** In-memory [FrameHost] serving `nv.res.chart_spec` and `nv.res.chart_palette` to [NvSceneRenderer]. */
private class ShowcaseFrameHost : FrameHost {
    private val payloads = HashMap<Int, ByteArray>()
    private val kinds = HashMap<Int, Key64>()
    private var lastKind: Key64 = Key64.ZERO

    fun put(id: Int, kind: Key64, bytes: ByteArray): Boolean {
        val prev = payloads[id]
        val changed = prev == null || !Arrays.equals(prev, bytes)
        payloads[id] = bytes
        kinds[id] = kind
        return changed
    }

    fun clear() {
        payloads.clear()
        kinds.clear()
        lastKind = Key64.ZERO
    }

    override fun dispatchesSynchronously(): Boolean = true

    override fun pressHit(x: Float, y: Float): Long = FrameHost.PRESS_HIT_UNKNOWN

    override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = NvRuntimeAbi.STATUS_OK

    override fun send(writer: FrameHost.EventWriter): Int = NvRuntimeAbi.STATUS_OK

    override fun resource(id: Int): ByteBuffer? {
        val bytes = payloads[id] ?: return null
        lastKind = kinds[id] ?: Key64.ZERO
        return ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
    }

    override fun resourceKind(): Key64 = lastKind
}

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
    private val frameHost = ShowcaseFrameHost()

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
    ): Bitmap {
        val view = checkNotNull(chartView()) { "nv.chart view is not realized" }
        val w = widthPx.coerceAtLeast(1)
        val h = heightPx.coerceAtLeast(1)
        val prevLeft = view.left
        val prevTop = view.top
        val prevRight = view.right
        val prevBottom = view.bottom
        val prevMeasuredWidth = view.measuredWidth
        val prevMeasuredHeight = view.measuredHeight
        return try {
            view.measure(
                View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
            )
            view.layout(0, 0, w, h)
            val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
            try {
                view.draw(Canvas(bmp))
            } catch (t: Throwable) {
                bmp.recycle()
                throw t
            }
            bmp
        } finally {
            view.measure(
                View.MeasureSpec.makeMeasureSpec(prevMeasuredWidth, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(prevMeasuredHeight, View.MeasureSpec.EXACTLY),
            )
            view.layout(prevLeft, prevTop, prevRight, prevBottom)
        }
    }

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
        private const val ROOT_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or ROOT_INDEX
        const val CHART_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or CHART_INDEX

        private fun directBuf(size: Int): ByteBuffer =
            ByteBuffer.allocateDirect(size).order(ByteOrder.LITTLE_ENDIAN)

        private fun intBuf(vararg values: Int): ByteBuffer {
            val b = directBuf(values.size * 4)
            for (i in values.indices) b.putInt(i * 4, values[i])
            return b
        }

        private fun writeField(row: IntArray, f: FieldSpec, value: Int) {
            val mask = if (f.bits >= 32) -1 else (1 shl f.bits) - 1
            when (f.optEncoding) {
                OptEncoding.REQUIRED, OptEncoding.ZERO_NICHE ->
                    row[f.word] = (row[f.word] and (mask shl f.shift).inv()) or ((value and mask) shl f.shift)

                OptEncoding.BIT0_PRESENT ->
                    row[f.word] = (row[f.word] and (mask shl f.shift).inv()) or ((((value shl 1) or 1) and mask) shl f.shift)

                OptEncoding.PLUS_ONE ->
                    row[f.word] = (row[f.word] and (mask shl f.shift).inv()) or (((value + 1) and mask) shl f.shift)

                OptEncoding.WIDE_BIT -> {
                    row[f.word] = row[f.word] or (1 shl f.shift)
                    row[f.valWord] = value
                }

                OptEncoding.TAG_XOR ->
                    throw UnsupportedOperationException("TAG_XOR field encoding is not used by showcase tables")
            }
            if (f.hasExplicitBit()) row[0] = row[0] or f.explicitMask()
        }

        private fun writeString(row: IntArray, f: FieldSpec, offset: Int, len: Int) {
            row[f.word] = offset
            row[f.word + 1] = len
        }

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
            val titleUtf8 = title.toByteArray(StandardCharsets.UTF_8)
            val textBuf = directBuf(titleUtf8.size)
            textBuf.put(titleUtf8)
            textBuf.flip()

            val h = LongArray(NvJniFrame.HEADER_LEN)
            h[NvJniFrame.H_SCHEMA] = SceneReader.SCHEMA.value()
            h[NvJniFrame.H_FRAME_ID] = frameId
            h[NvJniFrame.H_NODE_CAPACITY] = CAPACITY.toLong()
            h[NvJniFrame.H_TEXT_LEN] = titleUtf8.size.toLong()
            h[NvJniFrame.H_DIRTY_COUNT] = if (rowDirty) 1L else 0L
            h[NvJniFrame.H_MOVED_COUNT] = if (moved) 1L else 0L
            h[NvJniFrame.H_CHILDREN_LEN] = 1L
            h[NvJniFrame.H_TABLE_COUNT] = 1L
            h[NvJniFrame.H_SCENE_EPOCH] = SCENE_EPOCH.toLong()
            h[NvJniFrame.H_DIRTY_RESOURCE_COUNT] = dirtyResources.size.toLong()

            val t0 = NvJniFrame.H_TABLES
            h[t0 + NvJniFrame.TH_KEY] = NvChartsTables.Chart.KEY.value()
            h[t0 + NvJniFrame.TH_SLOT] = chartTableSlot.toLong()
            h[t0 + NvJniFrame.TH_WORDS] = NvChartsTables.Chart.WORDS.toLong()
            h[t0 + NvJniFrame.TH_ROW_COUNT] = 1L
            h[t0 + NvJniFrame.TH_DIRTY_COUNT] = if (rowDirty) 1L else 0L
            h[t0 + NvJniFrame.TH_ROW_INDEX_DIR_LEN] = 1L
            h[t0 + NvJniFrame.TH_ROW_INDEX_PAGE_COUNT] = 1L

            val s = arrayOfNulls<ByteBuffer>(NvJniFrame.SLABS_LEN)
            val rows = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_NODE_ROW)
            val rootOff = ROOT_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF, 0)
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_LEN, 1)
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, NvAbi.PRIMARY_SLOT_NONE.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            val chartOff = CHART_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(chartOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, 1 shl chartTableSlot)
            rows.putInt(chartOff + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, ROOT_NODE_ID)
            rows.put(chartOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(chartOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, chartTableSlot.toByte())
            rows.put(chartOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            val rects = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_LAYOUT_RECT)
            rects.putFloat(ROOT_INDEX * 16 + 8, widthDp)
            rects.putFloat(ROOT_INDEX * 16 + 12, heightDp)
            rects.putFloat(CHART_INDEX * 16 + 8, widthDp)
            rects.putFloat(CHART_INDEX * 16 + 12, heightDp)

            s[NvJniFrame.S_ROWS] = rows
            s[NvJniFrame.S_RECTS] = rects
            s[NvJniFrame.S_TEXT] = textBuf
            s[NvJniFrame.S_CHILDREN] = intBuf(CHART_NODE_ID)
            s[NvJniFrame.S_DIRTY] = if (rowDirty) intBuf(CHART_INDEX) else directBuf(0)
            s[NvJniFrame.S_MOVED] = if (moved) intBuf(CHART_INDEX) else directBuf(0)
            s[NvJniFrame.S_REMOVED] = directBuf(0)
            s[NvJniFrame.S_DIRTY_RESOURCES] = intBuf(*dirtyResources)
            s[NvJniFrame.S_SCROLL_OFFSETS] = directBuf(0)
            s[NvJniFrame.S_PARAGRAPHS] = directBuf(0)
            s[NvJniFrame.S_PARAGRAPH_RUNS] = directBuf(0)
            s[NvJniFrame.S_PARAGRAPH_TEXT] = directBuf(0)
            s[NvJniFrame.S_OVERLAYS] = directBuf(0)
            s[NvJniFrame.S_FACT_TOP_LAYER_STATES] = directBuf(CAPACITY)
            s[NvJniFrame.S_FACT_FOCUSABLE] = directBuf(CAPACITY)
            s[NvJniFrame.S_FACT_CLOSE_TARGET] = intBuf(0)
            s[NvJniFrame.S_FACT_TOPMOST_MODAL] = intBuf(0)
            s[NvJniFrame.S_FACT_BOX_KINDS] = directBuf(CAPACITY)
            s[NvJniFrame.S_FACT_LAYOUT_DIRECTION] = directBuf(CAPACITY)
            s[NvJniFrame.S_FACT_BACK_HANDLER] = intBuf(0)

            val chartRow = NvChartsTables.Chart.defaults()
            writeField(chartRow, NvChartsTables.Chart.SPEC, SPEC_RESOURCE_ID)
            writeField(chartRow, NvChartsTables.Chart.PALETTE, PALETTE_RESOURCE_ID)
            writeString(chartRow, NvChartsTables.Chart.TITLE, 0, titleUtf8.size)
            writeString(chartRow, NvChartsTables.Chart.ARIA_LABEL, 0, titleUtf8.size)

            val page = IntArray(NvAbi.ROW_INDEX_PAGE_LEN)
            page[CHART_INDEX] = 1
            val s0 = NvJniFrame.S_TABLES
            s[s0 + NvJniFrame.TS_ROWS] = intBuf(*chartRow)
            s[s0 + NvJniFrame.TS_DIRTY_OWNERS] = if (rowDirty) intBuf(CHART_NODE_ID) else intBuf()
            s[s0 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()
            s[s0 + NvJniFrame.TS_OWNERS] = intBuf(CHART_NODE_ID)
            s[s0 + NvJniFrame.TS_ROW_INDEX_DIR] = intBuf(0)
            s[s0 + NvJniFrame.TS_ROW_INDEX_PAGES] = intBuf(*page)

            return SceneReader().attach(h, s)
        }
    }
}
