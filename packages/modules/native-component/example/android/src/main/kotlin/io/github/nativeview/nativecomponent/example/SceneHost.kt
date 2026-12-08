package io.github.nativeview.nativecomponent.example

import android.content.Context
import android.view.View
import android.widget.FrameLayout
import io.github.nativeview.android.NvAndroidComponentRegistry
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FieldSpec
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.OptEncoding
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvJniFrame
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.nativecomponent.NvNativeComponentAndroidComponent
import io.github.nativeview.modules.nativecomponent.NvNativeComponentRegistry
import io.github.nativeview.modules.nativecomponent.generated.NvNativeComponentTables.NativeComponent
import java.nio.BufferOverflowException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets

/** Captured raw custom event delivered through `EventRingWriter` -> `FrameHost.send`. */
data class RecordedCustomEvent(
    val nodeId: Int,
    val name: String,
    val payload: ByteArray,
    val flags: Int,
)

private class ShowcaseFrameHost(
    private var onRate: ((RatingCardRateEvent) -> Unit)?,
    private var onReset: (() -> Unit)?,
) : FrameHost {
    private val resources = HashMap<Int, ByteArray>()
    private var lastResourceKind: Key64 = Key64.ZERO
    private var nextResId: Int = 1

    private var ratingPropsResId: Int = 0
    private var ratingPropsBytes: ByteArray? = null

    private var bannerPropsResId: Int = 0

    val customEvents = ArrayList<RecordedCustomEvent>()

    fun putRatingProps(props: RatingCardProps): Int {
        val encoded = ShowcaseCodec.encodeRatingCardPropsWords(props)
        val prev = ratingPropsBytes
        if (prev == null || !prev.contentEquals(encoded)) {
            if (ratingPropsResId != 0) resources.remove(ratingPropsResId)
            ratingPropsResId = allocateResId()
            ratingPropsBytes = encoded
            resources[ratingPropsResId] = encoded
        }
        return ratingPropsResId
    }

    fun ensureBannerProps(): Int {
        if (bannerPropsResId == 0) {
            bannerPropsResId = allocateResId()
            resources[bannerPropsResId] = ShowcaseCodec.encodeBannerPropsWords(
                reason = "unregistered-fallback",
                label = UNREGISTERED_BANNER_COMPONENT,
            )
        }
        return bannerPropsResId
    }

    fun clear() {
        resources.clear()
        ratingPropsBytes = null
        ratingPropsResId = 0
        bannerPropsResId = 0
        onRate = null
        onReset = null
    }

    private fun allocateResId(): Int {
        val id = nextResId
        nextResId = if (nextResId == Int.MAX_VALUE) 1 else nextResId + 1
        return id
    }

    override fun dispatchesSynchronously(): Boolean = true

    override fun pressHit(x: Float, y: Float): Long = FrameHost.PRESS_HIT_UNKNOWN

    override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = NvRuntimeAbi.STATUS_OK

    override fun send(writer: FrameHost.EventWriter): Int {
        val ring = encodeRing(writer)
        val reader = EventRingReader().attach(ring.buffer(), 0, ring.length())
        for (i in 0 until reader.count()) {
            val flags = reader.flags(i)
            if ((flags and NvAbi.EVENT_FLAG_CUSTOM_NAMED) == 0) continue
            val name = reader.customName(i)
            val data = reader.customData(i)
            customEvents.add(RecordedCustomEvent(reader.node(i), name, data.copyOf(), flags))
            when (name) {
                EVENT_ON_RATE -> onRate?.invoke(ShowcaseCodec.decodeRateEvent(data))
                EVENT_ON_RESET -> onReset?.invoke()
            }
        }
        return NvRuntimeAbi.STATUS_OK
    }

    override fun resource(id: Int): ByteBuffer? {
        val bytes = resources[id]
        if (id == 0 || bytes == null) {
            lastResourceKind = Key64.ZERO
            return null
        }
        lastResourceKind = NativeComponent.PROPS_RESOURCE_KIND
        return ByteBuffer.wrap(bytes)
    }

    override fun resourceKind(): Key64 = lastResourceKind

    private fun encodeRing(writer: FrameHost.EventWriter): EventRingWriter {
        var capacity = 4096
        while (true) {
            val ring = EventRingWriter(ByteBuffer.allocate(capacity), 1)
            try {
                writer.write(ring)
                return ring
            } catch (overflow: BufferOverflowException) {
                if (capacity >= 262_144) throw overflow
                capacity *= 4
            }
        }
    }
}

/**
 * Hosts a live [NvSceneRenderer] + [NvNativeComponentAndroidComponent] + [NvNativeComponentRegistry]
 * mounting both the registered `RatingCard` view and the unregistered `LegacyUnregisteredBanner`
 * placeholder inside a real `NvSceneView` frame.
 */
class StageHost(
    context: Context,
    val stageRoot: FrameLayout,
    rawDensity: Float,
    onRate: (RatingCardRateEvent) -> Unit,
    onReset: () -> Unit,
) {
    val density: Float = if (rawDensity.isFinite() && rawDensity > 0f) rawDensity else 1f
    val factory: RatingCardFactory = RatingCardFactory()
    val componentRegistry: NvNativeComponentRegistry = NvNativeComponentRegistry()
        .register(RATING_CARD_COMPONENT, factory)
    val component: NvNativeComponentAndroidComponent = NvNativeComponentAndroidComponent(componentRegistry)
    private val backendRegistry: NvAndroidComponentRegistry = NvAndroidComponentRegistry().register(component)
    private val renderer: NvSceneRenderer = NvSceneRenderer(context, stageRoot, this.density, backendRegistry)
    private val frameHost = ShowcaseFrameHost(onRate, onReset)
    private var frameId: Long = 0L

    var isDisposed: Boolean = false
        private set

    internal var lastScene: SceneReader? = null
        private set

    val recordedCustomEvents: List<RecordedCustomEvent>
        get() = frameHost.customEvents

    fun ratingCardView(): RatingCardView? = renderer.viewOf(RATING_CARD_NODE_ID) as? RatingCardView

    fun bannerView(): View? = renderer.viewOf(BANNER_NODE_ID)

    fun apply(
        state: ShowcaseState,
        widthDp: Float = DEFAULT_STAGE_WIDTH_DP,
        heightDp: Float = DEFAULT_STAGE_HEIGHT_DP,
    ) {
        if (isDisposed) return
        val w = if (widthDp.isFinite() && widthDp > 0f) widthDp else DEFAULT_STAGE_WIDTH_DP
        val h = if (heightDp.isFinite() && heightDp > 0f) heightDp else DEFAULT_STAGE_HEIGHT_DP
        val ratingPropsResId = frameHost.putRatingProps(state.toRatingCardProps())
        val bannerPropsResId = frameHost.ensureBannerProps()
        frameId += 1L
        val scene = buildShowcaseFrame(
            frameId = frameId,
            stageW = w,
            stageH = h,
            ratingPropsResId = ratingPropsResId,
            bannerPropsResId = bannerPropsResId,
        )
        lastScene = scene
        renderer.apply(scene, frameHost)
    }

    fun dispose() {
        if (isDisposed) return
        isDisposed = true
        renderer.clear()
        component.clear()
        frameHost.clear()
        lastScene = null
    }

    companion object {
        const val DEFAULT_STAGE_WIDTH_DP: Float = 360f
        const val DEFAULT_STAGE_HEIGHT_DP: Float = 248f

        private const val SCENE_EPOCH: Int = 1
        private const val ROOT_INDEX: Int = 1
        private const val RATING_CARD_INDEX: Int = 2
        private const val BANNER_INDEX: Int = 3
        private const val CAPACITY: Int = 8

        private const val STAGE_BACKDROP_RGBA: Int = 0xFF20110B.toInt() // rgb(11, 17, 32)

        val ROOT_NODE_ID: Int = makeNodeId(ROOT_INDEX)
        val RATING_CARD_NODE_ID: Int = makeNodeId(RATING_CARD_INDEX)
        val BANNER_NODE_ID: Int = makeNodeId(BANNER_INDEX)

        private fun makeNodeId(index: Int): Int = (1 shl SceneReader.INDEX_BITS) or index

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
                    row[f.word] = (row[f.word] and (mask shl f.shift).inv()) or
                        ((((value shl 1) or 1) and mask) shl f.shift)

                OptEncoding.PLUS_ONE ->
                    row[f.word] = (row[f.word] and (mask shl f.shift).inv()) or (((value + 1) and mask) shl f.shift)

                OptEncoding.WIDE_BIT -> {
                    row[f.word] = row[f.word] or (1 shl f.shift)
                    row[f.valWord] = value
                }

                OptEncoding.TAG_XOR ->
                    throw UnsupportedOperationException("TAG_XOR not used in native-component showcase")
            }
            if (f.hasExplicitBit()) row[0] = row[0] or f.explicitMask()
        }

        private fun writeString(row: IntArray, f: FieldSpec, offset: Int, len: Int) {
            row[f.word] = offset
            row[f.word + 1] = len
        }

        private fun encodeNativeComponentRow(nameOff: Int, nameLen: Int, propsResId: Int): IntArray {
            val row = NativeComponent.defaults()
            writeString(row, NativeComponent.COMPONENT, nameOff, nameLen)
            writeField(row, NativeComponent.PROPS, propsResId)
            return row
        }

        private fun encodeVisualBackdropRow(bgRgba: Int): IntArray {
            val row = NvTables.Visual.defaults()
            writeField(row, NvTables.Visual.BACKGROUND, bgRgba)
            return row
        }

        private fun buildShowcaseFrame(
            frameId: Long,
            stageW: Float,
            stageH: Float,
            ratingPropsResId: Int,
            bannerPropsResId: Int,
        ): SceneReader {
            val nativeCompSlot = 0
            val visualSlot = 1

            val ratingNameUtf8 = RATING_CARD_COMPONENT.toByteArray(StandardCharsets.UTF_8)
            val bannerNameUtf8 = UNREGISTERED_BANNER_COMPONENT.toByteArray(StandardCharsets.UTF_8)
            val textBuf = directBuf(ratingNameUtf8.size + bannerNameUtf8.size)
            textBuf.put(ratingNameUtf8)
            textBuf.put(bannerNameUtf8)
            textBuf.flip()

            val h = LongArray(NvJniFrame.HEADER_LEN)
            h[NvJniFrame.H_SCHEMA] = SceneReader.SCHEMA.value()
            h[NvJniFrame.H_FRAME_ID] = frameId
            h[NvJniFrame.H_NODE_CAPACITY] = CAPACITY.toLong()
            h[NvJniFrame.H_TEXT_LEN] = (ratingNameUtf8.size + bannerNameUtf8.size).toLong()
            h[NvJniFrame.H_DIRTY_COUNT] = 2L
            h[NvJniFrame.H_MOVED_COUNT] = 3L
            h[NvJniFrame.H_CHILDREN_LEN] = 2L
            h[NvJniFrame.H_TABLE_COUNT] = 2L
            h[NvJniFrame.H_SCENE_EPOCH] = SCENE_EPOCH.toLong()

            // Table 0: sparse `nv.native_component` (2 rows: RatingCard + LegacyUnregisteredBanner)
            val t0 = NvJniFrame.H_TABLES
            h[t0 + NvJniFrame.TH_KEY] = NativeComponent.KEY.value()
            h[t0 + NvJniFrame.TH_SLOT] = nativeCompSlot.toLong()
            h[t0 + NvJniFrame.TH_WORDS] = NativeComponent.WORDS.toLong()
            h[t0 + NvJniFrame.TH_ROW_COUNT] = 2L
            h[t0 + NvJniFrame.TH_DIRTY_COUNT] = 2L
            h[t0 + NvJniFrame.TH_ROW_INDEX_DIR_LEN] = 1L
            h[t0 + NvJniFrame.TH_ROW_INDEX_PAGE_COUNT] = 1L

            // Table 1: sparse `nv.visual` (root backdrop)
            val t1 = NvJniFrame.H_TABLES + NvJniFrame.TABLE_HEADER_STRIDE
            h[t1 + NvJniFrame.TH_KEY] = NvTables.Visual.KEY.value()
            h[t1 + NvJniFrame.TH_SLOT] = visualSlot.toLong()
            h[t1 + NvJniFrame.TH_WORDS] = NvTables.Visual.WORDS.toLong()
            h[t1 + NvJniFrame.TH_ROW_COUNT] = 1L
            h[t1 + NvJniFrame.TH_DIRTY_COUNT] = 1L
            h[t1 + NvJniFrame.TH_ROW_INDEX_DIR_LEN] = 1L
            h[t1 + NvJniFrame.TH_ROW_INDEX_PAGE_COUNT] = 1L

            val s = arrayOfNulls<ByteBuffer>(NvJniFrame.SLABS_LEN)
            val rows = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_NODE_ROW)

            // Node 1: root -> [Node 2, Node 3]
            val rootOff = ROOT_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, 1 shl visualSlot)
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF, 0)
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_LEN, 2)
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, NvAbi.PRIMARY_SLOT_NONE.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            // Node 2: registered `RatingCard`
            val cardOff = RATING_CARD_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(cardOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, 1 shl nativeCompSlot)
            rows.putInt(cardOff + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, ROOT_NODE_ID)
            rows.put(cardOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(cardOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, nativeCompSlot.toByte())
            rows.put(cardOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            // Node 3: unregistered `LegacyUnregisteredBanner`
            val bannerOff = BANNER_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(bannerOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, 1 shl nativeCompSlot)
            rows.putInt(bannerOff + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, ROOT_NODE_ID)
            rows.put(bannerOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(bannerOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, nativeCompSlot.toByte())
            rows.put(bannerOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            val pad = 12f
            val gap = 12f
            val innerW = (stageW - pad * 2f).coerceAtLeast(80f)
            val bannerH = 56f.coerceAtMost((stageH - pad * 2f - gap) * 0.35f).coerceAtLeast(36f)
            val cardH = (stageH - pad * 2f - gap - bannerH).coerceAtLeast(88f)
            val bannerY = pad + cardH + gap

            val rects = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_LAYOUT_RECT)
            rects.putFloat(ROOT_INDEX * 16 + 8, stageW)
            rects.putFloat(ROOT_INDEX * 16 + 12, stageH)

            rects.putFloat(RATING_CARD_INDEX * 16 + 0, pad)
            rects.putFloat(RATING_CARD_INDEX * 16 + 4, pad)
            rects.putFloat(RATING_CARD_INDEX * 16 + 8, innerW)
            rects.putFloat(RATING_CARD_INDEX * 16 + 12, cardH)

            rects.putFloat(BANNER_INDEX * 16 + 0, pad)
            rects.putFloat(BANNER_INDEX * 16 + 4, bannerY)
            rects.putFloat(BANNER_INDEX * 16 + 8, innerW)
            rects.putFloat(BANNER_INDEX * 16 + 12, bannerH)

            s[NvJniFrame.S_ROWS] = rows
            s[NvJniFrame.S_RECTS] = rects
            s[NvJniFrame.S_TEXT] = textBuf
            s[NvJniFrame.S_CHILDREN] = intBuf(RATING_CARD_NODE_ID, BANNER_NODE_ID)
            s[NvJniFrame.S_DIRTY] = intBuf(RATING_CARD_INDEX, BANNER_INDEX)
            s[NvJniFrame.S_MOVED] = intBuf(ROOT_INDEX, RATING_CARD_INDEX, BANNER_INDEX)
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

            // Table 0 slabs: `nv.native_component`
            val ncWords = NativeComponent.WORDS
            val allNcWords = IntArray(2 * ncWords)
            System.arraycopy(
                encodeNativeComponentRow(0, ratingNameUtf8.size, ratingPropsResId),
                0,
                allNcWords,
                0,
                ncWords,
            )
            System.arraycopy(
                encodeNativeComponentRow(ratingNameUtf8.size, bannerNameUtf8.size, bannerPropsResId),
                0,
                allNcWords,
                ncWords,
                ncWords,
            )
            val ncPage = IntArray(NvAbi.ROW_INDEX_PAGE_LEN)
            ncPage[RATING_CARD_INDEX] = 1
            ncPage[BANNER_INDEX] = 2
            val s0 = NvJniFrame.S_TABLES
            s[s0 + NvJniFrame.TS_ROWS] = intBuf(*allNcWords)
            s[s0 + NvJniFrame.TS_DIRTY_OWNERS] = intBuf(RATING_CARD_NODE_ID, BANNER_NODE_ID)
            s[s0 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()
            s[s0 + NvJniFrame.TS_OWNERS] = intBuf(RATING_CARD_NODE_ID, BANNER_NODE_ID)
            s[s0 + NvJniFrame.TS_ROW_INDEX_DIR] = intBuf(0)
            s[s0 + NvJniFrame.TS_ROW_INDEX_PAGES] = intBuf(*ncPage)

            // Table 1 slabs: `nv.visual`
            val visRow = encodeVisualBackdropRow(STAGE_BACKDROP_RGBA)
            val visPage = IntArray(NvAbi.ROW_INDEX_PAGE_LEN)
            visPage[ROOT_INDEX] = 1
            val s1 = NvJniFrame.S_TABLES + NvJniFrame.TABLE_SLAB_STRIDE
            s[s1 + NvJniFrame.TS_ROWS] = intBuf(*visRow)
            s[s1 + NvJniFrame.TS_DIRTY_OWNERS] = intBuf(ROOT_NODE_ID)
            s[s1 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()
            s[s1 + NvJniFrame.TS_OWNERS] = intBuf(ROOT_NODE_ID)
            s[s1 + NvJniFrame.TS_ROW_INDEX_DIR] = intBuf(0)
            s[s1 + NvJniFrame.TS_ROW_INDEX_PAGES] = intBuf(*visPage)

            return SceneReader().attach(h, s)
        }
    }
}
