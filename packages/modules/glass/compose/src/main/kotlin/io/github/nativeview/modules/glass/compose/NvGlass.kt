package io.github.nativeview.modules.glass.compose

import android.os.Build
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.shape.GenericShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import io.github.nativeview.host.ClipGeometry
import io.github.nativeview.host.Rgba
import io.github.nativeview.modules.glass.GlassProps
import io.github.nativeview.modules.glass.NvGlassSurfaceView
import io.github.nativeview.modules.glass.generated.NvGlassPolicy
import io.github.nativeview.modules.glass.generated.NvGlassTables

internal fun buildGlassClipShape(borderRadiusDp: Float, continuousCorners: Boolean, density: Float): Shape =
    when {
        !borderRadiusDp.isFinite() || borderRadiusDp <= 0f -> RectangleShape
        !continuousCorners -> RoundedCornerShape(borderRadiusDp.dp)
        else -> {
            val d = if (density.isFinite() && density > 0f) density else 1f
            val rPx = borderRadiusDp * d
            GenericShape { size, _ ->
                val clamped = GlassProps.clampCornerRadius(rPx, size.width, size.height)
                ClipGeometry.emitContinuousRRect(
                    0f, 0f, size.width, size.height, clamped,
                    object : ClipGeometry.PathSink {
                        override fun moveTo(px: Float, py: Float) { moveTo(px, py) }
                        override fun lineTo(px: Float, py: Float) { lineTo(px, py) }
                        override fun cubicTo(c1x: Float, c1y: Float, c2x: Float, c2y: Float, px: Float, py: Float) {
                            cubicTo(c1x, c1y, c2x, c2y, px, py)
                        }
                        override fun close() { close() }
                    },
                )
            }
        }
    }

private fun argbToPackedRgba(argb: Int): Int {
    val a = (argb ushr 24) and 0xFF
    val r = (argb ushr 16) and 0xFF
    val g = (argb ushr 8) and 0xFF
    val b = argb and 0xFF
    return (a shl 24) or (b shl 16) or (g shl 8) or r
}

/**
 * Standalone Jetpack Compose Liquid Glass container (`NvGlass`) backed by [NvGlassSurfaceView]
 * (shared O(1) backdrop blur pyramid + Android 13+ AGSL lens refraction shader, 0 Hz at rest) on
 * API 31+ and frosted tint + dual-angle specular rim fallback on API < 31.
 *
 * Requires zero `NvSurfaceController` or Rust scene host.
 */
@Composable
fun NvGlass(
    modifier: Modifier = Modifier,
    variant: Int = NvGlassTables.Values.GlassVariant.REGULAR,
    tint: Color? = null,
    cornerRadiusDp: Float = 16f,
    continuousCorners: Boolean = true,
    refraction: Float = -1f,
    specular: Float = -1f,
    interactive: Boolean = false,
    mergeGroup: Int = 0,
    mergeSpacingDp: Float = NvGlassPolicy.GLASS_DEFAULT_MERGE_SPACING_PX.toFloat(),
    opacity: Float = 1f,
    content: @Composable BoxScope.() -> Unit = {},
) {
    val tintArgb = tint?.toArgb()
    val props = remember(
        variant,
        tintArgb,
        cornerRadiusDp,
        continuousCorners,
        refraction,
        specular,
        interactive,
        mergeGroup,
        mergeSpacingDp,
        opacity,
    ) {
        val builder = GlassProps.builder()
            .variant(variant)
            .cornerRadiusDp(cornerRadiusDp)
            .continuousCorners(continuousCorners)
            .refraction(refraction)
            .specular(specular)
            .interactive(interactive)
            .mergeGroup(mergeGroup)
            .mergeSpacingDp(mergeSpacingDp)
            .opacity(opacity)
        if (tintArgb != null) {
            builder.tintRgba(argbToPackedRgba(tintArgb))
        }
        builder.build()
    }
    NvGlass(props = props, modifier = modifier, content = content)
}

/**
 * Standalone Jetpack Compose Liquid Glass container accepting a prebuilt [GlassProps].
 */
@Composable
fun NvGlass(
    props: GlassProps,
    modifier: Modifier = Modifier,
    content: @Composable BoxScope.() -> Unit = {},
) {
    if (!props.hasEffect()) {
        Box(modifier = modifier, content = content)
        return
    }
    val density = LocalDensity.current.density

    Box(modifier = modifier) {
        if (Build.VERSION.SDK_INT >= 31) {
            AndroidView(
                modifier = Modifier.matchParentSize(),
                factory = { ctx -> NvGlassSurfaceView(ctx) },
                update = { view -> view.applyProps(props, density) },
                onRelease = { view -> view.detach() },
            )
        } else {
            val shape = buildGlassClipShape(props.cornerRadiusDp, props.continuousCorners, density)
            val spec = props.resolvedSpecular()
            val rimBrush = Brush.linearGradient(
                0.0f to Color.White.copy(alpha = (0.72f * spec).coerceIn(0f, 0.94f)),
                0.48f to Color.White.copy(alpha = (0.14f * spec).coerceIn(0f, 0.40f)),
                1.0f to Color.White.copy(alpha = (0.45f * spec).coerceIn(0f, 0.78f)),
            )
            val washColor = Color.White.copy(alpha = (props.baseTintAlpha() + 0.08f).coerceIn(0.05f, 0.42f))
            val tintRgba = props.effectiveTintRgba()
            var bgMod = Modifier
                .matchParentSize()
                .clip(shape)
                .background(washColor)
            if (tintRgba != 0) {
                bgMod = bgMod.background(Color(Rgba.toArgb(tintRgba)))
            }
            if (spec > 0.01f) {
                bgMod = bgMod.border(1.25.dp, rimBrush, shape)
            }
            Box(modifier = bgMod)
        }
        content()
    }
}
