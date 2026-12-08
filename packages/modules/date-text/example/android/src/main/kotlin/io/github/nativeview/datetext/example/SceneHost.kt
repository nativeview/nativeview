package io.github.nativeview.datetext.example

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
import io.github.nativeview.modules.datetext.DateTextModel
import io.github.nativeview.modules.datetext.NvDateTextAndroidComponent
import io.github.nativeview.modules.datetext.generated.NvDateTextTables
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets
import java.util.EnumMap
import java.util.concurrent.atomic.AtomicLong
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
 * Hosts a live [NvSceneRenderer] + [NvDateTextAndroidComponent] pair rendering the primary
 * `nv.date_text` display and a live 6-mode comparison strip inside one `NvSceneView` frame with
 * inherited `NvTables.Typography` styling and a deterministic reference UTC epoch clock.
 */
class StageHost(
    context: Context,
    val stageRoot: FrameLayout,
    rawDensity: Float,
) {
    val density: Float = if (rawDensity.isFinite() && rawDensity > 0f) rawDensity else 1f
    private val clockEpochS = AtomicLong(ShowcaseEpoch.LeapDay2024.epochS)
    val component: NvDateTextAndroidComponent = NvDateTextAndroidComponent { clockEpochS.get() }
    private val registry: NvAndroidComponentRegistry = NvAndroidComponentRegistry().register(component)
    private val renderer: NvSceneRenderer = NvSceneRenderer(context, stageRoot, this.density, registry)
    private val frameHost = ShowcaseFrameHost()

    private var frameId: Long = 0L

    var lastWidthDp: Float = DEFAULT_STAGE_WIDTH_DP
        private set
    var lastHeightDp: Float = DEFAULT_STAGE_HEIGHT_DP
        private set
    var lastPrimaryRect: StageRect = StageRect(14f, 8f, 332f, 56f)
        private set
    var lastCompareRects: Map<ShowcaseMode, StageRect> = emptyMap()
        private set
    var lastPrimaryModel: DateTextModel? = null
        private set
    var lastCompareModels: Map<ShowcaseMode, DateTextModel> = emptyMap()
        private set
    var isDisposed: Boolean = false
        private set

    val currentClockEpochS: Long
        get() = clockEpochS.get()

    fun primaryView(): View? = renderer.viewOf(PRIMARY_NODE_ID)

    fun compareView(mode: ShowcaseMode): View? = renderer.viewOf(compareNodeId(mode))

    /** Reconciles [config] into a real 7-node (`1` primary + `6` comparison) `NvSceneView` frame. */
    fun apply(config: ShowcaseConfig, widthDp: Float = lastWidthDp, heightDp: Float = lastHeightDp) {
        if (isDisposed) return
        val w = if (widthDp.isFinite() && widthDp > 0f) max(1f, widthDp) else DEFAULT_STAGE_WIDTH_DP
        val h = if (heightDp.isFinite() && heightDp > 0f) max(1f, heightDp) else DEFAULT_STAGE_HEIGHT_DP
        lastWidthDp = w
        lastHeightDp = h

        val pad = min(14f, w * 0.04f)
        val primaryH = min(56f, (h * 0.40f).coerceAtLeast(24f))
        val primaryRect = StageRect(pad, 8f, (w - pad * 2f).coerceAtLeast(24f), primaryH)

        val stripTop = primaryRect.y + primaryRect.height + 12f
        val gapX = 8f
        val gapY = 8f
        val cellW = ((w - pad * 2f - gapX * 2f) / 3f).coerceAtLeast(24f)
        val cellH = ((h - stripTop - 10f - gapY) / 2f).coerceAtLeast(18f)

        val compareRects = EnumMap<ShowcaseMode, StageRect>(ShowcaseMode::class.java)
        for (m in ShowcaseMode.entries) {
            val col = m.ordinal % 3
            val row = m.ordinal / 3
            compareRects[m] = StageRect(
                x = pad + col * (cellW + gapX),
                y = stripTop + row * (cellH + gapY),
                width = cellW,
                height = cellH,
            )
        }
        lastPrimaryRect = primaryRect
        lastCompareRects = compareRects

        clockEpochS.set(config.epoch.epochS)
        frameId += 1L
        val reader = buildDateTextFrame(
            frameId = frameId,
            stageW = w,
            stageH = h,
            primaryRect = primaryRect,
            compareRects = compareRects,
            config = config,
        )
        lastPrimaryModel = DateTextModel.decode(reader, PRIMARY_INDEX)
        val decodedCompare = EnumMap<ShowcaseMode, DateTextModel>(ShowcaseMode::class.java)
        for (m in ShowcaseMode.entries) {
            DateTextModel.decode(reader, compareIndex(m))?.let { decodedCompare[m] = it }
        }
        lastCompareModels = decodedCompare
        renderer.apply(reader, frameHost)
    }

    /** Renders the live primary `NvAndroidPaintView` into a software ARGB_8888 [Bitmap]. */
    internal fun renderPrimarySnapshot(
        widthPx: Int = (lastPrimaryRect.width * density).roundToInt(),
        heightPx: Int = (lastPrimaryRect.height * density).roundToInt(),
    ): Bitmap = renderViewSnapshot(
        checkNotNull(primaryView()) { "primary nv.date_text view is not realized" },
        widthPx,
        heightPx,
    )

    /** Renders a live comparison strip `NvAndroidPaintView` for [mode] into an ARGB_8888 [Bitmap]. */
    internal fun renderCompareSnapshot(
        mode: ShowcaseMode,
        widthPx: Int = ((lastCompareRects[mode]?.width ?: 104f) * density).roundToInt(),
        heightPx: Int = ((lastCompareRects[mode]?.height ?: 36f) * density).roundToInt(),
    ): Bitmap = renderViewSnapshot(
        checkNotNull(compareView(mode)) { "compare nv.date_text view for ${mode.name} is not realized" },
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
        const val DEFAULT_STAGE_HEIGHT_DP: Float = 168f

        private const val CAPACITY: Int = 16
        private const val SCENE_EPOCH: Int = 1

        private const val ROOT_INDEX: Int = 1
        private const val PRIMARY_CONTAINER_INDEX: Int = 2
        const val PRIMARY_INDEX: Int = 3
        private const val COMPARE_CONTAINER_INDEX: Int = 4
        const val COMPARE_INDEX_BASE: Int = 5

        private fun nodeId(index: Int): Int = (1 shl SceneReader.INDEX_BITS) or index

        private val ROOT_NODE_ID: Int = nodeId(ROOT_INDEX)
        private val PRIMARY_CONTAINER_NODE_ID: Int = nodeId(PRIMARY_CONTAINER_INDEX)
        val PRIMARY_NODE_ID: Int = nodeId(PRIMARY_INDEX)
        private val COMPARE_CONTAINER_NODE_ID: Int = nodeId(COMPARE_CONTAINER_INDEX)

        fun compareIndex(mode: ShowcaseMode): Int = COMPARE_INDEX_BASE + mode.ordinal

        fun compareNodeId(mode: ShowcaseMode): Int = nodeId(compareIndex(mode))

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

        private fun writeI64(row: IntArray, f: FieldSpec, value: Long) {
            row[f.word] = value.toInt()
            row[f.word + 1] = (value ushr 32).toInt()
        }

        private fun writeString(row: IntArray, f: FieldSpec, offset: Int, len: Int) {
            row[f.word] = offset
            row[f.word + 1] = len
        }

        private fun encodeDateTextRow(spec: DateTextSpec, fallbackOff: Int, fallbackLen: Int): IntArray {
            val row = NvDateTextTables.DateText.defaults()
            writeI64(row, NvDateTextTables.DateText.START_EPOCH_S, spec.startEpochS)
            writeI64(row, NvDateTextTables.DateText.TARGET_EPOCH_S, spec.targetEpochS)
            writeField(row, NvDateTextTables.DateText.MODE, spec.mode.wireValue)
            writeString(row, NvDateTextTables.DateText.FALLBACK, fallbackOff, fallbackLen)
            return row
        }

        private fun encodeTypographyRow(
            colorRgba: Int,
            fontSizeDp: Float? = null,
            fontWeight: Int? = null,
            textAlign: Int? = null,
        ): IntArray {
            val row = NvTables.Typography.defaults()
            writeField(row, NvTables.Typography.COLOR, colorRgba)
            fontSizeDp?.let { writeField(row, NvTables.Typography.FONT_SIZE, java.lang.Float.floatToRawIntBits(it)) }
            fontWeight?.let { writeField(row, NvTables.Typography.FONT_WEIGHT, it) }
            textAlign?.let { writeField(row, NvTables.Typography.TEXT_ALIGN, it) }
            return row
        }

        /**
         * Builds a 2-table (`nv.date_text` + `nv.typography`) `NvSceneView` frame:
         * - Node 1 (root)
         *   -> Node 2 (primary container: `#38BDF8`, 34dp bold) -> Node 3 (primary `nv.date_text`)
         *   -> Node 4 (compare container: `#F8FAFC`, 14dp bold) -> Nodes 5..10 (all 6 modes, with
         *      active mode overriding `Typography.COLOR` to `#38BDF8` while inheriting size/weight).
         */
        private fun buildDateTextFrame(
            frameId: Long,
            stageW: Float,
            stageH: Float,
            primaryRect: StageRect,
            compareRects: Map<ShowcaseMode, StageRect>,
            config: ShowcaseConfig,
        ): SceneReader {
            val dateTextTableSlot = 0
            val typoTableSlot = 1
            val modeCount = ShowcaseMode.entries.size
            val totalDateTextRows = 1 + modeCount

            val primarySpec = config.primarySpec()
            val fallbackUtf8 = primarySpec.fallback.toByteArray(StandardCharsets.UTF_8)
            val textBuf = directBuf(fallbackUtf8.size)
            textBuf.put(fallbackUtf8)
            textBuf.flip()

            val activeCompareIndex = compareIndex(config.mode)
            val activeCompareNodeId = compareNodeId(config.mode)

            val h = LongArray(NvJniFrame.HEADER_LEN)
            h[NvJniFrame.H_SCHEMA] = SceneReader.SCHEMA.value()
            h[NvJniFrame.H_FRAME_ID] = frameId
            h[NvJniFrame.H_NODE_CAPACITY] = CAPACITY.toLong()
            h[NvJniFrame.H_TEXT_LEN] = fallbackUtf8.size.toLong()
            h[NvJniFrame.H_DIRTY_COUNT] = totalDateTextRows.toLong()
            h[NvJniFrame.H_MOVED_COUNT] = (2 + totalDateTextRows).toLong()
            h[NvJniFrame.H_CHILDREN_LEN] = (2 + 1 + modeCount).toLong()
            h[NvJniFrame.H_TABLE_COUNT] = 2L
            h[NvJniFrame.H_SCENE_EPOCH] = SCENE_EPOCH.toLong()

            // Table 0: sparse `nv.date_text` (7 rows: 1 primary + 6 comparison)
            val t0 = NvJniFrame.H_TABLES
            h[t0 + NvJniFrame.TH_KEY] = NvDateTextTables.DateText.KEY.value()
            h[t0 + NvJniFrame.TH_SLOT] = dateTextTableSlot.toLong()
            h[t0 + NvJniFrame.TH_WORDS] = NvDateTextTables.DateText.WORDS.toLong()
            h[t0 + NvJniFrame.TH_ROW_COUNT] = totalDateTextRows.toLong()
            h[t0 + NvJniFrame.TH_DIRTY_COUNT] = totalDateTextRows.toLong()
            h[t0 + NvJniFrame.TH_ROW_INDEX_DIR_LEN] = 1L
            h[t0 + NvJniFrame.TH_ROW_INDEX_PAGE_COUNT] = 1L

            // Table 1: sparse `nv.typography` (3 rows: primary container, compare container, active compare cell)
            val t1 = NvJniFrame.H_TABLES + NvJniFrame.TABLE_HEADER_STRIDE
            h[t1 + NvJniFrame.TH_KEY] = NvTables.Typography.KEY.value()
            h[t1 + NvJniFrame.TH_SLOT] = typoTableSlot.toLong()
            h[t1 + NvJniFrame.TH_WORDS] = NvTables.Typography.WORDS.toLong()
            h[t1 + NvJniFrame.TH_ROW_COUNT] = 3L
            h[t1 + NvJniFrame.TH_ROW_INDEX_DIR_LEN] = 1L
            h[t1 + NvJniFrame.TH_ROW_INDEX_PAGE_COUNT] = 1L

            val s = arrayOfNulls<ByteBuffer>(NvJniFrame.SLABS_LEN)
            val rows = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_NODE_ROW)

            // Node 1: root -> [Node 2, Node 4]
            val rootOff = ROOT_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF, 0)
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_LEN, 2)
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, NvAbi.PRIMARY_SLOT_NONE.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            // Node 2: primary container -> [Node 3]
            val primContOff = PRIMARY_CONTAINER_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(primContOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, 1 shl typoTableSlot)
            rows.putInt(primContOff + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, ROOT_NODE_ID)
            rows.putInt(primContOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF, 2)
            rows.putInt(primContOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_LEN, 1)
            rows.put(primContOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(primContOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, NvAbi.PRIMARY_SLOT_NONE.toByte())
            rows.put(primContOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            // Node 3: primary nv.date_text
            val primOff = PRIMARY_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(primOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, 1 shl dateTextTableSlot)
            rows.putInt(primOff + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, PRIMARY_CONTAINER_NODE_ID)
            rows.put(primOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(primOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, dateTextTableSlot.toByte())
            rows.put(primOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            // Node 4: compare container -> [Nodes 5..10]
            val cmpContOff = COMPARE_CONTAINER_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(cmpContOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, 1 shl typoTableSlot)
            rows.putInt(cmpContOff + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, ROOT_NODE_ID)
            rows.putInt(cmpContOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF, 3)
            rows.putInt(cmpContOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_LEN, modeCount)
            rows.put(cmpContOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(cmpContOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, NvAbi.PRIMARY_SLOT_NONE.toByte())
            rows.put(cmpContOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            // Nodes 5..10: 6 comparison nv.date_text nodes
            for (m in ShowcaseMode.entries) {
                val idx = compareIndex(m)
                val off = idx * NvRuntimeAbi.SIZEOF_NODE_ROW
                val tableSet = if (idx == activeCompareIndex) {
                    (1 shl dateTextTableSlot) or (1 shl typoTableSlot)
                } else {
                    1 shl dateTextTableSlot
                }
                rows.putInt(off + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, tableSet)
                rows.putInt(off + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, COMPARE_CONTAINER_NODE_ID)
                rows.put(off + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
                rows.put(off + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, dateTextTableSlot.toByte())
                rows.put(off + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())
            }

            val rects = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_LAYOUT_RECT)
            rects.putFloat(ROOT_INDEX * 16 + 8, stageW)
            rects.putFloat(ROOT_INDEX * 16 + 12, stageH)
            rects.putFloat(PRIMARY_CONTAINER_INDEX * 16 + 8, stageW)
            rects.putFloat(PRIMARY_CONTAINER_INDEX * 16 + 12, stageH)
            rects.putFloat(PRIMARY_INDEX * 16 + 0, primaryRect.x)
            rects.putFloat(PRIMARY_INDEX * 16 + 4, primaryRect.y)
            rects.putFloat(PRIMARY_INDEX * 16 + 8, primaryRect.width)
            rects.putFloat(PRIMARY_INDEX * 16 + 12, primaryRect.height)
            rects.putFloat(COMPARE_CONTAINER_INDEX * 16 + 8, stageW)
            rects.putFloat(COMPARE_CONTAINER_INDEX * 16 + 12, stageH)
            for (m in ShowcaseMode.entries) {
                val idx = compareIndex(m)
                val r = checkNotNull(compareRects[m])
                rects.putFloat(idx * 16 + 0, r.x)
                rects.putFloat(idx * 16 + 4, r.y)
                rects.putFloat(idx * 16 + 8, r.width)
                rects.putFloat(idx * 16 + 12, r.height)
            }

            val children = IntArray(2 + 1 + modeCount)
            children[0] = PRIMARY_CONTAINER_NODE_ID
            children[1] = COMPARE_CONTAINER_NODE_ID
            children[2] = PRIMARY_NODE_ID
            for (m in ShowcaseMode.entries) children[3 + m.ordinal] = compareNodeId(m)

            val dirtyIndices = IntArray(totalDateTextRows)
            val dirtyOwners = IntArray(totalDateTextRows)
            dirtyIndices[0] = PRIMARY_INDEX
            dirtyOwners[0] = PRIMARY_NODE_ID
            for (m in ShowcaseMode.entries) {
                dirtyIndices[1 + m.ordinal] = compareIndex(m)
                dirtyOwners[1 + m.ordinal] = compareNodeId(m)
            }

            val movedIndices = IntArray(2 + totalDateTextRows)
            movedIndices[0] = PRIMARY_CONTAINER_INDEX
            movedIndices[1] = COMPARE_CONTAINER_INDEX
            System.arraycopy(dirtyIndices, 0, movedIndices, 2, totalDateTextRows)

            s[NvJniFrame.S_ROWS] = rows
            s[NvJniFrame.S_RECTS] = rects
            s[NvJniFrame.S_TEXT] = textBuf
            s[NvJniFrame.S_CHILDREN] = intBuf(*children)
            s[NvJniFrame.S_DIRTY] = intBuf(*dirtyIndices)
            s[NvJniFrame.S_MOVED] = intBuf(*movedIndices)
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

            // Table 0 slabs (`nv.date_text`)
            val dtWords = NvDateTextTables.DateText.WORDS
            val allDateTextWords = IntArray(totalDateTextRows * dtWords)
            val primRow = encodeDateTextRow(primarySpec, 0, fallbackUtf8.size)
            System.arraycopy(primRow, 0, allDateTextWords, 0, dtWords)
            val dtPage = IntArray(NvAbi.ROW_INDEX_PAGE_LEN)
            dtPage[PRIMARY_INDEX] = 1
            for (m in ShowcaseMode.entries) {
                val row = encodeDateTextRow(config.specFor(m), 0, fallbackUtf8.size)
                System.arraycopy(row, 0, allDateTextWords, (1 + m.ordinal) * dtWords, dtWords)
                dtPage[compareIndex(m)] = 2 + m.ordinal
            }

            val s0 = NvJniFrame.S_TABLES
            s[s0 + NvJniFrame.TS_ROWS] = intBuf(*allDateTextWords)
            s[s0 + NvJniFrame.TS_DIRTY_OWNERS] = intBuf(*dirtyOwners)
            s[s0 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()
            s[s0 + NvJniFrame.TS_OWNERS] = intBuf(*dirtyOwners)
            s[s0 + NvJniFrame.TS_ROW_INDEX_DIR] = intBuf(0)
            s[s0 + NvJniFrame.TS_ROW_INDEX_PAGES] = intBuf(*dtPage)

            // Table 1 slabs (`nv.typography`)
            val tyWords = NvTables.Typography.WORDS
            val allTypoWords = IntArray(3 * tyWords)
            val primaryTypo = encodeTypographyRow(
                colorRgba = STAGE_TEXT_COLOR_RGBA,
                fontSizeDp = PRIMARY_FONT_SIZE_DP,
                fontWeight = PRIMARY_FONT_WEIGHT,
                textAlign = NvTables.Values.TextAlign.LEFT,
            )
            val compareTypo = encodeTypographyRow(
                colorRgba = COMPARE_TEXT_COLOR_RGBA,
                fontSizeDp = COMPARE_FONT_SIZE_DP,
                fontWeight = COMPARE_FONT_WEIGHT,
                textAlign = NvTables.Values.TextAlign.LEFT,
            )
            val activeCompareTypo = encodeTypographyRow(colorRgba = STAGE_TEXT_COLOR_RGBA)
            System.arraycopy(primaryTypo, 0, allTypoWords, 0, tyWords)
            System.arraycopy(compareTypo, 0, allTypoWords, tyWords, tyWords)
            System.arraycopy(activeCompareTypo, 0, allTypoWords, 2 * tyWords, tyWords)

            val typoPage = IntArray(NvAbi.ROW_INDEX_PAGE_LEN)
            typoPage[PRIMARY_CONTAINER_INDEX] = 1
            typoPage[COMPARE_CONTAINER_INDEX] = 2
            typoPage[activeCompareIndex] = 3

            val s1 = NvJniFrame.S_TABLES + NvJniFrame.TABLE_SLAB_STRIDE
            s[s1 + NvJniFrame.TS_ROWS] = intBuf(*allTypoWords)
            s[s1 + NvJniFrame.TS_DIRTY_OWNERS] = intBuf()
            s[s1 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()
            s[s1 + NvJniFrame.TS_OWNERS] = intBuf(
                PRIMARY_CONTAINER_NODE_ID,
                COMPARE_CONTAINER_NODE_ID,
                activeCompareNodeId,
            )
            s[s1 + NvJniFrame.TS_ROW_INDEX_DIR] = intBuf(0)
            s[s1 + NvJniFrame.TS_ROW_INDEX_PAGES] = intBuf(*typoPage)

            return SceneReader().attach(h, s)
        }
    }
}
