package io.github.nativeview.svg.example

import android.content.Context
import android.graphics.Bitmap
import android.view.View
import android.widget.FrameLayout
import io.github.nativeview.android.NvAndroidComponentRegistry
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.host.PackedSceneBuilder
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.svg.NvSvgAndroidComponent
import io.github.nativeview.modules.svg.SvgPicture
import io.github.nativeview.modules.svg.generated.NvSvgTables
import io.github.nativeview.showcase.LocalFrameHost
import io.github.nativeview.showcase.snapshotView
import kotlin.math.max
import kotlin.math.roundToInt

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
    private val frameHost = LocalFrameHost()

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
    ): Bitmap = snapshotView(
        checkNotNull(svgView()) { "nv.svg view is not realized" },
        widthPx,
        heightPx,
    )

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
        private const val CONTAINER_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or CONTAINER_INDEX
        const val SVG_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or SVG_INDEX

        /**
         * Builds a 2-table (`nv.svg` + `nv.typography`) `NvSceneView` frame: root -> container
         * (`Typography.COLOR` for `currentColor`) -> svg leaf, all three in [ShowcaseConfig.isRtl]'s
         * `layout_direction`.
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
            val dir = if (config.isRtl) NvRuntimeAbi.LAYOUT_DIR_RTL else NvRuntimeAbi.LAYOUT_DIR_LTR
            val scene = PackedSceneBuilder(CAPACITY, frameId, SCENE_EPOCH)
                .rect(ROOT_INDEX, 0f, 0f, stageW, stageH)
                .node(CONTAINER_INDEX, ROOT_INDEX, 0f, 0f, stageW, stageH)
                .node(SVG_INDEX, CONTAINER_INDEX, svgRect.x, svgRect.y, svgRect.width, svgRect.height)
                .primary(SVG_INDEX, svgTableSlot)
                .layoutDirection(ROOT_INDEX, dir)
                .layoutDirection(CONTAINER_INDEX, dir)
                .layoutDirection(SVG_INDEX, dir)
                .dirty(SVG_INDEX)
                .moved(CONTAINER_INDEX, SVG_INDEX)
            if (dirtyPicture) scene.dirtyResources(PICTURE_RESOURCE_ID)
            val svg = scene.table(NvSvgTables.Svg.KEY, svgTableSlot, NvSvgTables.Svg.WORDS, false)
                .withDefaults(NvSvgTables.Svg.defaults())
                .set(SVG_INDEX, NvSvgTables.Svg.PICTURE, PICTURE_RESOURCE_ID)
                .set(SVG_INDEX, NvSvgTables.Svg.MIRROR_DIRECTIONAL, config.mirrorDirectional)
                .dirtyOwners(SVG_NODE_ID)
            config.tint.packedRgba?.let { tint -> svg.set(SVG_INDEX, NvSvgTables.Svg.TINT, tint) }
            scene.table(NvTables.Typography.KEY, typoTableSlot, NvTables.Typography.WORDS, false)
                .withDefaults(NvTables.Typography.defaults())
                .set(CONTAINER_INDEX, NvTables.Typography.COLOR, INHERITED_TEXT_COLOR_RGBA)
            return scene.attach(SceneReader())
        }
    }
}
