package io.github.nativeview.datetext.example

import android.content.Context
import android.graphics.Bitmap
import android.view.View
import android.widget.FrameLayout
import io.github.nativeview.android.NvAndroidComponentRegistry
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.host.PackedSceneBuilder
import io.github.nativeview.host.PackedTable
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.datetext.DateTextModel
import io.github.nativeview.modules.datetext.NvDateTextAndroidComponent
import io.github.nativeview.modules.datetext.generated.NvDateTextTables
import io.github.nativeview.showcase.LocalFrameHost
import io.github.nativeview.showcase.snapshotView
import java.util.EnumMap
import java.util.concurrent.atomic.AtomicLong
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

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
    private val frameHost = LocalFrameHost()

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
    ): Bitmap = snapshotView(
        checkNotNull(primaryView()) { "primary nv.date_text view is not realized" },
        widthPx,
        heightPx,
    )

    /** Renders a live comparison strip `NvAndroidPaintView` for [mode] into an ARGB_8888 [Bitmap]. */
    internal fun renderCompareSnapshot(
        mode: ShowcaseMode,
        widthPx: Int = ((lastCompareRects[mode]?.width ?: 104f) * density).roundToInt(),
        heightPx: Int = ((lastCompareRects[mode]?.height ?: 36f) * density).roundToInt(),
    ): Bitmap = snapshotView(
        checkNotNull(compareView(mode)) { "compare nv.date_text view for ${mode.name} is not realized" },
        widthPx,
        heightPx,
    )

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

        val PRIMARY_NODE_ID: Int = nodeId(PRIMARY_INDEX)

        fun compareIndex(mode: ShowcaseMode): Int = COMPARE_INDEX_BASE + mode.ordinal

        fun compareNodeId(mode: ShowcaseMode): Int = nodeId(compareIndex(mode))

        private fun PackedTable.dateText(index: Int, spec: DateTextSpec, fallback: String): PackedTable =
            set(index, NvDateTextTables.DateText.START_EPOCH_S, spec.startEpochS)
                .set(index, NvDateTextTables.DateText.TARGET_EPOCH_S, spec.targetEpochS)
                .set(index, NvDateTextTables.DateText.MODE, spec.mode.wireValue)
                .set(index, NvDateTextTables.DateText.FALLBACK, fallback)

        private fun PackedTable.typography(
            index: Int,
            colorRgba: Int,
            fontSizeDp: Float? = null,
            fontWeight: Int? = null,
            textAlign: Int? = null,
        ): PackedTable {
            set(index, NvTables.Typography.COLOR, colorRgba)
            fontSizeDp?.let { set(index, NvTables.Typography.FONT_SIZE, it) }
            fontWeight?.let { set(index, NvTables.Typography.FONT_WEIGHT, it) }
            textAlign?.let { set(index, NvTables.Typography.TEXT_ALIGN, it) }
            return this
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
            val primarySpec = config.primarySpec()
            val fallback = primarySpec.fallback
            val compareIndices = ShowcaseMode.entries.map { compareIndex(it) }.toIntArray()

            val scene = PackedSceneBuilder(CAPACITY, frameId, SCENE_EPOCH)
                .rect(ROOT_INDEX, 0f, 0f, stageW, stageH)
                .node(PRIMARY_CONTAINER_INDEX, ROOT_INDEX, 0f, 0f, stageW, stageH)
                .node(COMPARE_CONTAINER_INDEX, ROOT_INDEX, 0f, 0f, stageW, stageH)
                .node(PRIMARY_INDEX, PRIMARY_CONTAINER_INDEX, primaryRect.x, primaryRect.y, primaryRect.width, primaryRect.height)
                .primary(PRIMARY_INDEX, dateTextTableSlot)
            for (m in ShowcaseMode.entries) {
                val r = checkNotNull(compareRects[m])
                scene.node(compareIndex(m), COMPARE_CONTAINER_INDEX, r.x, r.y, r.width, r.height)
                    .primary(compareIndex(m), dateTextTableSlot)
            }
            scene.dirty(PRIMARY_INDEX, *compareIndices)
                .moved(PRIMARY_CONTAINER_INDEX, COMPARE_CONTAINER_INDEX, PRIMARY_INDEX, *compareIndices)

            val dateText = scene.table(NvDateTextTables.DateText.KEY, dateTextTableSlot, NvDateTextTables.DateText.WORDS, false)
                .withDefaults(NvDateTextTables.DateText.defaults())
                .dateText(PRIMARY_INDEX, primarySpec, fallback)
            for (m in ShowcaseMode.entries) dateText.dateText(compareIndex(m), config.specFor(m), fallback)
            dateText.dirtyOwners(PRIMARY_NODE_ID, *ShowcaseMode.entries.map { compareNodeId(it) }.toIntArray())

            scene.table(NvTables.Typography.KEY, typoTableSlot, NvTables.Typography.WORDS, false)
                .withDefaults(NvTables.Typography.defaults())
                .typography(
                    PRIMARY_CONTAINER_INDEX,
                    colorRgba = STAGE_TEXT_COLOR_RGBA,
                    fontSizeDp = PRIMARY_FONT_SIZE_DP,
                    fontWeight = PRIMARY_FONT_WEIGHT,
                    textAlign = NvTables.Values.TextAlign.LEFT,
                )
                .typography(
                    COMPARE_CONTAINER_INDEX,
                    colorRgba = COMPARE_TEXT_COLOR_RGBA,
                    fontSizeDp = COMPARE_FONT_SIZE_DP,
                    fontWeight = COMPARE_FONT_WEIGHT,
                    textAlign = NvTables.Values.TextAlign.LEFT,
                )
                .typography(compareIndex(config.mode), colorRgba = STAGE_TEXT_COLOR_RGBA)
            return scene.attach(SceneReader())
        }
    }
}
