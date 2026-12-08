package io.github.nativeview.gauge.example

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
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.gauge.GaugeModel
import io.github.nativeview.modules.gauge.NvGaugeAndroidComponent
import io.github.nativeview.modules.gauge.generated.NvGaugeTables
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** Minimal in-memory [FrameHost] for [NvSceneRenderer]. */
private class ShowcaseFrameHost : FrameHost {
    override fun dispatchesSynchronously(): Boolean = true

    override fun pressHit(x: Float, y: Float): Long = FrameHost.PRESS_HIT_UNKNOWN

    override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = NvRuntimeAbi.STATUS_OK

    override fun send(writer: FrameHost.EventWriter): Int = NvRuntimeAbi.STATUS_OK

    override fun resource(id: Int): ByteBuffer? = null

    override fun resourceKind(): Key64 = Key64.ZERO
}

/**
 * Hosts a live [NvSceneRenderer] + [NvGaugeAndroidComponent] pair rendering side-by-side circular
 * and linear `nv.gauge` nodes inside an ancestor `nv.typography` container (providing inherited
 * color when `Gauge.TINT` is omitted).
 */
class StageHost(
    context: Context,
    val stageRoot: FrameLayout,
    rawDensity: Float,
) {
    val density: Float = if (rawDensity.isFinite() && rawDensity > 0f) rawDensity else 1f
    val component: NvGaugeAndroidComponent = NvGaugeAndroidComponent()
    private val registry: NvAndroidComponentRegistry = NvAndroidComponentRegistry().register(component)
    private val renderer: NvSceneRenderer = NvSceneRenderer(context, stageRoot, this.density, registry)
    private val frameHost = ShowcaseFrameHost()

    private var frameId: Long = 0L

    var lastWidthDp: Float = DEFAULT_STAGE_WIDTH_DP
        private set
    var lastHeightDp: Float = DEFAULT_STAGE_HEIGHT_DP
        private set
    var lastCircularRect: StageRect = StageRect(16f, 20f, 120f, 120f)
        private set
    var lastLinearRect: StageRect = StageRect(156f, 68f, 180f, 24f)
        private set
    var lastCircularModel: GaugeModel? = null
        private set
    var lastLinearModel: GaugeModel? = null
        private set
    var isDisposed: Boolean = false
        private set

    fun circularView(): View? = renderer.viewOf(CIRCULAR_NODE_ID)

    fun linearView(): View? = renderer.viewOf(LINEAR_NODE_ID)

    /** Reconciles [config] into a real 2-gauge `NvSceneView` frame. */
    fun apply(config: ShowcaseConfig, widthDp: Float = lastWidthDp, heightDp: Float = lastHeightDp) {
        if (isDisposed) return
        val w = if (widthDp.isFinite() && widthDp > 0f) max(1f, widthDp) else DEFAULT_STAGE_WIDTH_DP
        val h = if (heightDp.isFinite() && heightDp > 0f) max(1f, heightDp) else DEFAULT_STAGE_HEIGHT_DP
        lastWidthDp = w
        lastHeightDp = h

        val pad = min(16f, w * 0.05f)
        val gap = min(20f, w * 0.06f)
        val circSize = min(120f, min(h - pad * 2f, (w - pad * 2f - gap) * 0.42f)).coerceAtLeast(24f)
        val circX = pad
        val circY = ((h - circSize) * 0.5f).coerceAtLeast(0f)
        val linX = circX + circSize + gap
        val linW = (w - linX - pad).coerceAtLeast(24f)
        val linH = min(24f, h).coerceAtLeast(8f)
        val linY = ((h - linH) * 0.5f).coerceAtLeast(0f)

        lastCircularRect = StageRect(circX, circY, circSize, circSize)
        lastLinearRect = StageRect(linX, linY, linW, linH)

        frameId += 1L
        val reader = buildGaugeFrame(
            frameId = frameId,
            stageW = w,
            stageH = h,
            circularRect = lastCircularRect,
            linearRect = lastLinearRect,
            config = config,
        )
        lastCircularModel = GaugeModel.decode(reader, CIRCULAR_INDEX)
        lastLinearModel = GaugeModel.decode(reader, LINEAR_INDEX)
        renderer.apply(reader, frameHost)
    }

    /** Renders the live circular `NvAndroidPaintView` into a software ARGB_8888 [Bitmap]. */
    internal fun renderCircularSnapshot(
        widthPx: Int = (lastCircularRect.width * density).roundToInt(),
        heightPx: Int = (lastCircularRect.height * density).roundToInt(),
    ): Bitmap = renderViewSnapshot(
        checkNotNull(circularView()) { "circular nv.gauge view is not realized" },
        widthPx,
        heightPx,
    )

    /** Renders the live linear `NvAndroidPaintView` into a software ARGB_8888 [Bitmap]. */
    internal fun renderLinearSnapshot(
        widthPx: Int = (lastLinearRect.width * density).roundToInt(),
        heightPx: Int = (lastLinearRect.height * density).roundToInt(),
    ): Bitmap = renderViewSnapshot(
        checkNotNull(linearView()) { "linear nv.gauge view is not realized" },
        widthPx,
        heightPx,
    )

    private fun renderViewSnapshot(view: View, widthPx: Int, heightPx: Int): Bitmap {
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
    }

    companion object {
        const val DEFAULT_STAGE_WIDTH_DP: Float = 360f
        const val DEFAULT_STAGE_HEIGHT_DP: Float = 160f
        private const val CAPACITY: Int = 6
        private const val SCENE_EPOCH: Int = 1
        private const val ROOT_INDEX: Int = 1
        private const val CONTAINER_INDEX: Int = 2
        const val CIRCULAR_INDEX: Int = 3
        const val LINEAR_INDEX: Int = 4
        private const val ROOT_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or ROOT_INDEX
        private const val CONTAINER_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or CONTAINER_INDEX
        const val CIRCULAR_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or CIRCULAR_INDEX
        const val LINEAR_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or LINEAR_INDEX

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

        private fun encodeGaugeRow(
            config: ShowcaseConfig,
            style: GaugeModel.Style,
            labelOff: Int,
            labelLen: Int,
            valueTextOff: Int,
            valueTextLen: Int,
        ): IntArray {
            val row = NvGaugeTables.Gauge.defaults()
            writeField(row, NvGaugeTables.Gauge.VALUE, java.lang.Float.floatToRawIntBits(config.currentValue))
            writeField(row, NvGaugeTables.Gauge.MIN, java.lang.Float.floatToRawIntBits(config.range.min))
            writeField(row, NvGaugeTables.Gauge.MAX, java.lang.Float.floatToRawIntBits(config.range.max))
            writeField(row, NvGaugeTables.Gauge.STYLE, style.wireValue)
            writeString(row, NvGaugeTables.Gauge.LABEL, labelOff, labelLen)
            writeString(row, NvGaugeTables.Gauge.VALUE_TEXT, valueTextOff, valueTextLen)
            config.tint.packedRgba?.let { tint ->
                writeField(row, NvGaugeTables.Gauge.TINT, tint)
            }
            return row
        }

        /**
         * Builds a 2-table (`nv.gauge` + `nv.typography`) `NvSceneView` frame:
         * - Node 1 (root) -> Node 2 (container holding `Typography.COLOR = INHERITED_TEXT_COLOR_RGBA`)
         *   -> Node 3 (circular `nv.gauge`) + Node 4 (linear `nv.gauge`).
         */
        private fun buildGaugeFrame(
            frameId: Long,
            stageW: Float,
            stageH: Float,
            circularRect: StageRect,
            linearRect: StageRect,
            config: ShowcaseConfig,
        ): SceneReader {
            val gaugeTableSlot = 0
            val typoTableSlot = 1

            val labelUtf8 = config.range.metricLabel.toByteArray(StandardCharsets.UTF_8)
            val valueUtf8 = config.formattedValue.toByteArray(StandardCharsets.UTF_8)
            val textBuf = directBuf(labelUtf8.size + valueUtf8.size)
            textBuf.put(labelUtf8)
            textBuf.put(valueUtf8)
            textBuf.flip()

            val h = LongArray(NvJniFrame.HEADER_LEN)
            h[NvJniFrame.H_SCHEMA] = SceneReader.SCHEMA.value()
            h[NvJniFrame.H_FRAME_ID] = frameId
            h[NvJniFrame.H_NODE_CAPACITY] = CAPACITY.toLong()
            h[NvJniFrame.H_TEXT_LEN] = (labelUtf8.size + valueUtf8.size).toLong()
            h[NvJniFrame.H_DIRTY_COUNT] = 2L
            h[NvJniFrame.H_MOVED_COUNT] = 3L
            h[NvJniFrame.H_CHILDREN_LEN] = 3L
            h[NvJniFrame.H_TABLE_COUNT] = 2L
            h[NvJniFrame.H_SCENE_EPOCH] = SCENE_EPOCH.toLong()

            // Table 0: sparse `nv.gauge` (2 rows: circular + linear)
            val t0 = NvJniFrame.H_TABLES
            h[t0 + NvJniFrame.TH_KEY] = NvGaugeTables.Gauge.KEY.value()
            h[t0 + NvJniFrame.TH_SLOT] = gaugeTableSlot.toLong()
            h[t0 + NvJniFrame.TH_WORDS] = NvGaugeTables.Gauge.WORDS.toLong()
            h[t0 + NvJniFrame.TH_ROW_COUNT] = 2L
            h[t0 + NvJniFrame.TH_DIRTY_COUNT] = 2L
            h[t0 + NvJniFrame.TH_ROW_INDEX_DIR_LEN] = 1L
            h[t0 + NvJniFrame.TH_ROW_INDEX_PAGE_COUNT] = 1L

            // Table 1: sparse `nv.typography` (1 row on container node 2)
            val t1 = NvJniFrame.H_TABLES + NvJniFrame.TABLE_HEADER_STRIDE
            h[t1 + NvJniFrame.TH_KEY] = NvTables.Typography.KEY.value()
            h[t1 + NvJniFrame.TH_SLOT] = typoTableSlot.toLong()
            h[t1 + NvJniFrame.TH_WORDS] = NvTables.Typography.WORDS.toLong()
            h[t1 + NvJniFrame.TH_ROW_COUNT] = 1L
            h[t1 + NvJniFrame.TH_ROW_INDEX_DIR_LEN] = 1L
            h[t1 + NvJniFrame.TH_ROW_INDEX_PAGE_COUNT] = 1L

            val s = arrayOfNulls<ByteBuffer>(NvJniFrame.SLABS_LEN)
            val rows = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_NODE_ROW)

            // Node 1: root -> [Node 2]
            val rootOff = ROOT_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF, 0)
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_LEN, 1)
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, NvAbi.PRIMARY_SLOT_NONE.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            // Node 2: container with Typography.COLOR -> [Node 3, Node 4]
            val containerOff = CONTAINER_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(containerOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, 1 shl typoTableSlot)
            rows.putInt(containerOff + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, ROOT_NODE_ID)
            rows.putInt(containerOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF, 1)
            rows.putInt(containerOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_LEN, 2)
            rows.put(containerOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(containerOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, NvAbi.PRIMARY_SLOT_NONE.toByte())
            rows.put(containerOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            // Node 3: circular nv.gauge
            val circOff = CIRCULAR_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(circOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, 1 shl gaugeTableSlot)
            rows.putInt(circOff + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, CONTAINER_NODE_ID)
            rows.put(circOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(circOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, gaugeTableSlot.toByte())
            rows.put(circOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            // Node 4: linear nv.gauge
            val linOff = LINEAR_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(linOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, 1 shl gaugeTableSlot)
            rows.putInt(linOff + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, CONTAINER_NODE_ID)
            rows.put(linOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(linOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, gaugeTableSlot.toByte())
            rows.put(linOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            val rects = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_LAYOUT_RECT)
            rects.putFloat(ROOT_INDEX * 16 + 8, stageW)
            rects.putFloat(ROOT_INDEX * 16 + 12, stageH)
            rects.putFloat(CONTAINER_INDEX * 16 + 8, stageW)
            rects.putFloat(CONTAINER_INDEX * 16 + 12, stageH)
            rects.putFloat(CIRCULAR_INDEX * 16 + 0, circularRect.x)
            rects.putFloat(CIRCULAR_INDEX * 16 + 4, circularRect.y)
            rects.putFloat(CIRCULAR_INDEX * 16 + 8, circularRect.width)
            rects.putFloat(CIRCULAR_INDEX * 16 + 12, circularRect.height)
            rects.putFloat(LINEAR_INDEX * 16 + 0, linearRect.x)
            rects.putFloat(LINEAR_INDEX * 16 + 4, linearRect.y)
            rects.putFloat(LINEAR_INDEX * 16 + 8, linearRect.width)
            rects.putFloat(LINEAR_INDEX * 16 + 12, linearRect.height)

            s[NvJniFrame.S_ROWS] = rows
            s[NvJniFrame.S_RECTS] = rects
            s[NvJniFrame.S_TEXT] = textBuf
            s[NvJniFrame.S_CHILDREN] = intBuf(CONTAINER_NODE_ID, CIRCULAR_NODE_ID, LINEAR_NODE_ID)
            s[NvJniFrame.S_DIRTY] = intBuf(CIRCULAR_INDEX, LINEAR_INDEX)
            s[NvJniFrame.S_MOVED] = intBuf(CONTAINER_INDEX, CIRCULAR_INDEX, LINEAR_INDEX)
            s[NvJniFrame.S_REMOVED] = directBuf(0)
            s[NvJniFrame.S_DIRTY_RESOURCES] = directBuf(0)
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

            // Table 0 slabs (`nv.gauge`)
            val circRow = encodeGaugeRow(config, config.circularStyle, 0, labelUtf8.size, labelUtf8.size, valueUtf8.size)
            val linRow = encodeGaugeRow(config, config.linearStyle, 0, labelUtf8.size, labelUtf8.size, valueUtf8.size)
            val allGaugeWords = IntArray(circRow.size + linRow.size)
            System.arraycopy(circRow, 0, allGaugeWords, 0, circRow.size)
            System.arraycopy(linRow, 0, allGaugeWords, circRow.size, linRow.size)

            val gaugePage = IntArray(NvAbi.ROW_INDEX_PAGE_LEN)
            gaugePage[CIRCULAR_INDEX] = 1
            gaugePage[LINEAR_INDEX] = 2
            val s0 = NvJniFrame.S_TABLES
            s[s0 + NvJniFrame.TS_ROWS] = intBuf(*allGaugeWords)
            s[s0 + NvJniFrame.TS_DIRTY_OWNERS] = intBuf(CIRCULAR_NODE_ID, LINEAR_NODE_ID)
            s[s0 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()
            s[s0 + NvJniFrame.TS_OWNERS] = intBuf(CIRCULAR_NODE_ID, LINEAR_NODE_ID)
            s[s0 + NvJniFrame.TS_ROW_INDEX_DIR] = intBuf(0)
            s[s0 + NvJniFrame.TS_ROW_INDEX_PAGES] = intBuf(*gaugePage)

            // Table 1 slabs (`nv.typography` on container node 2)
            val typoRow = NvTables.Typography.defaults()
            writeField(typoRow, NvTables.Typography.COLOR, INHERITED_TEXT_COLOR_RGBA)

            val typoPage = IntArray(NvAbi.ROW_INDEX_PAGE_LEN)
            typoPage[CONTAINER_INDEX] = 1
            val s1 = NvJniFrame.S_TABLES + NvJniFrame.TABLE_SLAB_STRIDE
            s[s1 + NvJniFrame.TS_ROWS] = intBuf(*typoRow)
            s[s1 + NvJniFrame.TS_DIRTY_OWNERS] = intBuf()
            s[s1 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()
            s[s1 + NvJniFrame.TS_OWNERS] = intBuf(CONTAINER_NODE_ID)
            s[s1 + NvJniFrame.TS_ROW_INDEX_DIR] = intBuf(0)
            s[s1 + NvJniFrame.TS_ROW_INDEX_PAGES] = intBuf(*typoPage)

            return SceneReader().attach(h, s)
        }
    }
}
