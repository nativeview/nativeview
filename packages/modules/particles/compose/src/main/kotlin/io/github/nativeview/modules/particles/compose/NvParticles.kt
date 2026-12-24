package io.github.nativeview.modules.particles.compose

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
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
import io.github.nativeview.modules.particles.ParticlePool
import io.github.nativeview.modules.particles.ParticlesProps
import io.github.nativeview.modules.particles.generated.NvParticlesPolicy
import io.github.nativeview.modules.particles.generated.NvParticlesTables
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.roundToInt
import kotlin.math.sin

/** Built-in particle emitter presets matching Rust `ParticleSpec`. */
enum class NvParticlesPreset {
    Confetti,
    Sparkles,
    CelebrationBurst,
    CoinBurst;

    fun toProps(
        burstSeq: Int = 0,
        reducedMotion: Boolean = false,
        paused: Boolean = false,
        clipToBounds: Boolean = false,
    ): ParticlesProps {
        var flags = 0
        if (reducedMotion) flags = flags or NvParticlesPolicy.PARTICLES_FLAG_REDUCED_MOTION
        if (paused) flags = flags or NvParticlesPolicy.PARTICLES_FLAG_PAUSED
        if (clipToBounds) flags = flags or NvParticlesPolicy.PARTICLES_FLAG_CLIP_TO_BOUNDS
        val base = when (this) {
            Confetti -> ParticlesProps.confetti(burstSeq)
            Sparkles -> ParticlesProps.sparkles(burstSeq)
            CelebrationBurst -> ParticlesProps.celebrationBurst(burstSeq)
            CoinBurst -> ParticlesProps.coinBurst(burstSeq)
        }
        return if (flags != 0) base.withFlags(flags) else base
    }
}

/**
 * Standalone Jetpack Compose particle emitter rendering the zero-allocation JVM [ParticlePool]
 * onto a non-interactive [Canvas] driven by [withFrameNanos] **only while active** (0 Hz at rest).
 *
 * Requires no `NvSurface` or `NvComposeComponentRegistry`.
 */
@Composable
fun NvParticles(
    props: ParticlesProps = ParticlesProps.confetti(),
    modifier: Modifier = Modifier,
    burstSeq: Int = props.burstSeq,
    salt: Int = 0,
    onBurstComplete: (() -> Unit)? = null,
) {
    val effectiveProps = remember(props, burstSeq) {
        if (burstSeq == props.burstSeq) props else props.withBurstSeq(burstSeq)
    }
    val density = LocalDensity.current.density.coerceAtLeast(1f)
    val pool = remember(salt) { ParticlePool(salt) }
    val scratchPath = remember { Path() }
    val latestOnBurstComplete by rememberUpdatedState(onBurstComplete)
    var frameTick by remember { mutableLongStateOf(0L) }
    var logicalW by remember { mutableLongStateOf(320L) }
    var logicalH by remember { mutableLongStateOf(200L) }

    val w = logicalW.toFloat().coerceAtLeast(1f)
    val h = logicalH.toFloat().coerceAtLeast(1f)
    if (pool.syncConfig(effectiveProps, w, h, false)) {
        frameTick += 1L
    }
    val shouldRun = pool.isActive() ||
        (!effectiveProps.isPaused() && effectiveProps.isStream() && effectiveProps.birthRate > 0f)

    LaunchedEffect(
        effectiveProps.burstSeq,
        effectiveProps.mode,
        effectiveProps.flags,
        effectiveProps.birthRate,
        shouldRun,
    ) {
        var lastNanos = 0L
        var hadActiveBurst = false
        while (pool.isActive() ||
            (!effectiveProps.isPaused() && effectiveProps.isStream() && effectiveProps.birthRate > 0f)
        ) {
            if (!effectiveProps.isStream() && pool.activeCount() > 0) {
                hadActiveBurst = true
            }
            withFrameNanos { now ->
                val dtS = if (lastNanos == 0L) 0.016f else ((now - lastNanos) * 1e-9f).coerceAtLeast(0f)
                lastNanos = now
                pool.step(
                    effectiveProps,
                    dtS,
                    logicalW.toFloat().coerceAtLeast(1f),
                    logicalH.toFloat().coerceAtLeast(1f),
                    false,
                )
                frameTick = now
            }
        }
        if (hadActiveBurst && !effectiveProps.isPaused() && !effectiveProps.isStream() && pool.activeCount() == 0) {
            latestOnBurstComplete?.invoke()
        }
    }

    Canvas(
        modifier = modifier.onSizeChanged { sz ->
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
            if (effectiveProps.clipsToBounds()) {
                clipRect { drawAll() }
            } else {
                drawAll()
            }
        }
    }
}

/** Convenience overload creating a standalone [NvParticles] emitter from a built-in [NvParticlesPreset]. */
@Composable
fun NvParticles(
    preset: NvParticlesPreset,
    burstSeq: Int = 0,
    modifier: Modifier = Modifier,
    reducedMotion: Boolean = false,
    paused: Boolean = false,
    clipToBounds: Boolean = false,
    salt: Int = 0,
    onBurstComplete: (() -> Unit)? = null,
) {
    val props = remember(preset, burstSeq, reducedMotion, paused, clipToBounds) {
        preset.toProps(
            burstSeq = burstSeq,
            reducedMotion = reducedMotion,
            paused = paused,
            clipToBounds = clipToBounds,
        )
    }
    NvParticles(
        props = props,
        modifier = modifier,
        burstSeq = burstSeq,
        salt = salt,
        onBurstComplete = onBurstComplete,
    )
}

internal fun DrawScope.drawParticle(pool: ParticlePool, i: Int, density: Float, path: Path) {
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
