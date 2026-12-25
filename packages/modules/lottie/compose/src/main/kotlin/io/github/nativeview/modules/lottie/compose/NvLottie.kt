package io.github.nativeview.modules.lottie.compose

import android.os.Build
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
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Matrix
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Fill
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.LayoutDirection
import io.github.nativeview.host.Rgba
import io.github.nativeview.hybrid.LottieClient
import io.github.nativeview.modules.lottie.LottieEvaluator
import io.github.nativeview.modules.lottie.LottieGeometry
import io.github.nativeview.modules.lottie.LottiePlayback
import io.github.nativeview.modules.lottie.LottieProps
import io.github.nativeview.modules.lottie.generated.NvLottiePolicy
import io.github.nativeview.modules.lottie.generated.NvLottieTables
import java.nio.ByteBuffer
import kotlin.math.hypot

/**
 * Standalone Jetpack Compose Lottie animation player backed by the shared JVM [LottieEvaluator]
 * (`NVLT` v2) and on-demand [withFrameNanos] ticks (0 Hz at rest when paused, scrubbed, finished,
 * or in reduced-motion poster mode).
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
    mirrorDirectional: Boolean = false,
    inheritTextColor: Boolean = false,
    tint: Color? = null,
    slotOverrides: ByteArray? = null,
    marker: String? = null,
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
        mirrorDirectional = mirrorDirectional,
        inheritTextColor = inheritTextColor,
        tint = tint,
    )
    NvLottie(
        assetBytes = assetBytes,
        props = props,
        modifier = modifier,
        slotOverrides = slotOverrides,
        marker = marker,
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
    slotOverrides: ByteArray? = null,
    marker: String? = null,
    onComplete: (() -> Unit)? = null,
) {
    val words = remember(assetBytes) {
        if (assetBytes == null) null else LottiePlayback.decodeWords(ByteBuffer.wrap(assetBytes))
    }
    val slotWords = remember(slotOverrides) {
        if (slotOverrides == null) null else LottiePlayback.decodeSlotWords(ByteBuffer.wrap(slotOverrides))
    }
    NvLottieContent(
        words = words,
        slotWords = slotWords,
        props = props,
        hasPrimaryColor = props.hasTint,
        primaryColorRgba = props.tintRgba,
        mirrorXOverride = null,
        marker = marker,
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
    mirrorDirectional: Boolean = false,
    inheritTextColor: Boolean = false,
    tint: Color? = null,
    slotOverrides: ByteArray? = null,
    marker: String? = null,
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
        mirrorDirectional = mirrorDirectional,
        inheritTextColor = inheritTextColor,
        tint = tint,
    )
    NvLottie(
        json = json,
        props = props,
        modifier = modifier,
        slotOverrides = slotOverrides,
        marker = marker,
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
    slotOverrides: ByteArray? = null,
    marker: String? = null,
    onComplete: (() -> Unit)? = null,
) {
    val assetBytes = remember(json) {
        compileLottieJson(json)
    }
    NvLottie(
        assetBytes = assetBytes,
        props = props,
        modifier = modifier,
        slotOverrides = slotOverrides,
        marker = marker,
        onComplete = onComplete,
    )
}

/** Looks up a named marker `[startFrame, endFrame]` in a compiled `NVLT` v2 buffer, or `null`. */
fun findLottieMarker(assetBytes: ByteArray?, name: String): FloatArray? {
    if (assetBytes == null) return null
    val words = LottiePlayback.decodeWords(ByteBuffer.wrap(assetBytes)) ?: return null
    val header = LottiePlayback.Header()
    if (!LottiePlayback.parseHeader(words, header)) return null
    return LottiePlayback.findMarker(words, header, name)
}

internal fun compileLottieJson(json: String): ByteArray? {
    if (json.isBlank()) return null
    return runCatching {
        LottieClient().use { client -> client.parseJson(json) }
    }.getOrNull()
}

private fun composeColorToRgba(color: Color): Int {
    val argb = color.toArgb()
    return Rgba.pack(
        (argb ushr 16) and 0xFF,
        (argb ushr 8) and 0xFF,
        argb and 0xFF,
        (argb ushr 24) and 0xFF,
    )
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
    mirrorDirectional: Boolean,
    inheritTextColor: Boolean,
    tint: Color?,
): LottieProps {
    var flags = 0
    if (reducedMotion) flags = flags or NvLottiePolicy.LOTTIE_FLAG_REDUCED_MOTION
    if (mirrorDirectional) flags = flags or NvLottiePolicy.LOTTIE_FLAG_MIRROR_DIRECTIONAL
    if (inheritTextColor) flags = flags or NvLottiePolicy.LOTTIE_FLAG_INHERIT_TEXT_COLOR
    val hasTint = tint != null
    val tintRgba = if (tint != null) composeColorToRgba(tint) else 0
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
        hasTint,
        tintRgba,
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
            hasTint,
            tintRgba,
        )
    }
}

@Composable
internal fun NvLottieContent(
    words: IntArray?,
    slotWords: IntArray?,
    props: LottieProps,
    hasPrimaryColor: Boolean,
    primaryColorRgba: Int,
    mirrorXOverride: Boolean?,
    marker: String?,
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

    val effectiveProps = remember(props, words, header, marker) {
        if (marker == null) {
            props
        } else {
            val range = LottiePlayback.findMarker(words, header, marker)
            if (range == null) {
                props
            } else {
                LottieProps(
                    props.assetId,
                    props.playing,
                    props.loopMode,
                    props.fit,
                    props.flags,
                    props.speed,
                    props.progress,
                    range[0],
                    range[1],
                    props.reducedMotionFrame,
                    props.playSeq,
                    props.hasTint,
                    props.tintRgba,
                    props.slotsId,
                )
            }
        }
    }

    val mirrorX = mirrorXOverride
        ?: (effectiveProps.isMirrorDirectional() && LocalLayoutDirection.current == LayoutDirection.Rtl)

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
    val matteLayerPaint = remember { Paint() }
    val matteInPaint = remember { Paint().apply { blendMode = BlendMode.DstIn } }
    val matteOutPaint = remember { Paint().apply { blendMode = BlendMode.DstOut } }
    var frameTick by remember { mutableLongStateOf(0L) }
    val currentOnComplete by rememberUpdatedState(onComplete)

    playback.step(effectiveProps, header, 0f, systemReducedMotion)
    evaluator.evaluateFrame(words, header, playback.frame, slotWords, hasPrimaryColor, primaryColorRgba, mirrorX)

    val shouldRun = visible && playback.wantsTick(effectiveProps, header, systemReducedMotion)
    LaunchedEffect(
        effectiveProps,
        words,
        slotWords,
        hasPrimaryColor,
        primaryColorRgba,
        mirrorX,
        shouldRun,
        systemReducedMotion,
    ) {
        var lastNanos = 0L
        while (visible && playback.wantsTick(effectiveProps, header, systemReducedMotion)) {
            withFrameNanos { now ->
                val dtS = if (lastNanos == 0L) (1f / 60f) else ((now - lastNanos) * 1e-9f).coerceAtLeast(0f)
                lastNanos = now
                playback.step(effectiveProps, header, dtS, systemReducedMotion)
                evaluator.evaluateFrame(
                    words,
                    header,
                    playback.frame,
                    slotWords,
                    hasPrimaryColor,
                    primaryColorRgba,
                    mirrorX,
                )
                if (playback.justCompleted) {
                    currentOnComplete?.invoke()
                }
                frameTick = now
            }
        }
    }

    Box(modifier = modifier) {
        children()
        val drawTrigger = Triple(effectiveProps, slotWords, primaryColorRgba)
        val drawFlags = (if (hasPrimaryColor) 1 else 0) or (if (mirrorX) 2 else 0)
        Canvas(modifier = Modifier.matchParentSize()) {
            @Suppress("UNUSED_VARIABLE")
            val tick = frameTick
            @Suppress("UNUSED_VARIABLE")
            val trigger = drawTrigger
            @Suppress("UNUSED_VARIABLE")
            val flags = drawFlags
            drawEvaluatedLottie(
                evaluator = evaluator,
                header = header,
                fit = effectiveProps.fit,
                scratchPath = scratchPath,
                scratchMatrix = scratchMatrix,
                fit6 = fit6,
                matteLayerPaint = matteLayerPaint,
                matteInPaint = matteInPaint,
                matteOutPaint = matteOutPaint,
            )
        }
    }
}

private fun buildComposeGradientBrush(evaluator: LottieEvaluator, cmdIdx: Int): Brush? {
    val s = evaluator.cmdStopStart[cmdIdx]
    val e = evaluator.cmdStopEnd[cmdIdx]
    val count = e - s
    if (count < 2) return null
    val stops = Array(count) { idx ->
        evaluator.gradStopOffset[s + idx] to Color(evaluator.gradStopArgb[s + idx])
    }
    val x0 = evaluator.cmdGradX0[cmdIdx]
    val y0 = evaluator.cmdGradY0[cmdIdx]
    val x1 = evaluator.cmdGradX1[cmdIdx]
    val y1 = evaluator.cmdGradY1[cmdIdx]
    return if (!evaluator.cmdGradRadial[cmdIdx]) {
        val degenerate = hypot(x1 - x0, y1 - y0) <= 1e-4f
        Brush.linearGradient(
            colorStops = stops,
            start = Offset(x0, y0),
            end = if (degenerate) Offset(x0 + 1f, y0) else Offset(x1, y1),
            tileMode = TileMode.Clamp,
        )
    } else {
        val radius = hypot(x1 - x0, y1 - y0).coerceAtLeast(1e-4f)
        val fx = evaluator.cmdGradFx[cmdIdx]
        val fy = evaluator.cmdGradFy[cmdIdx]
        if (Build.VERSION.SDK_INT >= 31 && hypot(fx - x0, fy - y0) > 1e-4f) {
            val colors = LongArray(count) { idx -> android.graphics.Color.pack(evaluator.gradStopArgb[s + idx]) }
            val positions = FloatArray(count) { idx -> evaluator.gradStopOffset[s + idx] }
            ShaderBrush(
                android.graphics.RadialGradient(
                    fx,
                    fy,
                    0f,
                    x0,
                    y0,
                    radius,
                    colors,
                    positions,
                    android.graphics.Shader.TileMode.CLAMP,
                ),
            )
        } else {
            Brush.radialGradient(
                colorStops = stops,
                center = Offset(x0, y0),
                radius = radius,
                tileMode = TileMode.Clamp,
            )
        }
    }
}

private fun buildStrokeStyle(evaluator: LottieEvaluator, i: Int): Stroke {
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
    val ds = evaluator.cmdDashStart[i]
    val de = evaluator.cmdDashEnd[i]
    val pathEffect = if (de - ds >= 2) {
        PathEffect.dashPathEffect(evaluator.dashFloats.copyOfRange(ds, de), evaluator.cmdDashOffset[i])
    } else {
        null
    }
    return Stroke(
        width = evaluator.cmdStrokeWidth[i],
        miter = evaluator.cmdMiter[i],
        cap = cap,
        join = join,
        pathEffect = pathEffect,
    )
}

internal fun DrawScope.drawEvaluatedLottie(
    evaluator: LottieEvaluator,
    header: LottiePlayback.Header,
    fit: Int,
    scratchPath: Path,
    scratchMatrix: Matrix,
    fit6: FloatArray,
    matteLayerPaint: Paint = Paint(),
    matteInPaint: Paint = Paint().apply { blendMode = BlendMode.DstIn },
    matteOutPaint: Paint = Paint().apply { blendMode = BlendMode.DstOut },
) {
    if (evaluator.cmdCount == 0 || size.width <= 0f || size.height <= 0f) return
    LottieGeometry.computeFit(header.width, header.height, size.width, size.height, fit, fit6)
    val mv = scratchMatrix.values
    mv[0] = fit6[0]; mv[1] = fit6[1]; mv[2] = 0f; mv[3] = 0f
    mv[4] = fit6[2]; mv[5] = fit6[3]; mv[6] = 0f; mv[7] = 0f
    mv[8] = 0f;      mv[9] = 0f;      mv[10] = 1f; mv[11] = 0f
    mv[12] = fit6[4]; mv[13] = fit6[5]; mv[14] = 0f; mv[15] = 1f

    val compBounds = Rect(0f, 0f, header.width, header.height)

    clipRect {
        withTransform({ transform(scratchMatrix) }) {
            val pb = evaluator.pathCmds
            var openMatteLayers = 0

            for (i in 0 until evaluator.cmdCount) {
                val kind = evaluator.cmdKind[i]
                if (kind == LottieEvaluator.CMD_BEGIN_MATTE) {
                    drawContext.canvas.saveLayer(compBounds, matteLayerPaint)
                    openMatteLayers++
                    continue
                }
                if (kind == LottieEvaluator.CMD_BEGIN_MATTE_MASK) {
                    drawContext.canvas.saveLayer(
                        compBounds,
                        if (evaluator.cmdMatteInverted[i]) matteOutPaint else matteInPaint,
                    )
                    openMatteLayers++
                    continue
                }
                if (kind == LottieEvaluator.CMD_END_MATTE) {
                    if (openMatteLayers >= 2) {
                        drawContext.canvas.restore()
                        drawContext.canvas.restore()
                        openMatteLayers -= 2
                    }
                    continue
                }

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

                when (kind) {
                    LottieEvaluator.CMD_FILL -> {
                        drawPath(path = scratchPath, color = Color(evaluator.cmdArgb[i]), style = Fill)
                    }
                    LottieEvaluator.CMD_STROKE -> {
                        drawPath(
                            path = scratchPath,
                            color = Color(evaluator.cmdArgb[i]),
                            style = buildStrokeStyle(evaluator, i),
                        )
                    }
                    LottieEvaluator.CMD_GRAD_FILL -> {
                        val sc = evaluator.cmdStopEnd[i] - evaluator.cmdStopStart[i]
                        if (sc == 1) {
                            drawPath(
                                path = scratchPath,
                                color = Color(evaluator.gradStopArgb[evaluator.cmdStopStart[i]]),
                                style = Fill,
                            )
                        } else if (sc >= 2) {
                            val brush = buildComposeGradientBrush(evaluator, i)
                            if (brush != null) {
                                drawPath(path = scratchPath, brush = brush, style = Fill)
                            }
                        }
                    }
                    LottieEvaluator.CMD_GRAD_STROKE -> {
                        val sc = evaluator.cmdStopEnd[i] - evaluator.cmdStopStart[i]
                        if (sc == 1) {
                            drawPath(
                                path = scratchPath,
                                color = Color(evaluator.gradStopArgb[evaluator.cmdStopStart[i]]),
                                style = buildStrokeStyle(evaluator, i),
                            )
                        } else if (sc >= 2) {
                            val brush = buildComposeGradientBrush(evaluator, i)
                            if (brush != null) {
                                drawPath(
                                    path = scratchPath,
                                    brush = brush,
                                    style = buildStrokeStyle(evaluator, i),
                                )
                            }
                        }
                    }
                }
            }

            while (openMatteLayers > 0) {
                drawContext.canvas.restore()
                openMatteLayers--
            }
        }
    }
}
