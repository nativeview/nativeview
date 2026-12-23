package io.github.nativeview.modules.lottie.compose

import android.provider.Settings
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Matrix
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Fill
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.platform.LocalContext
import io.github.nativeview.hybrid.LottieClient
import io.github.nativeview.modules.lottie.LottieEvaluator
import io.github.nativeview.modules.lottie.LottieGeometry
import io.github.nativeview.modules.lottie.LottiePlayback
import io.github.nativeview.modules.lottie.LottieProps
import io.github.nativeview.modules.lottie.generated.NvLottiePolicy
import io.github.nativeview.modules.lottie.generated.NvLottieTables
import java.nio.ByteBuffer

/**
 * Standalone Jetpack Compose Lottie animation player backed by the shared JVM [LottieEvaluator]
 * and on-demand [withFrameNanos] ticks (0 Hz at rest when paused, scrubbed, finished, or in
 * reduced-motion poster mode).
 */
@Composable
fun NvLottie(
    assetBytes: ByteArray?,
    modifier: Modifier = Modifier,
    playing: Boolean = true,
    loopMode: Int = NvLottieTables.Values.LottieLoopMode.LOOP,
    fit: Int = NvLottieTables.Values.LottieFit.CONTAIN,
    speed: Float = 1f,
    progress: Float = -1f,
    startFrame: Float = -1f,
    endFrame: Float = -1f,
    reducedMotionFrame: Float = -1f,
    playSeq: Int = 0,
    reducedMotion: Boolean = false,
    onComplete: (() -> Unit)? = null,
) {
    val props = rememberLottieProps(
        playing = playing,
        loopMode = loopMode,
        fit = fit,
        speed = speed,
        progress = progress,
        startFrame = startFrame,
        endFrame = endFrame,
        reducedMotionFrame = reducedMotionFrame,
        playSeq = playSeq,
        reducedMotion = reducedMotion,
    )
    NvLottie(
        assetBytes = assetBytes,
        props = props,
        modifier = modifier,
        onComplete = onComplete,
    )
}

/**
 * Standalone Jetpack Compose Lottie animation player accepting a prebuilt [LottieProps].
 */
@Composable
fun NvLottie(
    assetBytes: ByteArray?,
    props: LottieProps,
    modifier: Modifier = Modifier,
    onComplete: (() -> Unit)? = null,
) {
    val words = remember(assetBytes) {
        if (assetBytes == null) null else LottiePlayback.decodeWords(ByteBuffer.wrap(assetBytes))
    }
    NvLottieContent(
        words = words,
        props = props,
        modifier = modifier,
        visible = true,
        playbackKey = Unit,
        onComplete = onComplete,
        children = {},
    )
}

/**
 * Standalone Jetpack Compose Lottie animation player that compiles standard Lottie [json]
 * via [LottieClient] inside `remember(json)`.
 */
@Composable
fun NvLottie(
    json: String,
    modifier: Modifier = Modifier,
    playing: Boolean = true,
    loopMode: Int = NvLottieTables.Values.LottieLoopMode.LOOP,
    fit: Int = NvLottieTables.Values.LottieFit.CONTAIN,
    speed: Float = 1f,
    progress: Float = -1f,
    startFrame: Float = -1f,
    endFrame: Float = -1f,
    reducedMotionFrame: Float = -1f,
    playSeq: Int = 0,
    reducedMotion: Boolean = false,
    onComplete: (() -> Unit)? = null,
) {
    val props = rememberLottieProps(
        playing = playing,
        loopMode = loopMode,
        fit = fit,
        speed = speed,
        progress = progress,
        startFrame = startFrame,
        endFrame = endFrame,
        reducedMotionFrame = reducedMotionFrame,
        playSeq = playSeq,
        reducedMotion = reducedMotion,
    )
    NvLottie(
        json = json,
        props = props,
        modifier = modifier,
        onComplete = onComplete,
    )
}

/**
 * Standalone Jetpack Compose Lottie animation player that compiles standard Lottie [json]
 * via [LottieClient] inside `remember(json)` and applies [props].
 */
@Composable
fun NvLottie(
    json: String,
    props: LottieProps,
    modifier: Modifier = Modifier,
    onComplete: (() -> Unit)? = null,
) {
    val assetBytes = remember(json) {
        compileLottieJson(json)
    }
    NvLottie(
        assetBytes = assetBytes,
        props = props,
        modifier = modifier,
        onComplete = onComplete,
    )
}

internal fun compileLottieJson(json: String): ByteArray? {
    if (json.isBlank()) return null
    return runCatching {
        LottieClient().use { client -> client.parseJson(json) }
    }.getOrNull()
}

@Composable
private fun rememberLottieProps(
    playing: Boolean,
    loopMode: Int,
    fit: Int,
    speed: Float,
    progress: Float,
    startFrame: Float,
    endFrame: Float,
    reducedMotionFrame: Float,
    playSeq: Int,
    reducedMotion: Boolean,
): LottieProps {
    val flags = if (reducedMotion) NvLottiePolicy.LOTTIE_FLAG_REDUCED_MOTION else 0
    return remember(
        playing,
        loopMode,
        fit,
        flags,
        speed,
        progress,
        startFrame,
        endFrame,
        reducedMotionFrame,
        playSeq,
    ) {
        LottieProps(
            playing,
            loopMode,
            fit,
            flags,
            speed,
            progress,
            startFrame,
            endFrame,
            reducedMotionFrame,
            playSeq,
        )
    }
}

@Composable
internal fun NvLottieContent(
    words: IntArray?,
    props: LottieProps,
    modifier: Modifier,
    visible: Boolean,
    playbackKey: Any,
    onComplete: (() -> Unit)?,
    children: @Composable () -> Unit,
) {
    if (words == null) {
        Box(modifier = modifier) { children() }
        return
    }
    val header = remember(words) {
        val h = LottiePlayback.Header()
        if (LottiePlayback.parseHeader(words, h)) h else null
    }
    if (header == null) {
        Box(modifier = modifier) { children() }
        return
    }

    val ctx = LocalContext.current
    val systemReducedMotion = remember(ctx) {
        try {
            Settings.Global.getFloat(
                ctx.contentResolver,
                Settings.Global.ANIMATOR_DURATION_SCALE,
                1f,
            ) == 0f
        } catch (_: Throwable) {
            false
        }
    }

    val playback = remember(playbackKey) { LottiePlayback() }
    val evaluator = remember(playbackKey) { LottieEvaluator() }
    val scratchPath = remember { Path() }
    val scratchMatrix = remember { Matrix() }
    val fit6 = remember { FloatArray(6) }
    var frameTick by remember { mutableLongStateOf(0L) }
    val currentOnComplete by rememberUpdatedState(onComplete)

    playback.step(props, header, 0f, systemReducedMotion)
    evaluator.evaluateFrame(words, header, playback.frame)

    val shouldRun = visible && playback.wantsTick(props, header, systemReducedMotion)
    LaunchedEffect(props, words, shouldRun, systemReducedMotion) {
        var lastNanos = 0L
        while (visible && playback.wantsTick(props, header, systemReducedMotion)) {
            withFrameNanos { now ->
                val dtS = if (lastNanos == 0L) (1f / 60f) else ((now - lastNanos) * 1e-9f).coerceAtLeast(0f)
                lastNanos = now
                playback.step(props, header, dtS, systemReducedMotion)
                evaluator.evaluateFrame(words, header, playback.frame)
                if (playback.justCompleted) {
                    currentOnComplete?.invoke()
                }
                frameTick = now
            }
        }
    }

    Box(modifier = modifier) {
        children()
        Canvas(modifier = Modifier.matchParentSize()) {
            @Suppress("UNUSED_VARIABLE")
            val tick = frameTick
            drawEvaluatedLottie(
                evaluator = evaluator,
                header = header,
                fit = props.fit,
                scratchPath = scratchPath,
                scratchMatrix = scratchMatrix,
                fit6 = fit6,
            )
        }
    }
}

internal fun DrawScope.drawEvaluatedLottie(
    evaluator: LottieEvaluator,
    header: LottiePlayback.Header,
    fit: Int,
    scratchPath: Path,
    scratchMatrix: Matrix,
    fit6: FloatArray,
) {
    if (evaluator.cmdCount == 0 || size.width <= 0f || size.height <= 0f) return
    LottieGeometry.computeFit(header.width, header.height, size.width, size.height, fit, fit6)
    val mv = scratchMatrix.values
    mv[0] = fit6[0]; mv[1] = fit6[1]; mv[2] = 0f; mv[3] = 0f
    mv[4] = fit6[2]; mv[5] = fit6[3]; mv[6] = 0f; mv[7] = 0f
    mv[8] = 0f;      mv[9] = 0f;      mv[10] = 1f; mv[11] = 0f
    mv[12] = fit6[4]; mv[13] = fit6[5]; mv[14] = 0f; mv[15] = 1f

    clipRect {
        withTransform({ transform(scratchMatrix) }) {
            val pb = evaluator.pathCmds
            for (i in 0 until evaluator.cmdCount) {
                scratchPath.reset()
                scratchPath.fillType =
                    if (evaluator.cmdEvenOdd[i]) PathFillType.EvenOdd else PathFillType.NonZero
                val s = evaluator.cmdStart[i]
                val e = evaluator.cmdEnd[i]
                for (k in s until e) {
                    val o = k * 6
                    when (pb.kinds[k]) {
                        LottieGeometry.CMD_MOVE -> scratchPath.moveTo(pb.coords[o], pb.coords[o + 1])
                        LottieGeometry.CMD_LINE -> scratchPath.lineTo(pb.coords[o], pb.coords[o + 1])
                        LottieGeometry.CMD_CUBIC -> scratchPath.cubicTo(
                            pb.coords[o], pb.coords[o + 1],
                            pb.coords[o + 2], pb.coords[o + 3],
                            pb.coords[o + 4], pb.coords[o + 5],
                        )
                        LottieGeometry.CMD_CLOSE -> scratchPath.close()
                    }
                }
                val color = Color(evaluator.cmdArgb[i])
                if (!evaluator.cmdIsStroke[i]) {
                    drawPath(path = scratchPath, color = color, style = Fill)
                } else {
                    val cap = when (evaluator.cmdCap[i].toInt()) {
                        0 -> StrokeCap.Butt
                        2 -> StrokeCap.Square
                        else -> StrokeCap.Round
                    }
                    val join = when (evaluator.cmdJoin[i].toInt()) {
                        0 -> StrokeJoin.Miter
                        2 -> StrokeJoin.Bevel
                        else -> StrokeJoin.Round
                    }
                    drawPath(
                        path = scratchPath,
                        color = color,
                        style = Stroke(
                            width = evaluator.cmdStrokeWidth[i],
                            miter = evaluator.cmdMiter[i],
                            cap = cap,
                            join = join,
                        ),
                    )
                }
            }
        }
    }
}
