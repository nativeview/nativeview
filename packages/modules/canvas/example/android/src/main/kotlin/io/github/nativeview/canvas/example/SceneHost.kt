package io.github.nativeview.canvas.example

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
import io.github.nativeview.modules.canvas.DrawList
import io.github.nativeview.modules.canvas.NvCanvasAndroidComponent
import io.github.nativeview.modules.canvas.generated.NvCanvasTables
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Arrays
import kotlin.math.max
import kotlin.math.roundToInt

/** In-memory [FrameHost] serving `nv.res.draw_list` flat resources to [NvSceneRenderer]. */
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
 * Hosts a live [NvSceneRenderer] + [NvCanvasAndroidComponent] pair rendering `nv.canvas` onto a
 * real Android [FrameLayout] stage via `NvAndroidPaintView`.
 */
class StageHost(
    context: Context,
    val stageRoot: FrameLayout,
    val density: Float,
) {
    val component: NvCanvasAndroidComponent = NvCanvasAndroidComponent()
    private val registry: NvAndroidComponentRegistry = NvAndroidComponentRegistry().register(component)
    private val renderer: NvSceneRenderer = NvSceneRenderer(context, stageRoot, density, registry)
    private val frameHost = ShowcaseFrameHost()

    private var frameId: Long = 0L

    var generation: Int = 0
        private set
    var lastWidthDp: Float = DEFAULT_STAGE_WIDTH_DP
        private set
    var lastHeightDp: Float = DEFAULT_STAGE_HEIGHT_DP
        private set
    var lastMetrics: DrawListMetrics = DrawListMetrics(0, 0, 0)
        private set
    var lastDrawListBytes: ByteArray = ByteArray(0)
        private set
    var isDisposed: Boolean = false
        private set

    fun canvasView(): View? = renderer.viewOf(CANVAS_NODE_ID)

    /** Encodes [config] into `nv.res.draw_list` and reconciles a real `NvSceneView` frame. */
    fun apply(config: ShowcaseConfig, widthDp: Float = lastWidthDp, heightDp: Float = lastHeightDp) {
        if (isDisposed) return
        val w = if (widthDp.isFinite() && widthDp > 0f) max(1f, widthDp) else DEFAULT_STAGE_WIDTH_DP
        val h = if (heightDp.isFinite() && heightDp > 0f) max(1f, heightDp) else DEFAULT_STAGE_HEIGHT_DP
        lastWidthDp = w
        lastHeightDp = h

        val encoded = ShowcaseScenes.encode(config, w, h)
        lastDrawListBytes = encoded.bytes
        lastMetrics = encoded.metrics
        val drawListDirty = frameHost.put(DRAW_LIST_RESOURCE_ID, DrawList.KIND, encoded.bytes)

        generation += 1
        frameId += 1L
        val reader = buildCanvasFrame(
            frameId = frameId,
            widthDp = w,
            heightDp = h,
            generation = generation,
            dirtyDrawList = drawListDirty && frameId > 1L,
        )
        renderer.apply(reader, frameHost)
    }

    /** Renders the live `NvAndroidPaintView` into a software ARGB_8888 [Bitmap] for verification. */
    internal fun renderSnapshot(
        widthPx: Int = (lastWidthDp * density).roundToInt(),
        heightPx: Int = (lastHeightDp * density).roundToInt(),
    ): Bitmap {
        val view = checkNotNull(canvasView()) { "nv.canvas view is not realized" }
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
            view.draw(Canvas(bmp))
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
        const val DEFAULT_STAGE_WIDTH_DP: Float = 320f
        const val DEFAULT_STAGE_HEIGHT_DP: Float = 200f
        private const val CAPACITY: Int = 4
        private const val SCENE_EPOCH: Int = 1
        private const val ROOT_INDEX: Int = 1
        private const val CANVAS_INDEX: Int = 2
        private const val DRAW_LIST_RESOURCE_ID: Int = 12
        private const val ROOT_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or ROOT_INDEX
        const val CANVAS_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or CANVAS_INDEX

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

        /** Builds a minimal `nv.canvas` sparse-table `NvSceneView` frame. */
        private fun buildCanvasFrame(
            frameId: Long,
            widthDp: Float,
            heightDp: Float,
            generation: Int,
            dirtyDrawList: Boolean,
        ): SceneReader {
            val canvasTableSlot = 0
            val dirtyResources = if (dirtyDrawList) intArrayOf(DRAW_LIST_RESOURCE_ID) else IntArray(0)

            val h = LongArray(NvJniFrame.HEADER_LEN)
            h[NvJniFrame.H_SCHEMA] = SceneReader.SCHEMA.value()
            h[NvJniFrame.H_FRAME_ID] = frameId
            h[NvJniFrame.H_NODE_CAPACITY] = CAPACITY.toLong()
            h[NvJniFrame.H_DIRTY_COUNT] = 1L
            h[NvJniFrame.H_CHILDREN_LEN] = 1L
            h[NvJniFrame.H_TABLE_COUNT] = 1L
            h[NvJniFrame.H_SCENE_EPOCH] = SCENE_EPOCH.toLong()
            h[NvJniFrame.H_DIRTY_RESOURCE_COUNT] = dirtyResources.size.toLong()

            val t0 = NvJniFrame.H_TABLES
            h[t0 + NvJniFrame.TH_KEY] = NvCanvasTables.Canvas.KEY.value()
            h[t0 + NvJniFrame.TH_SLOT] = canvasTableSlot.toLong()
            h[t0 + NvJniFrame.TH_WORDS] = NvCanvasTables.Canvas.WORDS.toLong()
            h[t0 + NvJniFrame.TH_ROW_COUNT] = 1L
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

            val canvasOff = CANVAS_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(canvasOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, 1 shl canvasTableSlot)
            rows.putInt(canvasOff + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, ROOT_NODE_ID)
            rows.put(canvasOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(canvasOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, canvasTableSlot.toByte())
            rows.put(canvasOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            val rects = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_LAYOUT_RECT)
            rects.putFloat(ROOT_INDEX * 16 + 8, widthDp)
            rects.putFloat(ROOT_INDEX * 16 + 12, heightDp)
            rects.putFloat(CANVAS_INDEX * 16 + 8, widthDp)
            rects.putFloat(CANVAS_INDEX * 16 + 12, heightDp)

            s[NvJniFrame.S_ROWS] = rows
            s[NvJniFrame.S_RECTS] = rects
            s[NvJniFrame.S_TEXT] = directBuf(0)
            s[NvJniFrame.S_CHILDREN] = intBuf(CANVAS_NODE_ID)
            s[NvJniFrame.S_DIRTY] = intBuf(CANVAS_INDEX)
            s[NvJniFrame.S_MOVED] = directBuf(0)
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

            val canvasRow = NvCanvasTables.Canvas.defaults()
            writeField(canvasRow, NvCanvasTables.Canvas.DRAW_LIST, DRAW_LIST_RESOURCE_ID)
            writeField(canvasRow, NvCanvasTables.Canvas.GENERATION, generation)

            val page = IntArray(NvAbi.ROW_INDEX_PAGE_LEN)
            page[CANVAS_INDEX] = 1
            val s0 = NvJniFrame.S_TABLES
            s[s0 + NvJniFrame.TS_ROWS] = intBuf(*canvasRow)
            s[s0 + NvJniFrame.TS_DIRTY_OWNERS] = intBuf()
            s[s0 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()
            s[s0 + NvJniFrame.TS_OWNERS] = intBuf(CANVAS_NODE_ID)
            s[s0 + NvJniFrame.TS_ROW_INDEX_DIR] = intBuf(0)
            s[s0 + NvJniFrame.TS_ROW_INDEX_PAGES] = intBuf(*page)

            return SceneReader().attach(h, s)
        }
    }
}
