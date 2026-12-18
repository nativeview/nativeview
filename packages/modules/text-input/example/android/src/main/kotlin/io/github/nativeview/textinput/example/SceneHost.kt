package io.github.nativeview.textinput.example

import android.content.Context
import android.widget.EditText
import android.widget.FrameLayout
import io.github.nativeview.android.NvAndroidComponentRegistry
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.PackedSceneBuilder
import io.github.nativeview.host.PackedTable
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.textinput.NvTextInputAndroidComponent
import io.github.nativeview.modules.textinput.NvTextInputSpans
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import io.github.nativeview.showcase.LocalFrameHost

/** Serves `nv.res.text_input_spans` and routes `Change` / `Submit` events. */
private class TextInputShowcaseFrameHost(
    private val onChange: (String) -> Unit,
    private val onSubmit: (String) -> Unit,
) : LocalFrameHost() {
    private var spansResId: Int = 0
    private var spansBytes: ByteArray? = null

    fun updateSpans(enabled: Boolean, text: String): Int {
        if (!enabled) return 0
        val encoded = NvTextInputSpans.encode(buildShowcaseSpans(text))
        val prev = spansBytes
        if (prev == null || !prev.contentEquals(encoded)) {
            if (spansResId != 0) remove(spansResId)
            spansBytes = encoded
            spansResId = if (spansResId == Int.MAX_VALUE) 1 else spansResId + 1
            put(spansResId, NvTextInputSpans.KIND, encoded)
        }
        return spansResId
    }

    override fun onEvents(events: EventRingReader) {
        for (i in 0 until events.count()) {
            if (events.table(i) != TextInput.KEY) continue
            when (events.event(i)) {
                TextInput.Event.CHANGE -> onChange(events.text(i))
                TextInput.Event.SUBMIT -> onSubmit(events.text(i))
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

        private fun PackedTable.textInput(index: Int, state: ShowcaseState, spansResId: Int): PackedTable {
            setEvents(index, TextInput.EVENTS_WORD, TextInput.Listeners.CHANGE or TextInput.Listeners.SUBMIT)
            set(index, TextInput.VALUE, state.value)
            set(index, TextInput.PLACEHOLDER, state.placeholder)
            set(index, TextInput.MULTILINE, state.multiline)
            set(index, TextInput.SECURE, state.secure)
            set(index, TextInput.READ_ONLY, state.readOnly)
            set(index, TextInput.INPUT_KIND, state.inputKind)
            set(index, TextInput.INPUT_MODE, state.inputMode)
            state.autofill?.let { set(index, TextInput.AUTOFILL, it) }
            set(index, TextInput.VALUE_GEN, state.valueGen)
            set(index, TextInput.SPANS, spansResId)
            return this
        }

        private fun PackedTable.visual(
            index: Int,
            bgRgba: Int,
            borderRgba: Int = 0,
            borderWidthDp: Float = 0f,
            radiusDp: Float = 0f,
        ): PackedTable {
            set(index, NvTables.Visual.BACKGROUND, bgRgba)
            if (borderRgba != 0 && borderWidthDp > 0f) {
                set(index, NvTables.Visual.BORDER_COLOR, borderRgba)
                set(index, NvTables.Visual.BORDER_WIDTH, borderWidthDp)
            }
            if (radiusDp > 0f) {
                set(index, NvTables.Visual.BORDER_RADIUS, radiusDp)
                set(index, NvTables.Visual.OVERFLOW_X, NvTables.Values.Overflow.HIDDEN)
                set(index, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.HIDDEN)
            }
            return this
        }

        /** Builds root (backdrop + inherited typography) -> one bordered `nv.text_input` node. */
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
            val pad = 12f
            val fieldW = (stageW - pad * 2f).coerceAtLeast(64f)
            val fieldH = if (state.isEffectiveMultiline) {
                (stageH - pad * 2f).coerceAtLeast(88f)
            } else {
                52f.coerceAtMost(stageH - pad * 2f).coerceAtLeast(36f)
            }
            val fieldY = ((stageH - fieldH) * 0.5f).coerceAtLeast(pad)

            val scene = PackedSceneBuilder(CAPACITY, frameId, SCENE_EPOCH)
                .rect(ROOT_INDEX, 0f, 0f, stageW, stageH)
                .node(PRIMARY_INDEX, ROOT_INDEX, pad, fieldY, fieldW, fieldH)
                .primary(PRIMARY_INDEX, inputSlot)
                .dirty(PRIMARY_INDEX)
                .moved(ROOT_INDEX, PRIMARY_INDEX)
            scene.table(TextInput.KEY, inputSlot, TextInput.WORDS, false)
                .withDefaults(TextInput.defaults())
                .textInput(PRIMARY_INDEX, state, spansResId)
                .dirtyOwners(PRIMARY_NODE_ID)
            scene.table(NvTables.Visual.KEY, visualSlot, NvTables.Visual.WORDS, false)
                .withDefaults(NvTables.Visual.defaults())
                .visual(ROOT_INDEX, STAGE_BACKDROP_RGBA)
                .visual(PRIMARY_INDEX, INPUT_SURFACE_RGBA, INPUT_BORDER_RGBA, borderWidthDp = 1.5f, radiusDp = 10f)
                .dirtyOwners(ROOT_NODE_ID, PRIMARY_NODE_ID)
            scene.table(NvTables.Typography.KEY, typoSlot, NvTables.Typography.WORDS, false)
                .withDefaults(NvTables.Typography.defaults())
                .set(ROOT_INDEX, NvTables.Typography.COLOR, INPUT_TEXT_RGBA)
                .set(ROOT_INDEX, NvTables.Typography.FONT_SIZE, 16f)
            return scene.attach(SceneReader())
        }
    }
}
