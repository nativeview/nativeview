package io.github.nativeview.canvas.example

import android.content.Context
import android.graphics.Bitmap
import android.view.View
import android.widget.FrameLayout
import io.github.nativeview.android.NvAndroidComponentRegistry
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.host.PackedSceneBuilder
import io.github.nativeview.host.SceneReader
import io.github.nativeview.modules.canvas.DrawList
import io.github.nativeview.modules.canvas.NvCanvasAndroidComponent
import io.github.nativeview.modules.canvas.generated.NvCanvasTables
import io.github.nativeview.showcase.LocalFrameHost
import io.github.nativeview.showcase.snapshotView
import kotlin.math.max
import kotlin.math.roundToInt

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
    private val frameHost = LocalFrameHost()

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
    ): Bitmap = snapshotView(checkNotNull(canvasView()) { "nv.canvas view is not realized" }, widthPx, heightPx)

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
        const val CANVAS_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or CANVAS_INDEX

        /** Builds a minimal `nv.canvas` sparse-table `NvSceneView` frame: root -> canvas node. */
        private fun buildCanvasFrame(
            frameId: Long,
            widthDp: Float,
            heightDp: Float,
            generation: Int,
            dirtyDrawList: Boolean,
        ): SceneReader {
            val canvasTableSlot = 0
            val scene = PackedSceneBuilder(CAPACITY, frameId, SCENE_EPOCH)
                .node(CANVAS_INDEX, ROOT_INDEX, 0f, 0f, widthDp, heightDp)
                .rect(ROOT_INDEX, 0f, 0f, widthDp, heightDp)
                .primary(CANVAS_INDEX, canvasTableSlot)
                .dirty(CANVAS_INDEX)
            if (dirtyDrawList) scene.dirtyResources(DRAW_LIST_RESOURCE_ID)
            scene.table(NvCanvasTables.Canvas.KEY, canvasTableSlot, NvCanvasTables.Canvas.WORDS, false)
                .withDefaults(NvCanvasTables.Canvas.defaults())
                .set(CANVAS_INDEX, NvCanvasTables.Canvas.DRAW_LIST, DRAW_LIST_RESOURCE_ID)
                .set(CANVAS_INDEX, NvCanvasTables.Canvas.GENERATION, generation)
            return scene.attach(SceneReader())
        }
    }
}
