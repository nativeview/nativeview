package io.github.nativeview.modules.shader.compose

import android.graphics.Paint
import android.graphics.Rect as AndroidRect
import android.graphics.RectF as AndroidRectF
import android.os.SystemClock
import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.nativeCanvas
import io.github.nativeview.host.ClipGeometry
import io.github.nativeview.modules.shader.ShaderAnimClock
import io.github.nativeview.modules.shader.ShaderFlags
import io.github.nativeview.modules.shader.ShaderRuntimeCache
import io.github.nativeview.modules.shader.ShaderSource
import io.github.nativeview.modules.shader.ShaderUniforms
import io.github.nativeview.modules.shader.generated.NvShaderTables.Values.ShaderPreset
import java.nio.ByteBuffer
import kotlin.math.min

/**
 * Standalone Jetpack Compose fragment shader composable (`NvShader`) backed by [ShaderRuntimeCache]
 * (API 33+ `RuntimeShader` + [ShaderBrush], with bounded-LRU CPU preset `Bitmap` fallback on
 * API < 33) and on-demand [withFrameNanos] ticks (0 Hz at rest when static or paused).
 *
 * Requires zero `NvSurfaceController` or Rust scene host.
 */
@Composable
fun NvShader(
    modifier: Modifier = Modifier,
    preset: Int = ShaderPreset.MESH_GRADIENT,
    sourceBytes: ByteArray? = null,
    uniformsBytes: ByteArray? = null,
    timeS: Float = 0f,
    animate: Boolean = false,
    paused: Boolean = false,
    clipToBounds: Boolean = true,
    cornerRadiusDp: Float = 0f,
    continuousCorners: Boolean = false,
    runtimeCache: ShaderRuntimeCache = remember { ShaderRuntimeCache() },
) {
    val sanitizedTimeS = ShaderUniforms.sanitizeF32(timeS)
    var flags = 0
    if (animate) flags = flags or ShaderFlags.ANIMATE
    if (paused) flags = flags or ShaderFlags.PAUSED
    if (clipToBounds) flags = flags or ShaderFlags.CLIP_TO_BOUNDS

    val source = remember(sourceBytes) {
        if (sourceBytes != null && sourceBytes.isNotEmpty()) {
            ShaderSource.tryDecode(ByteBuffer.wrap(sourceBytes))
        } else {
            null
        }
    }
    val uniforms = remember(uniformsBytes) {
        if (uniformsBytes != null && uniformsBytes.isNotEmpty()) {
            ShaderUniforms.tryDecode(ByteBuffer.wrap(uniformsBytes))
        } else {
            null
        }
    }
    val animClock = remember { ShaderAnimClock() }
    val clipPath = remember { Path() }
    val clipSink = remember(clipPath) {
        object : ClipGeometry.PathSink {
            override fun moveTo(px: Float, py: Float) = clipPath.moveTo(px, py)
            override fun lineTo(px: Float, py: Float) = clipPath.lineTo(px, py)
            override fun cubicTo(c1x: Float, c1y: Float, c2x: Float, c2y: Float, px: Float, py: Float) =
                clipPath.cubicTo(c1x, c1y, c2x, c2y, px, py)
            override fun close() = clipPath.close()
        }
    }
    val bitmapPaint = remember { Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG) }
    val srcRect = remember { AndroidRect() }
    val dstRectF = remember { AndroidRectF() }

    val running = ShaderFlags.isRunning(flags)
    var frameTick by remember { mutableLongStateOf(0L) }

    LaunchedEffect(sanitizedTimeS, flags) {
        animClock.sync(sanitizedTimeS, flags, SystemClock.uptimeMillis())
    }

    LaunchedEffect(running) {
        if (!running) return@LaunchedEffect
        while (true) {
            withFrameNanos { frameNanos ->
                frameTick = frameNanos
            }
        }
    }

    Canvas(modifier = modifier) {
        @Suppress("UNUSED_VARIABLE")
        val observedTick = frameTick
        val w = size.width
        val h = size.height
        if (!w.isFinite() || !h.isFinite() || w <= 0f || h <= 0f) return@Canvas

        val d = if (density.isFinite() && density > 0f) density else 1f
        val resolvedTime = animClock.resolvedTimeS(sanitizedTimeS, flags, SystemClock.uptimeMillis())

        val paintBlock: () -> Unit = {
            val runtimeShader = runtimeCache.resolveRuntimeShader(preset, source, uniforms, w, h, resolvedTime, d)
            if (runtimeShader != null) {
                drawRect(brush = ShaderBrush(runtimeShader), topLeft = Offset.Zero, size = size)
            } else {
                val bmp = runtimeCache.resolveCpuBitmap(preset, source, uniforms, w, h, resolvedTime, d)
                if (bmp != null) {
                    srcRect.set(0, 0, bmp.width, bmp.height)
                    dstRectF.set(0f, 0f, w, h)
                    drawContext.canvas.nativeCanvas.drawBitmap(bmp, srcRect, dstRectF, bitmapPaint)
                }
            }
        }

        if (!clipToBounds) {
            paintBlock()
            return@Canvas
        }

        val rPx = if (cornerRadiusDp.isFinite() && cornerRadiusDp > 0f) {
            min(cornerRadiusDp * d, 0.5f * min(w, h))
        } else {
            0f
        }
        if (rPx > 0f) {
            clipPath.reset()
            if (continuousCorners) {
                ClipGeometry.emitContinuousRRect(0f, 0f, w, h, rPx, clipSink)
            } else {
                clipPath.addRoundRect(RoundRect(Rect(0f, 0f, w, h), CornerRadius(rPx, rPx)))
            }
            clipPath(clipPath) { paintBlock() }
        } else {
            clipRect(0f, 0f, w, h) { paintBlock() }
        }
    }
}
