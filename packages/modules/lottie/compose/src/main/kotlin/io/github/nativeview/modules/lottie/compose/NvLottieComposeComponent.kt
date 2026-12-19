package io.github.nativeview.modules.lottie.compose

import android.provider.Settings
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Matrix
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Fill
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.platform.LocalContext
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.modules.lottie.LottieEvaluator
import io.github.nativeview.modules.lottie.LottieGeometry
import io.github.nativeview.modules.lottie.LottiePlayback
import io.github.nativeview.modules.lottie.LottieProps
import io.github.nativeview.modules.lottie.generated.NvLottieTables

@Immutable
data class NvLottieSnapshot(
    val nodeId: Int,
    val props: LottieProps,
    val words: IntArray?,
) : NvComponentSnapshot {
    override val resourceId: Int get() = props.assetId

    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is NvLottieSnapshot) return false
        return nodeId == other.nodeId && props == other.props && words.contentEquals(other.words)
    }

    override fun hashCode(): Int {
        var r = nodeId
        r = 31 * r + props.hashCode()
        r = 31 * r + (words?.contentHashCode() ?: 0)
        return r
    }
}

/**
 * Jetpack Compose `nv.lottie` component reusing the shared JVM [LottieEvaluator] onto a
 * Compose [Canvas] driven by [withFrameNanos] **only while playing** (0 Hz at rest).
 */
class NvLottieComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 get() = NvLottieTables.Lottie.KEY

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
        val props = LottieProps.decode(table, row)
        val prevSnap = prev as? NvLottieSnapshot
        val words = if (props.assetId == 0) {
            null
        } else if (prevSnap != null && prevSnap.props.assetId == props.assetId && prevSnap.words != null && reusable(props.assetId)) {
            prevSnap.words
        } else {
            val res = resources.resource(props.assetId)
            if (res != null && res.kind == NvLottieTables.Lottie.ASSET_RESOURCE_KIND) {
                LottiePlayback.decodeWords(res.bytes)
            } else {
                null
            }
        }
        return NvLottieSnapshot(scene.nodeId(nodeIndex), props, words)
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        controller: NvSurfaceController,
        visible: Boolean,
        children: @Composable () -> Unit,
    ) {
        val snap = snapshot as? NvLottieSnapshot
        if (snap == null || snap.words == null) {
            Box(modifier = modifier) { children() }
            return
        }
        val props = snap.props
        val words = snap.words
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

        val playback = remember(snap.nodeId) { LottiePlayback() }
        val evaluator = remember(snap.nodeId) { LottieEvaluator() }
        val scratchPath = remember { Path() }
        val fit6 = remember { FloatArray(6) }
        var frameTick by remember { mutableLongStateOf(0L) }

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
                        controller.sendTableEvent(
                            tableKey = NvLottieTables.Lottie.KEY,
                            eventId = NvLottieTables.Lottie.Event.COMPLETE,
                            nodeId = node.id,
                        )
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
                if (evaluator.cmdCount == 0 || size.width <= 0f || size.height <= 0f) return@Canvas
                LottieGeometry.computeFit(header.width, header.height, size.width, size.height, props.fit, fit6)
                val mat = Matrix(
                    floatArrayOf(
                        fit6[0], fit6[1], 0f, 0f,
                        fit6[2], fit6[3], 0f, 0f,
                        0f, 0f, 1f, 0f,
                        fit6[4], fit6[5], 0f, 1f,
                    ),
                )
                clipRect {
                    withTransform({ transform(mat) }) {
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
        }
    }
}
