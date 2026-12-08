package io.github.nativeview.svg.example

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
import io.github.nativeview.modules.svg.NvSvgAndroidComponent
import io.github.nativeview.modules.svg.SvgPicture
import io.github.nativeview.modules.svg.generated.NvSvgTables
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Arrays
import kotlin.math.max
import kotlin.math.roundToInt

/** In-memory [FrameHost] serving `nv.res.svg_picture` flat resources to [NvSceneRenderer]. */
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
 * Hosts a live [NvSceneRenderer] + [NvSvgAndroidComponent] pair rendering `nv.svg` onto a real
 * Android [FrameLayout] stage via `NvAndroidPaintView`, with an ancestor `nv.typography` node for
 * inherited `currentColor` resolution and `SceneFacts` `layout_direction` for RTL mirroring.
 */
class StageHost(
    context: Context,
    val stageRoot: FrameLayout,
    val density: Float,
) {
    val component: NvSvgAndroidComponent = NvSvgAndroidComponent()
    private val registry: NvAndroidComponentRegistry = NvAndroidComponentRegistry().register(component)
    private val renderer: NvSceneRenderer = NvSceneRenderer(context, stageRoot, density, registry)
    private val frameHost = ShowcaseFrameHost()

    private var frameId: Long = 0L

    var lastWidthDp: Float = DEFAULT_STAGE_WIDTH_DP
        private set
    var lastHeightDp: Float = DEFAULT_STAGE_HEIGHT_DP
        private set
    var lastSvgRect: StageRect = ShowcaseFitMode.Wide.svgRect(DEFAULT_STAGE_WIDTH_DP, DEFAULT_STAGE_HEIGHT_DP)
        private set
    var lastMetrics: PictureMetrics = PictureMetrics(0, 0, 0, false)
        private set
    var lastPictureBytes: ByteArray = ByteArray(0)
        private set
    var isDisposed: Boolean = false
        private set

    fun svgView(): View? = renderer.viewOf(SVG_NODE_ID)

    internal fun containerView(): View? = renderer.viewOf(CONTAINER_NODE_ID)

    /** Encodes [config] into `nv.res.svg_picture` and reconciles a real `NvSceneView` frame. */
    fun apply(config: ShowcaseConfig, widthDp: Float = lastWidthDp, heightDp: Float = lastHeightDp) {
        if (isDisposed) return
        val w = if (widthDp.isFinite() && widthDp > 0f) max(1f, widthDp) else DEFAULT_STAGE_WIDTH_DP
        val h = if (heightDp.isFinite() && heightDp > 0f) max(1f, heightDp) else DEFAULT_STAGE_HEIGHT_DP
        lastWidthDp = w
        lastHeightDp = h
        val rect = config.fitMode.svgRect(w, h)
        lastSvgRect = rect

        val encoded = ShowcasePictures.encode(config)
        lastPictureBytes = encoded.bytes
        lastMetrics = encoded.metrics
        val pictureDirty = frameHost.put(PICTURE_RESOURCE_ID, SvgPicture.KIND, encoded.bytes)

        frameId += 1L
        val reader = buildSvgFrame(
            frameId = frameId,
            stageW = w,
            stageH = h,
            svgRect = rect,
            config = config,
            dirtyPicture = pictureDirty && frameId > 1L,
        )
        renderer.apply(reader, frameHost)
    }

    /** Renders the live `NvAndroidPaintView` into a software ARGB_8888 [Bitmap] matching its fit rect. */
    internal fun renderSnapshot(
        widthPx: Int = (lastSvgRect.width * density).roundToInt(),
        heightPx: Int = (lastSvgRect.height * density).roundToInt(),
    ): Bitmap {
        val view = checkNotNull(svgView()) { "nv.svg view is not realized" }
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
        const val DEFAULT_STAGE_WIDTH_DP: Float = 340f
        const val DEFAULT_STAGE_HEIGHT_DP: Float = 180f
        private const val CAPACITY: Int = 5
        private const val SCENE_EPOCH: Int = 1
        private const val ROOT_INDEX: Int = 1
        private const val CONTAINER_INDEX: Int = 2
        private const val SVG_INDEX: Int = 3
        private const val PICTURE_RESOURCE_ID: Int = 14
        private const val ROOT_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or ROOT_INDEX
        private const val CONTAINER_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or CONTAINER_INDEX
        const val SVG_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or SVG_INDEX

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

        /**
         * Builds a 2-table (`nv.svg` sparse + `nv.typography` sparse) `NvSceneView` frame:
         * - Node 1 (root) -> Node 2 (container with `Typography.COLOR = INHERITED_TEXT_COLOR_RGBA`)
         *   -> Node 3 (`nv.svg` node with optional `TINT`, `MIRROR_DIRECTIONAL`, and `LAYOUT_DIR_*`).
         */
        private fun buildSvgFrame(
            frameId: Long,
            stageW: Float,
            stageH: Float,
            svgRect: StageRect,
            config: ShowcaseConfig,
            dirtyPicture: Boolean,
        ): SceneReader {
            val svgTableSlot = 0
            val typoTableSlot = 1
            val dirtyResources = if (dirtyPicture) intArrayOf(PICTURE_RESOURCE_ID) else IntArray(0)

            val h = LongArray(NvJniFrame.HEADER_LEN)
            h[NvJniFrame.H_SCHEMA] = SceneReader.SCHEMA.value()
            h[NvJniFrame.H_FRAME_ID] = frameId
            h[NvJniFrame.H_NODE_CAPACITY] = CAPACITY.toLong()
            h[NvJniFrame.H_DIRTY_COUNT] = 1L
            h[NvJniFrame.H_MOVED_COUNT] = 2L
            h[NvJniFrame.H_CHILDREN_LEN] = 2L
            h[NvJniFrame.H_TABLE_COUNT] = 2L
            h[NvJniFrame.H_SCENE_EPOCH] = SCENE_EPOCH.toLong()
            h[NvJniFrame.H_DIRTY_RESOURCE_COUNT] = dirtyResources.size.toLong()

            // Table 0: sparse `nv.svg`
            val t0 = NvJniFrame.H_TABLES
            h[t0 + NvJniFrame.TH_KEY] = NvSvgTables.Svg.KEY.value()
            h[t0 + NvJniFrame.TH_SLOT] = svgTableSlot.toLong()
            h[t0 + NvJniFrame.TH_WORDS] = NvSvgTables.Svg.WORDS.toLong()
            h[t0 + NvJniFrame.TH_ROW_COUNT] = 1L
            h[t0 + NvJniFrame.TH_DIRTY_COUNT] = 1L
            h[t0 + NvJniFrame.TH_ROW_INDEX_DIR_LEN] = 1L
            h[t0 + NvJniFrame.TH_ROW_INDEX_PAGE_COUNT] = 1L

            // Table 1: sparse `nv.typography`
            val t1 = NvJniFrame.H_TABLES + NvJniFrame.TABLE_HEADER_STRIDE
            h[t1 + NvJniFrame.TH_KEY] = NvTables.Typography.KEY.value()
            h[t1 + NvJniFrame.TH_SLOT] = typoTableSlot.toLong()
            h[t1 + NvJniFrame.TH_WORDS] = NvTables.Typography.WORDS.toLong()
            h[t1 + NvJniFrame.TH_ROW_COUNT] = 1L
            h[t1 + NvJniFrame.TH_ROW_INDEX_DIR_LEN] = 1L
            h[t1 + NvJniFrame.TH_ROW_INDEX_PAGE_COUNT] = 1L

            val s = arrayOfNulls<ByteBuffer>(NvJniFrame.SLABS_LEN)
            val rows = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_NODE_ROW)

            // Node 1: root -> child [Node 2]
            val rootOff = ROOT_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF, 0)
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_LEN, 1)
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, NvAbi.PRIMARY_SLOT_NONE.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            // Node 2: container holding Typography.COLOR -> child [Node 3]
            val containerOff = CONTAINER_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(containerOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, 1 shl typoTableSlot)
            rows.putInt(containerOff + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, ROOT_NODE_ID)
            rows.putInt(containerOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF, 1)
            rows.putInt(containerOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_LEN, 1)
            rows.put(containerOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(containerOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, NvAbi.PRIMARY_SLOT_NONE.toByte())
            rows.put(containerOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            // Node 3: nv.svg paint leaf
            val svgOff = SVG_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(svgOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, 1 shl svgTableSlot)
            rows.putInt(svgOff + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, CONTAINER_NODE_ID)
            rows.put(svgOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(svgOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, svgTableSlot.toByte())
            rows.put(svgOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            val rects = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_LAYOUT_RECT)
            rects.putFloat(ROOT_INDEX * 16 + 8, stageW)
            rects.putFloat(ROOT_INDEX * 16 + 12, stageH)
            rects.putFloat(CONTAINER_INDEX * 16 + 8, stageW)
            rects.putFloat(CONTAINER_INDEX * 16 + 12, stageH)
            rects.putFloat(SVG_INDEX * 16 + 0, svgRect.x)
            rects.putFloat(SVG_INDEX * 16 + 4, svgRect.y)
            rects.putFloat(SVG_INDEX * 16 + 8, svgRect.width)
            rects.putFloat(SVG_INDEX * 16 + 12, svgRect.height)

            val layoutDir = directBuf(CAPACITY)
            val dirByte = (if (config.isRtl) NvRuntimeAbi.LAYOUT_DIR_RTL else NvRuntimeAbi.LAYOUT_DIR_LTR).toByte()
            layoutDir.put(ROOT_INDEX, dirByte)
            layoutDir.put(CONTAINER_INDEX, dirByte)
            layoutDir.put(SVG_INDEX, dirByte)

            s[NvJniFrame.S_ROWS] = rows
            s[NvJniFrame.S_RECTS] = rects
            s[NvJniFrame.S_TEXT] = directBuf(0)
            s[NvJniFrame.S_CHILDREN] = intBuf(CONTAINER_NODE_ID, SVG_NODE_ID)
            s[NvJniFrame.S_DIRTY] = intBuf(SVG_INDEX)
            s[NvJniFrame.S_MOVED] = intBuf(CONTAINER_INDEX, SVG_INDEX)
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
            s[NvJniFrame.S_FACT_LAYOUT_DIRECTION] = layoutDir
            s[NvJniFrame.S_FACT_BACK_HANDLER] = intBuf(0)

            // Table 0 slabs (`nv.svg`)
            val svgRow = NvSvgTables.Svg.defaults()
            writeField(svgRow, NvSvgTables.Svg.PICTURE, PICTURE_RESOURCE_ID)
            config.tint.packedRgba?.let { tint ->
                writeField(svgRow, NvSvgTables.Svg.TINT, tint)
            }
            writeField(svgRow, NvSvgTables.Svg.MIRROR_DIRECTIONAL, if (config.mirrorDirectional) 1 else 0)

            val svgPage = IntArray(NvAbi.ROW_INDEX_PAGE_LEN)
            svgPage[SVG_INDEX] = 1
            val s0 = NvJniFrame.S_TABLES
            s[s0 + NvJniFrame.TS_ROWS] = intBuf(*svgRow)
            s[s0 + NvJniFrame.TS_DIRTY_OWNERS] = intBuf(SVG_NODE_ID)
            s[s0 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()
            s[s0 + NvJniFrame.TS_OWNERS] = intBuf(SVG_NODE_ID)
            s[s0 + NvJniFrame.TS_ROW_INDEX_DIR] = intBuf(0)
            s[s0 + NvJniFrame.TS_ROW_INDEX_PAGES] = intBuf(*svgPage)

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
