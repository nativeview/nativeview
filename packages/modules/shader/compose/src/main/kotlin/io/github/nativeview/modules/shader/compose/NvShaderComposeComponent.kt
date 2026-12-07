package io.github.nativeview.modules.shader.compose

import android.graphics.Bitmap
import androidx.compose.runtime.Immutable
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeComponentPainter
import io.github.nativeview.compose.NvComposePaintComponent
import io.github.nativeview.compose.NvComposePaintLayer
import io.github.nativeview.compose.NvImmutableBytes
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.shader.ShaderFlags
import io.github.nativeview.modules.shader.ShaderRuntimeCache
import io.github.nativeview.modules.shader.ShaderSource
import io.github.nativeview.modules.shader.ShaderUniforms
import io.github.nativeview.modules.shader.generated.NvShaderTables
import kotlin.math.ceil
import kotlin.math.min

/** Compose-immutable snapshot of an `nv.shader` node captured during `NvSceneCapture`. */
@Immutable
data class NvShaderSnapshot(
    val preset: Int,
    val sourceBytes: NvImmutableBytes?,
    val uniformsBytes: NvImmutableBytes?,
    val timeS: Float,
    val shaderFlags: Int,
    val borderRadiusDp: Float,
    override val resourceId: Int,
    val uniformsResourceId: Int,
) : NvComponentSnapshot {
    override val secondaryResourceId: Int get() = uniformsResourceId
}

/**
 * Pluggable Jetpack Compose [NvComposePaintComponent] for `nv.shader`:
 * reuses [ShaderUniforms], [ShaderSource], and [ShaderRuntimeCache] from
 * `packages/modules/shader/android`, painting via `RuntimeShader` + [ShaderBrush] on API >= 33
 * and a bounded-LRU cached [ImageBitmap] CPU preset fallback on API < 33 (or when hardware
 * `RuntimeShader` is unavailable).
 */
class NvShaderComposeComponent(
    private val runtimeCache: ShaderRuntimeCache = ShaderRuntimeCache(),
) : NvComposePaintComponent {
    override val tableKey: Key64 = NvShaderTables.Shader.KEY

    override val paintLayer: NvComposePaintLayer = NvComposePaintLayer.BEFORE_BORDERS

    fun runtimeCache(): ShaderRuntimeCache = runtimeCache

    override fun onMemoryPressure(level: Int) {
        runtimeCache.onMemoryPressure(level)
    }

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot? {
        val row = scene.rowOf(table, nodeIndex)
        if (row < 0) return null
        val prevShader = prev as? NvShaderSnapshot

        val sourceId = table.u32(row, NvShaderTables.Shader.SOURCE)
        val sourceBytes = if (
            prevShader?.sourceBytes != null &&
            prevShader.resourceId == sourceId &&
            reusable(sourceId)
        ) {
            prevShader.sourceBytes
        } else {
            copyResource(resources, sourceId, NvShaderTables.Shader.SOURCE_RESOURCE_KIND)
        }

        val uniformsId = table.u32(row, NvShaderTables.Shader.UNIFORMS)
        val uniformsBytes = if (
            prevShader?.uniformsBytes != null &&
            prevShader.uniformsResourceId == uniformsId &&
            reusable(uniformsId)
        ) {
            prevShader.uniformsBytes
        } else {
            copyResource(resources, uniformsId, NvShaderTables.Shader.UNIFORMS_RESOURCE_KIND)
        }

        val borderRadiusDp = readBorderRadiusDp(scene, nodeIndex)

        return NvShaderSnapshot(
            preset = table.u32(row, NvShaderTables.Shader.PRESET),
            sourceBytes = sourceBytes,
            uniformsBytes = uniformsBytes,
            timeS = ShaderUniforms.sanitizeF32(table.f32(row, NvShaderTables.Shader.TIME_S)),
            shaderFlags = table.u32(row, NvShaderTables.Shader.SHADER_FLAGS),
            borderRadiusDp = borderRadiusDp,
            resourceId = sourceId,
            uniformsResourceId = uniformsId,
        )
    }

    override fun createPainter(): NvComposeComponentPainter = ShaderComposePainter(runtimeCache)

    internal class ShaderComposePainter(
        private val runtimeCache: ShaderRuntimeCache,
    ) : NvComposeComponentPainter {
        private var lastSourceBytes: NvImmutableBytes? = null
        private var lastUniformsBytes: NvImmutableBytes? = null
        private var cachedSource: ShaderSource.View? = null
        private var cachedUniforms: ShaderUniforms.View? = null
        private var lastBitmapRef: Bitmap? = null
        private var lastImageBitmap: ImageBitmap? = null
        private val clipPath = Path()

        internal var sourceDecodeCount: Int = 0
            private set
        internal var uniformsDecodeCount: Int = 0
            private set

        override fun draw(scope: DrawScope, snapshot: NvComponentSnapshot) {
            val snap = snapshot as? NvShaderSnapshot ?: return
            val w = scope.size.width
            val h = scope.size.height
            if (!w.isFinite() || !h.isFinite() || w <= 0f || h <= 0f) return

            if (snap.sourceBytes != lastSourceBytes) {
                lastSourceBytes = snap.sourceBytes
                cachedSource = snap.sourceBytes?.bytes?.let {
                    sourceDecodeCount++
                    ShaderSource.View.tryDecode(it)
                }
            }
            if (snap.uniformsBytes != lastUniformsBytes) {
                lastUniformsBytes = snap.uniformsBytes
                cachedUniforms = snap.uniformsBytes?.bytes?.let {
                    uniformsDecodeCount++
                    ShaderUniforms.View.tryDecode(it)
                }
            }

            val clip = ShaderFlags.isClipToBounds(snap.shaderFlags)
            val radiusPx = if (clip && snap.borderRadiusDp > 0f) {
                min(snap.borderRadiusDp * scope.density, min(w, h) * 0.5f)
            } else {
                0f
            }

            val drawBody: DrawScope.() -> Unit = {
                var paintedHw = false
                if (drawContext.canvas.nativeCanvas.isHardwareAccelerated) {
                    val runtime = runtimeCache.prepareRuntimeShader(
                        snap.preset,
                        cachedSource,
                        w,
                        h,
                        snap.timeS,
                        scope.density,
                        cachedUniforms,
                    )
                    if (runtime != null) {
                        try {
                            drawRect(brush = ShaderBrush(runtime), topLeft = Offset.Zero, size = size)
                            paintedHw = true
                        } catch (_: IllegalArgumentException) {
                            // Fall back to CPU preset bitmap on software-backed canvases.
                        } catch (_: UnsupportedOperationException) {
                            // Fall back to CPU preset bitmap if RuntimeShader is unsupported.
                        }
                    }
                }
                if (!paintedHw) {
                    val bmpW = ceil(w.toDouble()).toInt().coerceAtLeast(1)
                    val bmpH = ceil(h.toDouble()).toInt().coerceAtLeast(1)
                    val bmp = runtimeCache.getOrRenderFallbackBitmap(
                        snap.preset,
                        bmpW,
                        bmpH,
                        snap.timeS,
                        cachedUniforms,
                    )
                    if (bmp != null) {
                        val imageBitmap = if (lastBitmapRef === bmp && lastImageBitmap != null) {
                            lastImageBitmap!!
                        } else {
                            lastBitmapRef = bmp
                            bmp.asImageBitmap().also { lastImageBitmap = it }
                        }
                        drawImage(
                            image = imageBitmap,
                            srcOffset = IntOffset.Zero,
                            srcSize = IntSize(imageBitmap.width, imageBitmap.height),
                            dstOffset = IntOffset.Zero,
                            dstSize = IntSize(bmpW, bmpH),
                        )
                    }
                }
            }

            if (clip) {
                if (radiusPx > 0f) {
                    clipPath.rewind()
                    clipPath.addRoundRect(
                        RoundRect(
                            rect = Rect(0f, 0f, w, h),
                            cornerRadius = CornerRadius(radiusPx, radiusPx),
                        ),
                    )
                    scope.clipPath(clipPath, block = drawBody)
                } else {
                    scope.clipRect(0f, 0f, w, h, block = drawBody)
                }
            } else {
                scope.drawBody()
            }
        }
    }

    private companion object {
        fun copyResource(resources: NvResourceLookup, resId: Int, expectedKind: Key64): NvImmutableBytes? {
            if (resId == 0) return null
            val res = resources.resource(resId) ?: return null
            if (res.kind != expectedKind) return null
            val bytes = ByteArray(res.bytes.remaining())
            res.bytes.duplicate().get(bytes)
            return NvImmutableBytes(bytes)
        }

        fun readBorderRadiusDp(scene: SceneReader, nodeIndex: Int): Float {
            val visual = scene.findTable(NvTables.Visual.KEY) ?: return 0f
            val vRow = scene.rowOf(visual, nodeIndex)
            if (vRow < 0) return 0f
            val r = visual.f32(vRow, NvTables.Visual.BORDER_RADIUS)
            return if (r.isFinite() && r > 0f) r else 0f
        }
    }
}
