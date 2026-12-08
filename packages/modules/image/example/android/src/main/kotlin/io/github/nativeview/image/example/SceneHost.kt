package io.github.nativeview.image.example

import android.content.Context
import android.view.View
import android.widget.FrameLayout
import android.widget.ImageView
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
import io.github.nativeview.modules.image.ImageSource
import io.github.nativeview.modules.image.NvBitmapCache
import io.github.nativeview.modules.image.NvImageAndroidComponent
import io.github.nativeview.modules.image.generated.NvImageTables
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets

private class ImageShowcaseFrameHost : FrameHost {
    override fun dispatchesSynchronously(): Boolean = true
    override fun pressHit(x: Float, y: Float): Long = FrameHost.PRESS_HIT_UNKNOWN
    override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = NvRuntimeAbi.STATUS_OK
    override fun send(writer: FrameHost.EventWriter): Int = NvRuntimeAbi.STATUS_OK
    override fun resourceKind(): Key64 = ImageSource.KIND

    override fun resource(id: Int): ByteBuffer? {
        val useUri = id >= 11
        val baseId = if (useUri) id - 10 else id
        val preset = ShowcasePreset.entries.firstOrNull { it.resId == baseId } ?: return null
        val asset = PresetAssets.assetFor(preset)
        return (if (useUri) asset.uriResource else asset.encodedResource).duplicate()
    }
}

/**
 * Hosts a live [NvSceneRenderer] + [NvImageAndroidComponent] pair rendering the primary
 * `nv.image` [ImageView] and a 5-fit live comparison strip inside one `NvSceneView` frame.
 */
class StageHost private constructor(
    context: Context,
    val stageRoot: FrameLayout,
    rawDensity: Float,
    val cache: NvBitmapCache,
    private val ownsCache: Boolean,
) {
    constructor(
        context: Context,
        stageRoot: FrameLayout,
        rawDensity: Float,
        cache: NvBitmapCache? = null,
    ) : this(
        context = context,
        stageRoot = stageRoot,
        rawDensity = rawDensity,
        cache = cache ?: NvBitmapCache(16 * 1024 * 1024),
        ownsCache = cache == null,
    )
    val density: Float = if (rawDensity.isFinite() && rawDensity > 0f) rawDensity else 1f
    val component: NvImageAndroidComponent = NvImageAndroidComponent(cache)
    private val registry: NvAndroidComponentRegistry = NvAndroidComponentRegistry().register(component)
    private val renderer: NvSceneRenderer = NvSceneRenderer(context, stageRoot, this.density, registry)
    private val frameHost = ImageShowcaseFrameHost()
    private var frameId: Long = 0L

    var isDisposed: Boolean = false
        private set

    fun primaryImageView(): ImageView? = renderer.viewOf(PRIMARY_NODE_ID) as? ImageView

    fun compareImageView(fit: ShowcaseFit): ImageView? =
        renderer.viewOf(compareNodeId(fit)) as? ImageView

    fun apply(
        config: ShowcaseConfig,
        widthDp: Float = DEFAULT_STAGE_WIDTH_DP,
        heightDp: Float = DEFAULT_STAGE_HEIGHT_DP,
        useDataUri: Boolean = false,
    ) {
        if (isDisposed) return
        frameId += 1L
        val scene = buildImageFrame(frameId, widthDp, heightDp, config, useDataUri)
        renderer.apply(scene, frameHost)
    }

    fun dispose() {
        if (isDisposed) return
        isDisposed = true
        renderer.clear()
        component.clear()
        if (ownsCache) {
            cache.close()
        }
    }

    companion object {
        const val DEFAULT_STAGE_WIDTH_DP = 440f
        const val DEFAULT_STAGE_HEIGHT_DP = 320f

        private const val SCENE_EPOCH = 1
        private const val ROOT_INDEX = 1
        private const val PRIMARY_INDEX = 2
        private const val COMPARE_START_INDEX = 3
        private const val CAPACITY = COMPARE_START_INDEX + 5

        val ROOT_NODE_ID: Int = makeNodeId(ROOT_INDEX)
        val PRIMARY_NODE_ID: Int = makeNodeId(PRIMARY_INDEX)

        fun compareIndex(fit: ShowcaseFit): Int = COMPARE_START_INDEX + fit.ordinal
        fun compareNodeId(fit: ShowcaseFit): Int = makeNodeId(compareIndex(fit))

        private fun makeNodeId(index: Int): Int = (1 shl 24) or index

        private fun directBuf(bytes: Int): ByteBuffer =
            ByteBuffer.allocateDirect(bytes).order(ByteOrder.LITTLE_ENDIAN)

        private fun intBuf(vararg values: Int): ByteBuffer {
            val b = directBuf(values.size * 4)
            for (v in values) b.putInt(v)
            b.flip()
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
                    throw UnsupportedOperationException("TAG_XOR not used in image showcase")
            }
            if (f.hasExplicitBit()) row[0] = row[0] or f.explicitMask()
        }

        private fun writeString(row: IntArray, f: FieldSpec, offset: Int, len: Int) {
            row[f.word] = offset
            row[f.word + 1] = len
        }

        private fun encodeImageRow(
            resId: Int,
            altOff: Int,
            altLen: Int,
            fit: Int,
            sampling: Int,
            tintRgba: Int?,
        ): IntArray {
            val row = NvImageTables.Image.defaults()
            writeField(row, NvImageTables.Image.SRC, resId)
            writeString(row, NvImageTables.Image.ALT, altOff, altLen)
            writeField(row, NvImageTables.Image.FIT, fit)
            writeField(row, NvImageTables.Image.SAMPLING, sampling)
            if (tintRgba != null) {
                writeField(row, NvImageTables.Image.TINT, tintRgba)
            }
            return row
        }

        private fun encodeVisualRow(bgRgba: Int, radiusDp: Float): IntArray {
            val row = NvTables.Visual.defaults()
            writeField(row, NvTables.Visual.BACKGROUND, bgRgba)
            writeField(row, NvTables.Visual.BORDER_RADIUS, java.lang.Float.floatToRawIntBits(radiusDp))
            if (radiusDp > 0f) {
                writeField(row, NvTables.Visual.OVERFLOW_X, NvTables.Values.Overflow.HIDDEN)
                writeField(row, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.HIDDEN)
            }
            return row
        }

        private fun buildImageFrame(
            frameId: Long,
            stageW: Float,
            stageH: Float,
            config: ShowcaseConfig,
            useDataUri: Boolean,
        ): SceneReader {
            val imageSlot = 0
            val visualSlot = 1
            val fits = ShowcaseFit.entries
            val totalImageNodes = 1 + fits.size

            val altUtf8 = config.altText.toByteArray(StandardCharsets.UTF_8)
            val textBuf = directBuf(altUtf8.size)
            textBuf.put(altUtf8)
            textBuf.flip()

            val resId = config.preset.resId + if (useDataUri) 10 else 0

            val h = LongArray(NvJniFrame.HEADER_LEN)
            h[NvJniFrame.H_SCHEMA] = SceneReader.SCHEMA.value()
            h[NvJniFrame.H_FRAME_ID] = frameId
            h[NvJniFrame.H_NODE_CAPACITY] = CAPACITY.toLong()
            h[NvJniFrame.H_TEXT_LEN] = altUtf8.size.toLong()
            h[NvJniFrame.H_DIRTY_COUNT] = totalImageNodes.toLong()
            h[NvJniFrame.H_MOVED_COUNT] = totalImageNodes.toLong()
            h[NvJniFrame.H_CHILDREN_LEN] = totalImageNodes.toLong()
            h[NvJniFrame.H_TABLE_COUNT] = 2L
            h[NvJniFrame.H_SCENE_EPOCH] = SCENE_EPOCH.toLong()

            val t0 = NvJniFrame.H_TABLES
            h[t0 + NvJniFrame.TH_KEY] = NvImageTables.Image.KEY.value()
            h[t0 + NvJniFrame.TH_SLOT] = imageSlot.toLong()
            h[t0 + NvJniFrame.TH_WORDS] = NvImageTables.Image.WORDS.toLong()
            h[t0 + NvJniFrame.TH_ROW_COUNT] = totalImageNodes.toLong()
            h[t0 + NvJniFrame.TH_DIRTY_COUNT] = totalImageNodes.toLong()
            h[t0 + NvJniFrame.TH_ROW_INDEX_DIR_LEN] = 1L
            h[t0 + NvJniFrame.TH_ROW_INDEX_PAGE_COUNT] = 1L

            val t1 = NvJniFrame.H_TABLES + NvJniFrame.TABLE_HEADER_STRIDE
            h[t1 + NvJniFrame.TH_KEY] = NvTables.Visual.KEY.value()
            h[t1 + NvJniFrame.TH_SLOT] = visualSlot.toLong()
            h[t1 + NvJniFrame.TH_WORDS] = NvTables.Visual.WORDS.toLong()
            h[t1 + NvJniFrame.TH_ROW_COUNT] = (1 + totalImageNodes).toLong()
            h[t1 + NvJniFrame.TH_DIRTY_COUNT] = (1 + totalImageNodes).toLong()
            h[t1 + NvJniFrame.TH_ROW_INDEX_DIR_LEN] = 1L
            h[t1 + NvJniFrame.TH_ROW_INDEX_PAGE_COUNT] = 1L

            val s = arrayOfNulls<ByteBuffer>(NvJniFrame.SLABS_LEN)
            val rows = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_NODE_ROW)

            // Root node (1)
            val rootOff = ROOT_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, 1 shl visualSlot)
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF, 0)
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_LEN, totalImageNodes)
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, NvAbi.PRIMARY_SLOT_NONE.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            fun writeImageNodeRow(idx: Int) {
                val off = idx * NvRuntimeAbi.SIZEOF_NODE_ROW
                rows.putInt(off + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, (1 shl imageSlot) or (1 shl visualSlot))
                rows.putInt(off + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, ROOT_NODE_ID)
                rows.put(off + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
                rows.put(off + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, imageSlot.toByte())
                rows.put(off + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())
            }
            writeImageNodeRow(PRIMARY_INDEX)
            for (fit in fits) writeImageNodeRow(compareIndex(fit))

            val rects = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_LAYOUT_RECT)
            rects.putFloat(ROOT_INDEX * 16 + 8, stageW)
            rects.putFloat(ROOT_INDEX * 16 + 12, stageH)

            val pw = config.stage.widthDp.coerceAtMost(stageW - 16f)
            val ph = config.stage.heightDp.coerceAtMost(200f)
            val px = ((stageW - pw) * 0.5f).coerceAtLeast(8f)
            val py = ((208f - ph) * 0.5f).coerceAtLeast(8f)
            rects.putFloat(PRIMARY_INDEX * 16 + 0, px)
            rects.putFloat(PRIMARY_INDEX * 16 + 4, py)
            rects.putFloat(PRIMARY_INDEX * 16 + 8, pw)
            rects.putFloat(PRIMARY_INDEX * 16 + 12, ph)

            val gap = 8f
            val thumbW = ((stageW - 16f - gap * 4f) / 5f).coerceAtLeast(32f)
            val thumbY = 224f
            val thumbH = (stageH - thumbY - 8f).coerceAtLeast(48f)
            for (fit in fits) {
                val idx = compareIndex(fit)
                rects.putFloat(idx * 16 + 0, 8f + fit.ordinal * (thumbW + gap))
                rects.putFloat(idx * 16 + 4, thumbY)
                rects.putFloat(idx * 16 + 8, thumbW)
                rects.putFloat(idx * 16 + 12, thumbH)
            }

            val children = IntArray(totalImageNodes)
            val dirtyIndices = IntArray(totalImageNodes)
            val dirtyOwners = IntArray(totalImageNodes)
            children[0] = PRIMARY_NODE_ID
            dirtyIndices[0] = PRIMARY_INDEX
            dirtyOwners[0] = PRIMARY_NODE_ID
            for (fit in fits) {
                children[1 + fit.ordinal] = compareNodeId(fit)
                dirtyIndices[1 + fit.ordinal] = compareIndex(fit)
                dirtyOwners[1 + fit.ordinal] = compareNodeId(fit)
            }

            s[NvJniFrame.S_ROWS] = rows
            s[NvJniFrame.S_RECTS] = rects
            s[NvJniFrame.S_TEXT] = textBuf
            s[NvJniFrame.S_CHILDREN] = intBuf(*children)
            s[NvJniFrame.S_DIRTY] = intBuf(*dirtyIndices)
            s[NvJniFrame.S_MOVED] = intBuf(*dirtyIndices)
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

            // Table 0: nv.image
            val imgWords = NvImageTables.Image.WORDS
            val allImgWords = IntArray(totalImageNodes * imgWords)
            val primImg = encodeImageRow(resId, 0, altUtf8.size, config.fit.wireValue, config.sampling.wireValue, config.tint.rgba)
            System.arraycopy(primImg, 0, allImgWords, 0, imgWords)
            val imgPage = IntArray(NvAbi.ROW_INDEX_PAGE_LEN)
            imgPage[PRIMARY_INDEX] = 1
            for (fit in fits) {
                val r = encodeImageRow(resId, 0, altUtf8.size, fit.wireValue, config.sampling.wireValue, config.tint.rgba)
                System.arraycopy(r, 0, allImgWords, (1 + fit.ordinal) * imgWords, imgWords)
                imgPage[compareIndex(fit)] = 2 + fit.ordinal
            }
            val s0 = NvJniFrame.S_TABLES
            s[s0 + NvJniFrame.TS_ROWS] = intBuf(*allImgWords)
            s[s0 + NvJniFrame.TS_DIRTY_OWNERS] = intBuf(*dirtyOwners)
            s[s0 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()
            s[s0 + NvJniFrame.TS_OWNERS] = intBuf(*dirtyOwners)
            s[s0 + NvJniFrame.TS_ROW_INDEX_DIR] = intBuf(0)
            s[s0 + NvJniFrame.TS_ROW_INDEX_PAGES] = intBuf(*imgPage)

            // Table 1: nv.visual
            val visWords = NvTables.Visual.WORDS
            val visCount = 1 + totalImageNodes
            val allVisWords = IntArray(visCount * visWords)
            val visOwners = IntArray(visCount)
            val visPage = IntArray(NvAbi.ROW_INDEX_PAGE_LEN)
            System.arraycopy(encodeVisualRow(STAGE_BACKDROP_RGBA, 0f), 0, allVisWords, 0, visWords)
            visOwners[0] = ROOT_NODE_ID
            visPage[ROOT_INDEX] = 1

            System.arraycopy(encodeVisualRow(STAGE_BACKDROP_RGBA, config.cornerRadiusDp), 0, allVisWords, visWords, visWords)
            visOwners[1] = PRIMARY_NODE_ID
            visPage[PRIMARY_INDEX] = 2

            for (fit in fits) {
                System.arraycopy(encodeVisualRow(STAGE_BACKDROP_RGBA, 0f), 0, allVisWords, (2 + fit.ordinal) * visWords, visWords)
                visOwners[2 + fit.ordinal] = compareNodeId(fit)
                visPage[compareIndex(fit)] = 3 + fit.ordinal
            }
            val s1 = NvJniFrame.S_TABLES + NvJniFrame.TABLE_SLAB_STRIDE
            s[s1 + NvJniFrame.TS_ROWS] = intBuf(*allVisWords)
            s[s1 + NvJniFrame.TS_DIRTY_OWNERS] = intBuf(*visOwners)
            s[s1 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()
            s[s1 + NvJniFrame.TS_OWNERS] = intBuf(*visOwners)
            s[s1 + NvJniFrame.TS_ROW_INDEX_DIR] = intBuf(0)
            s[s1 + NvJniFrame.TS_ROW_INDEX_PAGES] = intBuf(*visPage)

            return SceneReader().attach(h, s)
        }
    }
}
