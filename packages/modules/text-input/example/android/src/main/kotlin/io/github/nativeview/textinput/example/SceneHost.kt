package io.github.nativeview.textinput.example

import android.content.Context
import android.widget.EditText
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
import io.github.nativeview.modules.textinput.NvTextInputAndroidComponent
import io.github.nativeview.modules.textinput.NvTextInputSpans
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import java.nio.BufferOverflowException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets

private class TextInputShowcaseFrameHost(
    private val onChange: (String) -> Unit,
    private val onSubmit: (String) -> Unit,
) : FrameHost {
    private var spansResId: Int = 0
    private var spansBytes: ByteArray? = null
    private var lastResourceKind: Key64 = Key64.ZERO

    fun updateSpans(enabled: Boolean, text: String): Int {
        if (!enabled) return 0
        val encoded = NvTextInputSpans.encode(buildShowcaseSpans(text))
        val prev = spansBytes
        if (prev == null || !prev.contentEquals(encoded)) {
            spansBytes = encoded
            spansResId = if (spansResId == Int.MAX_VALUE) 1 else spansResId + 1
        }
        return spansResId
    }

    override fun dispatchesSynchronously(): Boolean = true

    override fun pressHit(x: Float, y: Float): Long = FrameHost.PRESS_HIT_UNKNOWN

    override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = NvRuntimeAbi.STATUS_OK

    override fun send(writer: FrameHost.EventWriter): Int {
        val ring = encodeRing(writer)
        val reader = EventRingReader().attach(ring.buffer(), 0, ring.length())
        for (i in 0 until reader.count()) {
            if (reader.table(i) != TextInput.KEY) continue
            when (reader.event(i)) {
                TextInput.Event.CHANGE -> onChange(reader.text(i))
                TextInput.Event.SUBMIT -> onSubmit(reader.text(i))
            }
        }
        return NvRuntimeAbi.STATUS_OK
    }

    override fun resource(id: Int): ByteBuffer? {
        val bytes = spansBytes
        if (id == 0 || id != spansResId || bytes == null) {
            lastResourceKind = Key64.ZERO
            return null
        }
        lastResourceKind = NvTextInputSpans.KIND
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
 * Hosts a live [NvSceneRenderer] + [NvTextInputAndroidComponent] pair driving a real native
 * `NvEditText` (`EditText`) inside a [FrameLayout] stage, serving `nv.res.text_input_spans`
 * resources and decoding live `Change` / `Submit` `EventRingWriter` batches.
 */
class StageHost(
    context: Context,
    val stageRoot: FrameLayout,
    rawDensity: Float,
    onChange: (String) -> Unit,
    onSubmit: (String) -> Unit,
) {
    val density: Float = if (rawDensity.isFinite() && rawDensity > 0f) rawDensity else 1f
    val component: NvTextInputAndroidComponent = NvTextInputAndroidComponent()
    private val registry: NvAndroidComponentRegistry = NvAndroidComponentRegistry().register(component)
    private val renderer: NvSceneRenderer = NvSceneRenderer(context, stageRoot, this.density, registry)
    private val frameHost = TextInputShowcaseFrameHost(onChange, onSubmit)
    private var frameId: Long = 0L

    var isDisposed: Boolean = false
        private set

    internal var lastScene: SceneReader? = null
        private set

    fun editText(): EditText? = renderer.viewOf(PRIMARY_NODE_ID) as? EditText

    fun apply(
        state: ShowcaseState,
        widthDp: Float = DEFAULT_STAGE_WIDTH_DP,
        heightDp: Float = DEFAULT_STAGE_HEIGHT_DP,
    ) {
        if (isDisposed) return
        val w = if (widthDp.isFinite() && widthDp > 0f) widthDp else DEFAULT_STAGE_WIDTH_DP
        val h = if (heightDp.isFinite() && heightDp > 0f) heightDp else DEFAULT_STAGE_HEIGHT_DP
        val spansResId = frameHost.updateSpans(state.enableSpans, state.value)
        frameId += 1L
        val scene = buildTextInputFrame(frameId, w, h, state, spansResId)
        lastScene = scene
        renderer.apply(scene, frameHost)
    }

    fun dispose() {
        if (isDisposed) return
        isDisposed = true
        renderer.clear()
        component.clear()
    }

    companion object {
        const val DEFAULT_STAGE_WIDTH_DP: Float = 360f
        const val DEFAULT_STAGE_HEIGHT_DP: Float = 148f

        private const val SCENE_EPOCH: Int = 1
        private const val ROOT_INDEX: Int = 1
        private const val PRIMARY_INDEX: Int = 2
        private const val CAPACITY: Int = 4

        val ROOT_NODE_ID: Int = makeNodeId(ROOT_INDEX)
        val PRIMARY_NODE_ID: Int = makeNodeId(PRIMARY_INDEX)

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
                    throw UnsupportedOperationException("TAG_XOR not used in text-input showcase")
            }
            if (f.hasExplicitBit()) row[0] = row[0] or f.explicitMask()
        }

        private fun writeString(row: IntArray, f: FieldSpec, offset: Int, len: Int) {
            row[f.word] = offset
            row[f.word + 1] = len
        }

        private fun encodeTextInputRow(
            state: ShowcaseState,
            valueOff: Int,
            valueLen: Int,
            placeholderOff: Int,
            placeholderLen: Int,
            spansResId: Int,
        ): IntArray {
            val row = TextInput.defaults()
            row[TextInput.EVENTS_WORD] = TextInput.Listeners.CHANGE or TextInput.Listeners.SUBMIT
            writeString(row, TextInput.VALUE, valueOff, valueLen)
            writeString(row, TextInput.PLACEHOLDER, placeholderOff, placeholderLen)
            writeField(row, TextInput.MULTILINE, if (state.multiline) 1 else 0)
            writeField(row, TextInput.SECURE, if (state.secure) 1 else 0)
            writeField(row, TextInput.READ_ONLY, if (state.readOnly) 1 else 0)
            writeField(row, TextInput.INPUT_KIND, state.inputKind)
            writeField(row, TextInput.INPUT_MODE, state.inputMode)
            state.autofill?.let { writeField(row, TextInput.AUTOFILL, it) }
            writeField(row, TextInput.VALUE_GEN, state.valueGen)
            writeField(row, TextInput.SPANS, spansResId)
            return row
        }

        private fun encodeVisualRow(
            bgRgba: Int,
            borderRgba: Int = 0,
            borderWidthDp: Float = 0f,
            radiusDp: Float = 0f,
        ): IntArray {
            val row = NvTables.Visual.defaults()
            writeField(row, NvTables.Visual.BACKGROUND, bgRgba)
            if (borderRgba != 0 && borderWidthDp > 0f) {
                writeField(row, NvTables.Visual.BORDER_COLOR, borderRgba)
                writeField(row, NvTables.Visual.BORDER_WIDTH, java.lang.Float.floatToRawIntBits(borderWidthDp))
            }
            if (radiusDp > 0f) {
                writeField(row, NvTables.Visual.BORDER_RADIUS, java.lang.Float.floatToRawIntBits(radiusDp))
                writeField(row, NvTables.Visual.OVERFLOW_X, NvTables.Values.Overflow.HIDDEN)
                writeField(row, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.HIDDEN)
            }
            return row
        }

        private fun encodeTypographyRow(colorRgba: Int, fontSizeDp: Float): IntArray {
            val row = NvTables.Typography.defaults()
            writeField(row, NvTables.Typography.COLOR, colorRgba)
            writeField(row, NvTables.Typography.FONT_SIZE, java.lang.Float.floatToRawIntBits(fontSizeDp))
            return row
        }

        private fun buildTextInputFrame(
            frameId: Long,
            stageW: Float,
            stageH: Float,
            state: ShowcaseState,
            spansResId: Int,
        ): SceneReader {
            val inputSlot = 0
            val visualSlot = 1
            val typoSlot = 2

            val valueUtf8 = state.value.toByteArray(StandardCharsets.UTF_8)
            val placeholderUtf8 = state.placeholder.toByteArray(StandardCharsets.UTF_8)
            val textBuf = directBuf(valueUtf8.size + placeholderUtf8.size)
            textBuf.put(valueUtf8)
            textBuf.put(placeholderUtf8)
            textBuf.flip()

            val h = LongArray(NvJniFrame.HEADER_LEN)
            h[NvJniFrame.H_SCHEMA] = SceneReader.SCHEMA.value()
            h[NvJniFrame.H_FRAME_ID] = frameId
            h[NvJniFrame.H_NODE_CAPACITY] = CAPACITY.toLong()
            h[NvJniFrame.H_TEXT_LEN] = (valueUtf8.size + placeholderUtf8.size).toLong()
            h[NvJniFrame.H_DIRTY_COUNT] = 1L
            h[NvJniFrame.H_MOVED_COUNT] = 2L
            h[NvJniFrame.H_CHILDREN_LEN] = 1L
            h[NvJniFrame.H_TABLE_COUNT] = 3L
            h[NvJniFrame.H_SCENE_EPOCH] = SCENE_EPOCH.toLong()

            // Table 0: sparse `nv.text_input`
            val t0 = NvJniFrame.H_TABLES
            h[t0 + NvJniFrame.TH_KEY] = TextInput.KEY.value()
            h[t0 + NvJniFrame.TH_SLOT] = inputSlot.toLong()
            h[t0 + NvJniFrame.TH_WORDS] = TextInput.WORDS.toLong()
            h[t0 + NvJniFrame.TH_ROW_COUNT] = 1L
            h[t0 + NvJniFrame.TH_DIRTY_COUNT] = 1L
            h[t0 + NvJniFrame.TH_ROW_INDEX_DIR_LEN] = 1L
            h[t0 + NvJniFrame.TH_ROW_INDEX_PAGE_COUNT] = 1L

            // Table 1: sparse `nv.visual`
            val t1 = NvJniFrame.H_TABLES + NvJniFrame.TABLE_HEADER_STRIDE
            h[t1 + NvJniFrame.TH_KEY] = NvTables.Visual.KEY.value()
            h[t1 + NvJniFrame.TH_SLOT] = visualSlot.toLong()
            h[t1 + NvJniFrame.TH_WORDS] = NvTables.Visual.WORDS.toLong()
            h[t1 + NvJniFrame.TH_ROW_COUNT] = 2L
            h[t1 + NvJniFrame.TH_DIRTY_COUNT] = 2L
            h[t1 + NvJniFrame.TH_ROW_INDEX_DIR_LEN] = 1L
            h[t1 + NvJniFrame.TH_ROW_INDEX_PAGE_COUNT] = 1L

            // Table 2: sparse `nv.typography` (inherited by primary text input)
            val t2 = NvJniFrame.H_TABLES + 2 * NvJniFrame.TABLE_HEADER_STRIDE
            h[t2 + NvJniFrame.TH_KEY] = NvTables.Typography.KEY.value()
            h[t2 + NvJniFrame.TH_SLOT] = typoSlot.toLong()
            h[t2 + NvJniFrame.TH_WORDS] = NvTables.Typography.WORDS.toLong()
            h[t2 + NvJniFrame.TH_ROW_COUNT] = 1L
            h[t2 + NvJniFrame.TH_ROW_INDEX_DIR_LEN] = 1L
            h[t2 + NvJniFrame.TH_ROW_INDEX_PAGE_COUNT] = 1L

            val s = arrayOfNulls<ByteBuffer>(NvJniFrame.SLABS_LEN)
            val rows = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_NODE_ROW)

            // Root node (1)
            val rootOff = ROOT_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, (1 shl visualSlot) or (1 shl typoSlot))
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_OFF, 0)
            rows.putInt(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_CHILD_LEN, 1)
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, NvAbi.PRIMARY_SLOT_NONE.toByte())
            rows.put(rootOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            // Primary nv.text_input node (2)
            val primOff = PRIMARY_INDEX * NvRuntimeAbi.SIZEOF_NODE_ROW
            rows.putInt(primOff + NvRuntimeAbi.NODE_ROW_OFFSET_TABLE_SET, (1 shl inputSlot) or (1 shl visualSlot))
            rows.putInt(primOff + NvRuntimeAbi.NODE_ROW_OFFSET_PARENT, ROOT_NODE_ID)
            rows.put(primOff + NvRuntimeAbi.NODE_ROW_OFFSET_GENERATION, 1.toByte())
            rows.put(primOff + NvRuntimeAbi.NODE_ROW_OFFSET_PRIMARY_SLOT, inputSlot.toByte())
            rows.put(primOff + NvRuntimeAbi.NODE_ROW_OFFSET_FLAGS, NvRuntimeAbi.NODE_ROW_FLAG_LIVE.toByte())

            val rects = directBuf(CAPACITY * NvRuntimeAbi.SIZEOF_LAYOUT_RECT)
            rects.putFloat(ROOT_INDEX * 16 + 8, stageW)
            rects.putFloat(ROOT_INDEX * 16 + 12, stageH)

            val pad = 12f
            val fieldW = (stageW - pad * 2f).coerceAtLeast(64f)
            val fieldH = if (state.isEffectiveMultiline) {
                (stageH - pad * 2f).coerceAtLeast(88f)
            } else {
                52f.coerceAtMost(stageH - pad * 2f).coerceAtLeast(36f)
            }
            val fieldY = ((stageH - fieldH) * 0.5f).coerceAtLeast(pad)
            rects.putFloat(PRIMARY_INDEX * 16 + 0, pad)
            rects.putFloat(PRIMARY_INDEX * 16 + 4, fieldY)
            rects.putFloat(PRIMARY_INDEX * 16 + 8, fieldW)
            rects.putFloat(PRIMARY_INDEX * 16 + 12, fieldH)

            s[NvJniFrame.S_ROWS] = rows
            s[NvJniFrame.S_RECTS] = rects
            s[NvJniFrame.S_TEXT] = textBuf
            s[NvJniFrame.S_CHILDREN] = intBuf(PRIMARY_NODE_ID)
            s[NvJniFrame.S_DIRTY] = intBuf(PRIMARY_INDEX)
            s[NvJniFrame.S_MOVED] = intBuf(ROOT_INDEX, PRIMARY_INDEX)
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

            // Table 0: nv.text_input
            val inputRow = encodeTextInputRow(
                state = state,
                valueOff = 0,
                valueLen = valueUtf8.size,
                placeholderOff = valueUtf8.size,
                placeholderLen = placeholderUtf8.size,
                spansResId = spansResId,
            )
            val inputPage = IntArray(NvAbi.ROW_INDEX_PAGE_LEN)
            inputPage[PRIMARY_INDEX] = 1
            val s0 = NvJniFrame.S_TABLES
            s[s0 + NvJniFrame.TS_ROWS] = intBuf(*inputRow)
            s[s0 + NvJniFrame.TS_DIRTY_OWNERS] = intBuf(PRIMARY_NODE_ID)
            s[s0 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()
            s[s0 + NvJniFrame.TS_OWNERS] = intBuf(PRIMARY_NODE_ID)
            s[s0 + NvJniFrame.TS_ROW_INDEX_DIR] = intBuf(0)
            s[s0 + NvJniFrame.TS_ROW_INDEX_PAGES] = intBuf(*inputPage)

            // Table 1: nv.visual
            val visWords = NvTables.Visual.WORDS
            val allVisWords = IntArray(2 * visWords)
            System.arraycopy(encodeVisualRow(STAGE_BACKDROP_RGBA), 0, allVisWords, 0, visWords)
            System.arraycopy(
                encodeVisualRow(
                    bgRgba = INPUT_SURFACE_RGBA,
                    borderRgba = INPUT_BORDER_RGBA,
                    borderWidthDp = 1.5f,
                    radiusDp = 10f,
                ),
                0,
                allVisWords,
                visWords,
                visWords,
            )
            val visPage = IntArray(NvAbi.ROW_INDEX_PAGE_LEN)
            visPage[ROOT_INDEX] = 1
            visPage[PRIMARY_INDEX] = 2
            val s1 = NvJniFrame.S_TABLES + NvJniFrame.TABLE_SLAB_STRIDE
            s[s1 + NvJniFrame.TS_ROWS] = intBuf(*allVisWords)
            s[s1 + NvJniFrame.TS_DIRTY_OWNERS] = intBuf(ROOT_NODE_ID, PRIMARY_NODE_ID)
            s[s1 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()
            s[s1 + NvJniFrame.TS_OWNERS] = intBuf(ROOT_NODE_ID, PRIMARY_NODE_ID)
            s[s1 + NvJniFrame.TS_ROW_INDEX_DIR] = intBuf(0)
            s[s1 + NvJniFrame.TS_ROW_INDEX_PAGES] = intBuf(*visPage)

            // Table 2: nv.typography
            val typoRow = encodeTypographyRow(INPUT_TEXT_RGBA, 16f)
            val typoPage = IntArray(NvAbi.ROW_INDEX_PAGE_LEN)
            typoPage[ROOT_INDEX] = 1
            val s2 = NvJniFrame.S_TABLES + 2 * NvJniFrame.TABLE_SLAB_STRIDE
            s[s2 + NvJniFrame.TS_ROWS] = intBuf(*typoRow)
            s[s2 + NvJniFrame.TS_DIRTY_OWNERS] = intBuf()
            s[s2 + NvJniFrame.TS_DETACHED_OWNERS] = intBuf()
            s[s2 + NvJniFrame.TS_OWNERS] = intBuf(ROOT_NODE_ID)
            s[s2 + NvJniFrame.TS_ROW_INDEX_DIR] = intBuf(0)
            s[s2 + NvJniFrame.TS_ROW_INDEX_PAGES] = intBuf(*typoPage)

            return SceneReader().attach(h, s)
        }
    }
}
