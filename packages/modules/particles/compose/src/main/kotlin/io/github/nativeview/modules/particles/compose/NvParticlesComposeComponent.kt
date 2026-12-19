package io.github.nativeview.modules.particles.compose

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.modules.particles.ParticlePool
import io.github.nativeview.modules.particles.ParticlesProps
import io.github.nativeview.modules.particles.generated.NvParticlesTables
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.roundToInt
import kotlin.math.sin

@Immutable
data class NvParticlesSnapshot(
    val nodeId: Int,
    val props: ParticlesProps,
) : NvComponentSnapshot

/**
 * Jetpack Compose `nv.particles` component rendering the shared JVM [ParticlePool] onto a
 * non-interactive [Canvas] driven by [withFrameNanos] **only while active** (0 Hz at rest).
 */
class NvParticlesComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 get() = NvParticlesTables.Particles.KEY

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
        return NvParticlesSnapshot(scene.nodeId(nodeIndex), ParticlesProps.decode(table, row))
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        children: @Composable () -> Unit,
    ) {
        val snap = snapshot as? NvParticlesSnapshot
        if (snap == null) {
            Box(modifier = modifier) { children() }
            return
        }
        val props = snap.props
        val density = LocalDensity.current.density.coerceAtLeast(1f)
        val pool = remember(snap.nodeId) { ParticlePool(snap.nodeId) }
        val scratchPath = remember { Path() }
        var frameTick by remember { mutableLongStateOf(0L) }
        var logicalW by remember { mutableLongStateOf(320L) }
        var logicalH by remember { mutableLongStateOf(200L) }

        val w = (logicalW.toFloat()).coerceAtLeast(1f)
        val h = (logicalH.toFloat()).coerceAtLeast(1f)
        if (pool.syncConfig(props, w, h, false)) {
            frameTick += 1L
        }
        val shouldRun = pool.isActive() || (!props.isPaused() && props.isStream() && props.birthRate > 0f)

        LaunchedEffect(props.burstSeq, props.mode, props.flags, props.birthRate, shouldRun) {
            var lastNanos = 0L
            while (pool.isActive() || (!props.isPaused() && props.isStream() && props.birthRate > 0f)) {
                withFrameNanos { now ->
                    val dtS = if (lastNanos == 0L) 0.016f else ((now - lastNanos) * 1e-9f).coerceAtLeast(0f)
                    lastNanos = now
                    pool.step(props, dtS, logicalW.toFloat().coerceAtLeast(1f), logicalH.toFloat().coerceAtLeast(1f), false)
                    frameTick = now
                }
            }
        }

        Box(modifier = modifier) {
            children()
            Canvas(
                modifier = Modifier
                    .matchParentSize()
                    .onSizeChanged { sz ->
                        logicalW = (sz.width / density).roundToInt().coerceAtLeast(1).toLong()
                        logicalH = (sz.height / density).roundToInt().coerceAtLeast(1).toLong()
                    },
            ) {
                @Suppress("UNUSED_VARIABLE")
                val tick = frameTick
                val count = pool.activeCount()
                if (count > 0) {
                    val drawAll: DrawScope.() -> Unit = {
                        for (i in 0 until count) {
                            drawParticle(pool, i, density, scratchPath)
                        }
                    }
                    if (props.clipsToBounds()) {
                        clipRect { drawAll() }
                    } else {
                        drawAll()
                    }
                }
            }
        }
    }
}

private fun DrawScope.drawParticle(pool: ParticlePool, i: Int, density: Float, path: Path) {
    val packed = pool.color[i]
    val baseA = ((packed ushr 24) and 0xFF) / 255f
    val alpha = (pool.alphaAt(i) * baseA).coerceIn(0f, 1f)
    if (alpha <= 0.004f) return
    val sz = pool.size[i] * pool.lifeScaleAt(i) * density
    if (sz <= 0.5f) return

    val r = (packed and 0xFF) / 255f
    val g = ((packed ushr 8) and 0xFF) / 255f
    val b = ((packed ushr 16) and 0xFF) / 255f
    val cx = pool.x[i] * density
    val cy = pool.y[i] * density
    val deg = Math.toDegrees(pool.rotation[i].toDouble()).toFloat()

    withTransform({
        translate(left = cx, top = cy)
        rotate(degrees = deg, pivot = Offset.Zero)
    }) {
        when (pool.shape[i].toInt()) {
            NvParticlesTables.Values.ParticleShape.CONFETTI -> {
                val tumble = pool.tumbleScaleXAt(i)
                val shade = 0.72f + 0.28f * tumble
                val w = sz * 0.68f * tumble
                val h = sz * 1.24f
                drawRect(
                    color = Color(r * shade, g * shade, b * shade, alpha),
                    topLeft = Offset(-w * 0.5f, -h * 0.5f),
                    size = Size(w, h),
                )
            }
            NvParticlesTables.Values.ParticleShape.CIRCLE -> {
                val rad = sz * 0.5f
                drawCircle(color = Color(r, g, b, alpha), radius = rad, center = Offset.Zero)
                if (rad >= 3f * density) {
                    drawCircle(
                        color = Color(1f, 1f, 1f, alpha * 0.45f),
                        radius = rad * 0.25f,
                        center = Offset(-rad * 0.28f, -rad * 0.28f),
                    )
                }
            }
            NvParticlesTables.Values.ParticleShape.STAR -> {
                buildStarPath(path, 5, sz * 0.62f, sz * 0.62f * 0.42f, (-PI * 0.5).toFloat())
                drawPath(path = path, color = Color(r, g, b, alpha))
            }
            NvParticlesTables.Values.ParticleShape.SPARKLE -> {
                val outer = sz * 0.68f
                val inner = outer * 0.22f
                buildStarPath(path, 4, outer, inner, 0f)
                drawPath(path = path, color = Color(r, g, b, alpha))
                drawCircle(color = Color(1f, 1f, 1f, alpha * 0.7f), radius = inner * 0.85f, center = Offset.Zero)
            }
            else -> {
                drawCircle(
                    color = Color(r, g, b, alpha),
                    radius = sz * 0.52f,
                    center = Offset.Zero,
                    style = Stroke(width = max(1.5f * density, sz * 0.18f)),
                )
            }
        }
    }
}

private fun buildStarPath(path: Path, points: Int, outer: Float, inner: Float, startAngle: Float) {
    path.reset()
    val total = points * 2
    val step = (PI / points).toFloat()
    for (k in 0 until total) {
        val rad = if (k % 2 == 0) outer else inner
        val th = startAngle + k * step
        val px = cos(th.toDouble()).toFloat() * rad
        val py = sin(th.toDouble()).toFloat() * rad
        if (k == 0) path.moveTo(px, py) else path.lineTo(px, py)
    }
    path.close()
}
