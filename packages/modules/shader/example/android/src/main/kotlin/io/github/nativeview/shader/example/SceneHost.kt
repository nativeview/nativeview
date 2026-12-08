package io.github.nativeview.shader.example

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
import io.github.nativeview.modules.shader.NvShaderAndroidComponent
import io.github.nativeview.modules.shader.ShaderRuntimeCache
import io.github.nativeview.modules.shader.ShaderUniforms
import io.github.nativeview.modules.shader.generated.NvShaderTables
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Arrays
import kotlin.math.max

/** In-memory [FrameHost] serving `nv.res.shader_uniforms` flat resources to [NvSceneRenderer]. */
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
 * Hosts a live [NvSceneRenderer] + [NvShaderAndroidComponent] pair rendering `nv.shader` onto a
 * real Android [FrameLayout] stage via `NvAndroidPaintView`.
 */
class StageHost(
    context: Context,
    val stageRoot: FrameLayout,
    density: Float,
) {
    val runtimeCache: ShaderRuntimeCache = ShaderRuntimeCache()
    val component: NvShaderAndroidComponent = NvShaderAndroidComponent(runtimeCache)
    private val registry: NvAndroidComponentRegistry = NvAndroidComponentRegistry().register(component)
    private val renderer: NvSceneRenderer = NvSceneRenderer(context, stageRoot, density, registry)
    private val frameHost = ShowcaseFrameHost()

    internal var frameId: Long = 0L
        private set
    private var lastEncodedUniforms: ByteArray = ByteArray(0)

    var lastWidthDp: Float = DEFAULT_STAGE_WIDTH_DP
        private set
    var lastHeightDp: Float = DEFAULT_STAGE_HEIGHT_DP
        private set
    var isDisposed: Boolean = false
        private set

    fun shaderView(): View? = renderer.viewOf(SHADER_NODE_ID)

    fun lastUniformBytes(): ByteArray = lastEncodedUniforms

    /** Publishes [config] as a real `NvSceneView` frame and reconciles it through [NvSceneRenderer]. */
    fun apply(config: ShowcaseConfig, widthDp: Float = lastWidthDp, heightDp: Float = lastHeightDp) {
        if (isDisposed) return
        val w = if (widthDp.isFinite() && widthDp > 0f) max(1f, widthDp) else DEFAULT_STAGE_WIDTH_DP
        val h = if (heightDp.isFinite() && heightDp > 0f) max(1f, heightDp) else DEFAULT_STAGE_HEIGHT_DP
        lastWidthDp = w
        lastHeightDp = h

        val uniformBytes = config.encodeUniforms()
        lastEncodedUniforms = uniformBytes
        val uniformsDirty = frameHost.put(UNIFORMS_RESOURCE_ID, ShaderUniforms.KIND, uniformBytes)

        frameId += 1L
        val reader = buildShaderFrame(
            frameId = frameId,
            widthDp = w,
            heightDp = h,
            config = config,
            dirtyUniforms = uniformsDirty && frameId > 1L,
        )
        renderer.apply(reader, frameHost)
    }

    /** Renders the live `NvAndroidPaintView` into a software ARGB_8888 [Bitmap] for verification. */
    internal fun renderSnapshot(widthPx: Int = 96, heightPx: Int = 64): Bitmap {
        val view = checkNotNull(shaderView()) { "nv.shader view is not realized" }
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
        private const val SHADER_INDEX: Int = 2
        private const val UNIFORMS_RESOURCE_ID: Int = 10
        private const val ROOT_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or ROOT_INDEX
        const val SHADER_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or SHADER_INDEX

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

                OptEncoding.TAG_XOR ->
                    throw UnsupportedOperationException("TAG_XOR field encoding is not used by showcase tables")

                OptEncoding.WIDE_BIT -> {
                    row[f.word] = row[f.word] or (1 shl f.shift)
                    row[f.valWord] = value
                }
            }
            if (f.hasExplicitBit()) row[0] = row[0] or f.explicitMask()
        }

        /** Builds a minimal 2-table (`nv.shader` sparse + `nv.visual` dense) `NvSceneView` frame. */
        private fun buildShaderFrame(
            frameId: Long,
            widthDp: Float,
            heightDp: Float,
            config: ShowcaseConfig,
            dirtyUniforms: Boolean,
        ): SceneReader {
            val shaderTableSlot = 0
            val visualTableSlot = 1
            val dirtyResources = if (dirtyUniforms) intArrayOf(UNIFORMS_RESOURCE_ID) else IntArray(0)

            val h = LongArray(NvJniFrame.HEADER_LEN)
            h[NvJniFrame.H_SCHEMA] = SceneReader.SCHEMA.value()
            h[NvJniFrame.H_FRAME_ID] = frameId
            h[NvJniFrame.H_NODE_CAPACITY] = CAPACITY.toLong()
            h[NvJniFrame.H_DIRTY_COUNT] = 1L
            h[NvJniFrame.H_CHILDREN_LEN] = 1L
            h[NvJniFrame.H_TABLE_COUNT] = 2L
            h[NvJniFrame.H_SCENE_EPOCH] = SCENE_EPOCH.toLong()
            h[NvJniFrame.H_DIRTY_RESOURCE_COUNT] = dirtyResources.size.toLong()

            // Table 0: sparse `nv.shader`
            val t0 = NvJniFrame.H_TABLES
            h[t0 + NvJniFrame.TH_KEY] = NvShaderTables.Shader.KEY.value()
            h[t0 + NvJniFrame.TH_SLOT] = shaderTableSlot.toLong()
            h[t0 + NvJniFrame.TH_WORDS] = NvShaderTables.Shader.WORDS.toLong()
            h[t0 + NvJniFrame.TH_ROW_COUNT] = 1L
            h[t0 + NvJniFrame.TH_ROW_INDEX_DIR_LEN] = 1L
            h[t0 + NvJniFrame.TH_ROW_INDEX_PAGE_COUNT] = 1L

            // Table 1: dense `nv.visual`
            val t1 = NvJniFrame.H_TABLES + NvJniFrame.TABLE_HEADER_STRIDE
            h[t1 + NvJniFrame.TH_KEY] = NvTables.Visual.KEY.value()
            h[t1 + NvJniFrame.TH_SLOT] = visualTableSlot.toLong()
            h[t1 + NvJniFrame.TH_WORDS] = NvTables.Visual.WORDS.toLong()
            h[t1 + NvJniFrame.TH_ROW_COUNT] = CAPACITY.toLong()

            val s = arrayOfNulls<ByteBuffer>(NvJniFrame.SLABS_LEN)
            val rows = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_NODE_ROW)
            val rootOff = ROOT_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF, 0)
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_LEN, 1)
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, NvAbi.PRIMARY_SLOT_NONE.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            val shaderOff = SHADER_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(
                shaderOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET,
                (1 shl shaderTableSlot) or (1 shl visualTableSlot),
            )
            rows.putInt(shaderOff + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, ROOT_NODE_ID)
            rows.put(shaderOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(shaderOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, shaderTableSlot.toByte())
            rows.put(shaderOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            val rects = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_LAYOUT_RECT)
            rects.putFloat(ROOT_INDEX * 16 + 8, widthDp)
            rects.putFloat(ROOT_INDEX * 16 + 12, heightDp)
            rects.putFloat(SHADER_INDEX * 16 + 8, widthDp)
            rects.putFloat(SHADER_INDEX * 16 + 12, heightDp)

            s[NvJniFrame.S_ROWS] = rows
            s[NvJniFrame.S_RECTS] = rects
            s[NvJniFrame.S_TEXT] = directBuf(0)
            s[NvJniFrame.S_CHILDREN] = intBuf(SHADER_NODE_ID)
            s[NvJniFrame.S_DIRTY] = intBuf(SHADER_INDEX)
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

            // Table 0 slabs (`nv.shader`)
            val shaderRow = NvShaderTables.Shader.defaults()
            writeField(shaderRow, NvShaderTables.Shader.PRESET, config.preset.wireValue)
            writeField(shaderRow, NvShaderTables.Shader.SOURCE, 0)
            writeField(shaderRow, NvShaderTables.Shader.UNIFORMS, UNIFORMS_RESOURCE_ID)
            writeField(shaderRow, NvShaderTables.Shader.TIME_S, java.lang.Float.floatToRawIntBits(config.sanitizedTimeS))
            writeField(shaderRow, NvShaderTables.Shader.SHADER_FLAGS, config.shaderFlags)

            val page = IntArray(NvAbi.ROW_INDEX_PAGE_LEN)
            page[SHADER_INDEX] = 1 // row 0 + 1
            val s0 = NvJniFrame.S_TABLES
            s[s0 + NvJniFrame.TS_ROWS] = intBuf(*shaderRow)
            s[s0 + NvJniFrame.TS_DIRTY_OWNERS] = intBuf()
            s[s0 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()
            s[s0 + NvJniFrame.TS_OWNERS] = intBuf(SHADER_NODE_ID)
            s[s0 + NvJniFrame.TS_ROW_INDEX_DIR] = intBuf(0)
            s[s0 + NvJniFrame.TS_ROW_INDEX_PAGES] = intBuf(*page)

            // Table 1 slabs (`nv.visual`, dense)
            val visualWords = IntArray(CAPACITY * NvTables.Visual.WORDS)
            val visualRow = NvTables.Visual.defaults()
            writeField(
                visualRow,
                NvTables.Visual.BORDER_RADIUS,
                java.lang.Float.floatToRawIntBits(if (config.clipToBounds) config.cornerRadiusDp else 0f),
            )
            writeField(visualRow, NvTables.Visual.CORNER_CURVE, config.cornerCurve.wireValue)
            System.arraycopy(visualRow, 0, visualWords, SHADER_INDEX * NvTables.Visual.WORDS, visualRow.size)

            val s1 = NvJniFrame.S_TABLES + NvJniFrame.TABLE_SLAB_STRIDE
            s[s1 + NvJniFrame.TS_ROWS] = intBuf(*visualWords)
            s[s1 + NvJniFrame.TS_DIRTY_OWNERS] = intBuf()
            s[s1 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()

            return SceneReader().attach(h, s)
        }
    }
}
