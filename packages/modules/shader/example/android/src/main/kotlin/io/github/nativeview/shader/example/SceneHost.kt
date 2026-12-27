package io.github.nativeview.shader.example

import android.content.Context
import android.graphics.Bitmap
import android.view.View
import android.widget.FrameLayout
import io.github.nativeview.android.NvAndroidComponentRegistry
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.NvReducedMotionObserver
import io.github.nativeview.host.PackedSceneBuilder
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.shader.NvShaderAndroidComponent
import io.github.nativeview.modules.shader.ShaderRuntimeCache
import io.github.nativeview.modules.shader.ShaderUniforms
import io.github.nativeview.modules.shader.generated.NvShaderTables
import io.github.nativeview.showcase.LocalFrameHost
import io.github.nativeview.showcase.snapshotView
import kotlin.math.max

/**
 * Hosts a live [NvSceneRenderer] + [NvShaderAndroidComponent] pair rendering `nv.shader` onto a
 * real Android [FrameLayout] stage via `NvAndroidPaintView`.
 */
class StageHost(
    context: Context,
    val stageRoot: FrameLayout,
    density: Float,
    private val onMotionChanged: () -> Unit,
) {
    val runtimeCache: ShaderRuntimeCache = ShaderRuntimeCache()
    val component: NvShaderAndroidComponent = NvShaderAndroidComponent(runtimeCache)
    private val registry: NvAndroidComponentRegistry = NvAndroidComponentRegistry().register(component)
    private val renderer: NvSceneRenderer = NvSceneRenderer(context, stageRoot, density, registry)
    private val frameHost = LocalFrameHost()
    private val motion = NvReducedMotionObserver(context, null) { reduced ->
        registry.setReducedMotion(reduced)
        onMotionChanged()
    }

    init {
        motion.register()
    }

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
    internal fun renderSnapshot(widthPx: Int = 96, heightPx: Int = 64): Bitmap =
        snapshotView(checkNotNull(shaderView()) { "nv.shader view is not realized" }, widthPx, heightPx)

    fun dispose() {
        if (isDisposed) return
        isDisposed = true
        motion.unregister()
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
        const val SHADER_NODE_ID: Int = (1 shl SceneReader.INDEX_BITS) or SHADER_INDEX

        /** Builds a sparse `nv.shader` + dense `nv.visual` `NvSceneView` frame: root -> shader node. */
        private fun buildShaderFrame(
            frameId: Long,
            widthDp: Float,
            heightDp: Float,
            config: ShowcaseConfig,
            dirtyUniforms: Boolean,
        ): SceneReader {
            val shaderTableSlot = 0
            val visualTableSlot = 1
            val scene = PackedSceneBuilder(CAPACITY, frameId, SCENE_EPOCH)
                .node(SHADER_INDEX, ROOT_INDEX, 0f, 0f, widthDp, heightDp)
                .rect(ROOT_INDEX, 0f, 0f, widthDp, heightDp)
                .primary(SHADER_INDEX, shaderTableSlot)
                .dirty(SHADER_INDEX)
            if (dirtyUniforms) scene.dirtyResources(UNIFORMS_RESOURCE_ID)
            scene.table(NvShaderTables.Shader.KEY, shaderTableSlot, NvShaderTables.Shader.WORDS, false)
                .withDefaults(NvShaderTables.Shader.defaults())
                .set(SHADER_INDEX, NvShaderTables.Shader.PRESET, config.preset.wireValue)
                .set(SHADER_INDEX, NvShaderTables.Shader.SOURCE, 0)
                .set(SHADER_INDEX, NvShaderTables.Shader.UNIFORMS, UNIFORMS_RESOURCE_ID)
                .set(SHADER_INDEX, NvShaderTables.Shader.TIME_S, config.sanitizedTimeS)
                .set(SHADER_INDEX, NvShaderTables.Shader.SHADER_FLAGS, config.shaderFlags)
            scene.table(NvTables.Visual.KEY, visualTableSlot, NvTables.Visual.WORDS, true)
                .withDefaults(NvTables.Visual.defaults())
                .set(SHADER_INDEX, NvTables.Visual.BORDER_RADIUS, if (config.clipToBounds) config.cornerRadiusDp else 0f)
                .set(SHADER_INDEX, NvTables.Visual.CORNER_CURVE, config.cornerCurve.wireValue)
            return scene.attach(SceneReader())
        }
    }
}
