package io.github.nativeview.modules.shader.compose

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.layout.Layout
import io.github.nativeview.compose.NvImmutableBytes
import io.github.nativeview.modules.shader.ShaderFlags
import io.github.nativeview.modules.shader.ShaderRuntimeCache
import io.github.nativeview.modules.shader.ShaderUniforms
import io.github.nativeview.modules.shader.generated.NvShaderTables.Values.ShaderPreset

/**
 * Standalone Jetpack Compose fragment shader. It paints through the painter of
 * [NvShaderComposeComponent]: `RuntimeShader` on API 33+, a cached CPU preset `Bitmap` elsewhere, and
 * a redraw per frame only while [animate] is set and [paused] is not.
 *
 * Requires no `NvSurfaceController` or Rust scene host. The size comes from [modifier].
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
    val painter = remember(runtimeCache) { NvShaderComposeComponent.ShaderComposePainter(runtimeCache) }
    val reduced = io.github.nativeview.compose.rememberNvReducedMotion()
    androidx.compose.runtime.SideEffect { painter.setReducedMotion(reduced) }
    val snapshot = NvShaderSnapshot(
        preset = preset,
        sourceBytes = remember(sourceBytes) { sourceBytes.orNullIfEmpty() },
        uniformsBytes = remember(uniformsBytes) { uniformsBytes.orNullIfEmpty() },
        timeS = ShaderUniforms.sanitizeF32(timeS),
        shaderFlags = (if (animate) ShaderFlags.ANIMATE else 0) or
            (if (paused) ShaderFlags.PAUSED else 0) or
            (if (clipToBounds) ShaderFlags.CLIP_TO_BOUNDS else 0),
        borderRadiusDp = if (cornerRadiusDp.isFinite() && cornerRadiusDp > 0f) cornerRadiusDp else 0f,
        continuousCorners = continuousCorners,
        resourceId = 0,
        uniformsResourceId = 0,
    )
    Layout(modifier = modifier.drawBehind { painter.draw(this, snapshot) }) { _, constraints ->
        layout(constraints.minWidth, constraints.minHeight) {}
    }
}

private fun ByteArray?.orNullIfEmpty(): NvImmutableBytes? =
    this?.takeIf { it.isNotEmpty() }?.let { NvImmutableBytes(it.copyOf()) }
