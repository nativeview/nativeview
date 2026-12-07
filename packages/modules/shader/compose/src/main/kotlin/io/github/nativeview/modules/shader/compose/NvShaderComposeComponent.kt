package io.github.nativeview.modules.shader.compose

import android.graphics.Paint
import android.graphics.Rect as AndroidRect
import android.graphics.RectF as AndroidRectF
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.RememberObserver
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.nativeCanvas
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeComponentPainter
import io.github.nativeview.compose.NvComposePaintComponent
import io.github.nativeview.compose.NvComposePaintLayer
import io.github.nativeview.compose.NvImmutableBytes
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.host.ClipGeometry
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.shader.ShaderAnimClock
import io.github.nativeview.modules.shader.ShaderFlags
import io.github.nativeview.modules.shader.ShaderRuntimeCache
import io.github.nativeview.modules.shader.ShaderSource
import io.github.nativeview.modules.shader.ShaderUniforms
import io.github.nativeview.modules.shader.generated.NvShaderTables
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
    val continuousCorners: Boolean,
    override val resourceId: Int,
    val uniformsResourceId: Int,
) : NvComponentSnapshot {
    override val secondaryResourceId: Int get() = uniformsResourceId
}

/**
 * Pluggable Jetpack Compose [NvComposePaintComponent] for `nv.shader`:
 * reuses [ShaderUniforms], [ShaderSource], [ShaderAnimClock], and [ShaderRuntimeCache] from
 * `packages/modules/shader/android`, painting via `RuntimeShader` + [ShaderBrush] on API >= 33
 * and a bounded-LRU cached CPU preset fallback on API < 33 (or when hardware `RuntimeShader` is
 * unavailable). Supports monotonic `ANIMATE`/`PAUSED` clocks and G2 continuous corner clips.
 */
class NvShaderComposeComponent(
    private val runtimeCache: ShaderRuntimeCache = ShaderRuntimeCache(),
    private val nowUptimeMillis: () -> Long = { SystemClock.uptimeMillis() },
    private val liveTickerEnabled: Boolean = true,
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

        val visual = scene.findTable(NvTables.Visual.KEY)
        val vRow = if (visual != null) scene.rowOf(visual, nodeIndex) else -1
        val borderRadiusDp = if (vRow >= 0) {
            val r = visual!!.f32(vRow, NvTables.Visual.BORDER_RADIUS)
            if (r.isFinite() && r > 0f) r else 0f
        } else {
            0f
        }
        val continuousCorners = vRow >= 0 &&
            visual!!.u32(vRow, NvTables.Visual.CORNER_CURVE) == NvTables.Values.CornerCurve.CONTINUOUS

        return NvShaderSnapshot(
            preset = table.u32(row, NvShaderTables.Shader.PRESET),
            sourceBytes = sourceBytes,
            uniformsBytes = uniformsBytes,
            timeS = ShaderUniforms.sanitizeF32(table.f32(row, NvShaderTables.Shader.TIME_S)),
            shaderFlags = table.u32(row, NvShaderTables.Shader.SHADER_FLAGS),
            borderRadiusDp = borderRadiusDp,
            continuousCorners = continuousCorners,
            resourceId = sourceId,
            uniformsResourceId = uniformsId,
        )
    }

    override fun createPainter(): NvComposeComponentPainter =
        ShaderComposePainter(runtimeCache, nowUptimeMillis, liveTickerEnabled)

    internal class ShaderComposePainter(
        private val runtimeCache: ShaderRuntimeCache,
        private val nowUptimeMillis: () -> Long = { SystemClock.uptimeMillis() },
        private val liveTickerEnabled: Boolean = true,
    ) : NvComposeComponentPainter, RememberObserver {
        private var lastSourceBytes: NvImmutableBytes? = null
        private var lastUniformsBytes: NvImmutableBytes? = null
        private var cachedSource: ShaderSource.View? = null
        private var cachedUniforms: ShaderUniforms.View? = null
        private val clipPath = Path()
        private val clipSink = object : ClipGeometry.PathSink {
            override fun moveTo(px: Float, py: Float) = clipPath.moveTo(px, py)
            override fun lineTo(px: Float, py: Float) = clipPath.lineTo(px, py)
            override fun cubicTo(c1x: Float, c1y: Float, c2x: Float, c2y: Float, px: Float, py: Float) =
                clipPath.cubicTo(c1x, c1y, c2x, c2y, px, py)
            override fun close() = clipPath.close()
        }
        private val bitmapPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
        private val srcRect = AndroidRect()
        private val dstRectF = AndroidRectF()
        private val animClock = ShaderAnimClock()
        private val tickState = mutableLongStateOf(0L)
        private var remembered = false
        private var wantsTick = false
        private var scheduled = false
        private var handler: Handler? = null
        private val tickRunnable = Runnable { onTick() }

        internal var sourceDecodeCount: Int = 0
            private set
        internal var uniformsDecodeCount: Int = 0
            private set
        internal var lastResolvedTimeS: Float = 0f
            private set
        internal val isTickScheduled: Boolean
            get() = scheduled

        override fun onRemembered() {
            remembered = true
            if (wantsTick) scheduleNext()
        }

        override fun onForgotten() = stop()
        override fun onAbandoned() = stop()

        private fun stop() {
            remembered = false
            wantsTick = false
            cancelTick()
        }

        private fun scheduleNext() {
            if (scheduled || !remembered || !wantsTick || !liveTickerEnabled) return
            val h = handler ?: Looper.getMainLooper()?.let { Handler(it) }?.also { handler = it } ?: return
            scheduled = true
            h.postDelayed(tickRunnable, FRAME_TICK_INTERVAL_MS)
        }

        private fun onTick() {
            scheduled = false
            if (!remembered || !wantsTick || !liveTickerEnabled) return
            tickState.longValue = tickState.longValue + 1L
            scheduleNext()
        }

        private fun cancelTick() {
            if (scheduled) {
                handler?.removeCallbacks(tickRunnable)
                scheduled = false
            }
        }

        override fun draw(scope: DrawScope, snapshot: NvComponentSnapshot) {
            val snap = snapshot as? NvShaderSnapshot ?: return
            val w = scope.size.width
            val h = scope.size.height
            if (!w.isFinite() || !h.isFinite() || w <= 0f || h <= 0f) return

            val nowMs = nowUptimeMillis()
            val running = animClock.sync(snap.timeS, snap.shaderFlags, nowMs)
            if (liveTickerEnabled && running) {
                tickState.longValue // subscribe draw phase to 60 Hz animation invalidation
                wantsTick = true
                if (remembered) scheduleNext()
            } else {
                wantsTick = false
                cancelTick()
            }
            val resolvedTimeS = animClock.resolveTimeS(snap.shaderFlags, nowMs)
            lastResolvedTimeS = resolvedTimeS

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
                        resolvedTimeS,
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
                    val bmp = runtimeCache.getOrRenderFallbackBitmapDouble(
                        snap.preset,
                        w.toDouble(),
                        h.toDouble(),
                        resolvedTimeS,
                        cachedUniforms,
                    )
                    if (bmp != null) {
                        // Draw into exact float `scope.size` (`RectF(0, 0, w, h)`) so fractional
                        // bounds never overflow when `clip_to_bounds` is false.
                        srcRect.set(0, 0, bmp.width, bmp.height)
                        dstRectF.set(0f, 0f, w, h)
                        drawContext.canvas.nativeCanvas.drawBitmap(bmp, srcRect, dstRectF, bitmapPaint)
                    }
                }
            }

            if (clip) {
                if (radiusPx > 0f) {
                    clipPath.rewind()
                    if (snap.continuousCorners) {
                        ClipGeometry.emitContinuousRRect(0f, 0f, w, h, radiusPx, clipSink)
                    } else {
                        clipPath.addRoundRect(
                            RoundRect(
                                rect = Rect(0f, 0f, w, h),
                                cornerRadius = CornerRadius(radiusPx, radiusPx),
                            ),
                        )
                    }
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
        private const val FRAME_TICK_INTERVAL_MS = 16L

        fun copyResource(resources: NvResourceLookup, resId: Int, expectedKind: Key64): NvImmutableBytes? {
            if (resId == 0) return null
            val res = resources.resource(resId) ?: return null
            if (res.kind != expectedKind) return null
            val bytes = ByteArray(res.bytes.remaining())
            res.bytes.duplicate().get(bytes)
            return NvImmutableBytes(bytes)
        }
    }
}
