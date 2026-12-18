package io.github.nativeview.modules.glass.compose

import android.os.Build
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.shape.GenericShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.host.ClipGeometry
import io.github.nativeview.host.Key64
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.glass.GlassProps
import io.github.nativeview.modules.glass.NvGlassSurfaceView
import io.github.nativeview.modules.glass.generated.NvGlassTables

/** Compose-immutable snapshot of an `nv.glass` node captured during `NvSceneCapture`. */
@Immutable
data class NvGlassSnapshot(
    val props: GlassProps,
) : NvComponentSnapshot

private fun buildGlassClipShape(borderRadiusDp: Float, continuousCorners: Boolean, density: Float): Shape =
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

/**
 * Jetpack Compose `nv.glass` component: on Android 12+ (API 31+) hosts [NvGlassSurfaceView] as the
 * backdrop layer so Compose glass surfaces share the root's O(1) downsampled blur pyramid and
 * Android 13+ AGSL refraction shader (0 Hz at rest); on API < 31 falls back to frosted tint +
 * dual-angle specular rim.
 */
class NvGlassComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 get() = NvGlassTables.Glass.KEY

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
        val visualTable = scene.findTable(NvTables.Visual.KEY)
        val visualRow = if (visualTable != null) scene.rowOf(visualTable, nodeIndex) else -1
        return NvGlassSnapshot(GlassProps.decode(table, row, visualTable, visualRow))
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        children: @Composable () -> Unit,
    ) {
        val snap = snapshot as? NvGlassSnapshot
        if (snap == null || !snap.props.hasEffect()) {
            Box(modifier = modifier) { children() }
            return
        }
        val props = snap.props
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
            children()
        }
    }
}
