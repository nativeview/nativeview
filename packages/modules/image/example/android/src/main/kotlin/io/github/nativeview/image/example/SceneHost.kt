package io.github.nativeview.image.example

import android.content.Context
import android.widget.FrameLayout
import android.widget.ImageView
import io.github.nativeview.android.NvAndroidComponentRegistry
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.host.Key64
import io.github.nativeview.host.PackedSceneBuilder
import io.github.nativeview.host.PackedTable
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.image.ImageSource
import io.github.nativeview.modules.image.NvBitmapCache
import io.github.nativeview.modules.image.NvImageAndroidComponent
import io.github.nativeview.modules.image.generated.NvImageTables
import io.github.nativeview.showcase.LocalFrameHost
import java.nio.ByteBuffer

/** Serves each preset's encoded bytes (ids `1..`) or `data:` URI (ids `11..`) as `nv.res.image_source`. */
private class ImageShowcaseFrameHost : LocalFrameHost() {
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

        private fun makeNodeId(index: Int): Int = (1 shl SceneReader.INDEX_BITS) or index

        private fun PackedTable.image(index: Int, resId: Int, alt: String, fit: Int, sampling: Int, tintRgba: Int?): PackedTable {
            set(index, NvImageTables.Image.SRC, resId)
            set(index, NvImageTables.Image.ALT, alt)
            set(index, NvImageTables.Image.FIT, fit)
            set(index, NvImageTables.Image.SAMPLING, sampling)
            if (tintRgba != null) set(index, NvImageTables.Image.TINT, tintRgba)
            return this
        }

        private fun PackedTable.visual(index: Int, bgRgba: Int, radiusDp: Float): PackedTable {
            set(index, NvTables.Visual.BACKGROUND, bgRgba)
            set(index, NvTables.Visual.BORDER_RADIUS, radiusDp)
            if (radiusDp > 0f) {
                set(index, NvTables.Visual.OVERFLOW_X, NvTables.Values.Overflow.HIDDEN)
                set(index, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.HIDDEN)
            }
            return this
        }

        /** Builds the primary `nv.image` node plus one comparison thumbnail per [ShowcaseFit]. */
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
            val resId = config.preset.resId + if (useDataUri) 10 else 0

            val pw = config.stage.widthDp.coerceAtMost(stageW - 16f)
            val ph = config.stage.heightDp.coerceAtMost(200f)
            val px = ((stageW - pw) * 0.5f).coerceAtLeast(8f)
            val py = ((208f - ph) * 0.5f).coerceAtLeast(8f)
            val gap = 8f
            val thumbW = ((stageW - 16f - gap * 4f) / 5f).coerceAtLeast(32f)
            val thumbY = 224f
            val thumbH = (stageH - thumbY - 8f).coerceAtLeast(48f)

            val scene = PackedSceneBuilder(CAPACITY, frameId, SCENE_EPOCH)
                .rect(ROOT_INDEX, 0f, 0f, stageW, stageH)
                .node(PRIMARY_INDEX, ROOT_INDEX, px, py, pw, ph)
                .primary(PRIMARY_INDEX, imageSlot)
            for (fit in fits) {
                scene.node(compareIndex(fit), ROOT_INDEX, 8f + fit.ordinal * (thumbW + gap), thumbY, thumbW, thumbH)
                    .primary(compareIndex(fit), imageSlot)
            }
            val imageIndices = intArrayOf(PRIMARY_INDEX, *fits.map { compareIndex(it) }.toIntArray())
            val imageOwners = intArrayOf(PRIMARY_NODE_ID, *fits.map { compareNodeId(it) }.toIntArray())
            scene.dirty(*imageIndices).moved(*imageIndices)

            val images = scene.table(NvImageTables.Image.KEY, imageSlot, NvImageTables.Image.WORDS, false)
                .withDefaults(NvImageTables.Image.defaults())
                .image(PRIMARY_INDEX, resId, config.altText, config.fit.wireValue, config.sampling.wireValue, config.tint.rgba)
            for (fit in fits) {
                images.image(compareIndex(fit), resId, config.altText, fit.wireValue, config.sampling.wireValue, config.tint.rgba)
            }
            images.dirtyOwners(*imageOwners)

            val visuals = scene.table(NvTables.Visual.KEY, visualSlot, NvTables.Visual.WORDS, false)
                .withDefaults(NvTables.Visual.defaults())
                .visual(ROOT_INDEX, STAGE_BACKDROP_RGBA, 0f)
                .visual(PRIMARY_INDEX, STAGE_BACKDROP_RGBA, config.cornerRadiusDp)
            for (fit in fits) visuals.visual(compareIndex(fit), STAGE_BACKDROP_RGBA, 0f)
            visuals.dirtyOwners(ROOT_NODE_ID, *imageOwners)
            return scene.attach(SceneReader())
        }
    }
}
