package io.github.nativeview.modules.blur.compose

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.shape.GenericShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.BlurredEdgeTreatment
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.host.ClipGeometry
import io.github.nativeview.host.Key64
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.modules.blur.BlurProps
import io.github.nativeview.modules.blur.generated.NvBlurTables

/** Compose-immutable snapshot of an `nv.blur_surface` node captured during `NvSceneCapture`. */
@Immutable
data class NvBlurSnapshot(
    val material: Int,
    val intensity: Float,
    val hasTint: Boolean,
    val tintRgba: Int,
    val borderRadiusDp: Float,
    val continuousCorners: Boolean,
    val opacity: Float,
    val visible: Boolean,
) : NvComponentSnapshot {
    val blurRadiusDp: Float
        get() = BlurProps.blurRadiusDp(material, intensity)

    val effectiveTintRgba: Int
        get() = if (hasTint && ((tintRgba ushr 24) and 0xFF) > 0) tintRgba else 0

    val frostTintRgba: Int
        get() = if (blurRadiusDp > 0f) BlurProps.materialFrostTintRgba(material, intensity) else 0

    val hasEffect: Boolean
        get() = visible && opacity > 0.001f && (blurRadiusDp > 0f || effectiveTintRgba != 0)
}

/** Builds a circular or G2 continuous squircle clip [Shape] matching `nv.visual`. */
internal fun buildBlurClipShape(borderRadiusDp: Float, continuousCorners: Boolean, density: Float): Shape =
    when {
        !borderRadiusDp.isFinite() || borderRadiusDp <= 0f -> RectangleShape
        !continuousCorners -> RoundedCornerShape(borderRadiusDp.dp)
        else -> {
            val d = if (density.isFinite() && density > 0f) density else 1f
            val rPx = borderRadiusDp * d
            GenericShape { size, _ ->
                val clamped = BlurProps.clampCornerRadius(rPx, size.width, size.height)
                if (clamped > 0f) {
                    ClipGeometry.emitContinuousRRect(
                        0f,
                        0f,
                        size.width,
                        size.height,
                        clamped,
                        object : ClipGeometry.PathSink {
                            override fun moveTo(px: Float, py: Float) = this@GenericShape.moveTo(px, py)
                            override fun lineTo(px: Float, py: Float) = this@GenericShape.lineTo(px, py)
                            override fun cubicTo(
                                c1x: Float,
                                c1y: Float,
                                c2x: Float,
                                c2y: Float,
                                px: Float,
                                py: Float,
                            ) = this@GenericShape.cubicTo(c1x, c1y, c2x, c2y, px, py)

                            override fun close() = this@GenericShape.close()
                        },
                    )
                }
            }
        }
    }

/**
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.blur_surface`:
 * renders a clipped backdrop layer using native Compose [Modifier.blur] (backed by Android 12+
 * `RenderEffect` on API 31+ with graceful translucent frost/tint fallback on API < 31) and
 * optional tint overlay behind crisp, unblurred foreground [children].
 */
@Stable
class NvBlurComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvBlurTables.BlurSurface.KEY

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
        val props = BlurProps.read(scene, table, nodeIndex, row)
        return NvBlurSnapshot(
            material = props.material,
            intensity = props.intensity,
            hasTint = props.hasTint,
            tintRgba = props.tintRgba,
            borderRadiusDp = props.borderRadiusDp,
            continuousCorners = props.continuousCorners,
            opacity = props.opacity,
            visible = props.visible,
        )
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        children: @Composable () -> Unit,
    ) {
        val snap = snapshot as? NvBlurSnapshot
        if (snap == null || !snap.hasEffect) {
            Box(modifier) { children() }
            return
        }
        val density = LocalDensity.current.density
        val shape = buildBlurClipShape(snap.borderRadiusDp, snap.continuousCorners, density)
        val radiusDp = snap.blurRadiusDp
        val frostRgba = snap.frostTintRgba
        val tintRgba = snap.effectiveTintRgba

        Box(modifier) {
            if (radiusDp > 0f && frostRgba != 0) {
                Box(
                    Modifier
                        .matchParentSize()
                        .clip(shape)
                        .blur(radius = radiusDp.dp, edgeTreatment = BlurredEdgeTreatment(shape))
                        .background(Color(Rgba.toArgb(frostRgba)), shape),
                )
            }
            if (tintRgba != 0) {
                Box(
                    Modifier
                        .matchParentSize()
                        .clip(shape)
                        .background(Color(Rgba.toArgb(tintRgba)), shape),
                )
            }
            children()
        }
    }
}
