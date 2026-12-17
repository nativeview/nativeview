package io.github.nativeview.modules.progress.compose

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.nativeview.compose.NvBox
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvComposeSecondTicker
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.Key64
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.progress.ProgressCanvasPainter
import io.github.nativeview.modules.progress.ProgressModel
import io.github.nativeview.modules.progress.generated.NvProgressTables

/** Compose-immutable snapshot of an `nv.progress` node captured during `NvSceneCapture`. */
@Immutable
data class NvProgressSnapshot(
    val value: Float,
    val total: Float,
    val indeterminate: Boolean,
    val countsDown: Boolean,
    val timerStartS: Long,
    val timerEndS: Long,
    val hasTint: Boolean,
    val tintRgba: Int,
    val inheritedColorRgba: Int,
    val hasVisualChildren: Boolean = false,
) : NvComponentSnapshot {
    val isTimeVarying: Boolean
        get() = ProgressModel.isTimeVarying(indeterminate, timerStartS, timerEndS)
}

private fun Modifier.applyNvVisualBox(box: NvBox): Modifier {
    val fill = (box.background ushr 24) != 0
    val stroke = box.borderWidth > 0f && (box.borderColor ushr 24) != 0
    if (!fill && !stroke && box.radius <= 0f) return this
    val shape: Shape = if (box.radius > 0f) RoundedCornerShape(box.radius.dp) else RectangleShape
    var m = this
    if (fill) m = m.background(Color(Rgba.toArgb(box.background)), shape)
    if (stroke) m = m.border(box.borderWidth.dp, Color(Rgba.toArgb(box.borderColor)), shape)
    if (box.radius > 0f) m = m.clip(shape)
    return m
}

private fun Modifier.applyNvBorderAndRadius(box: NvBox): Modifier {
    val stroke = box.borderWidth > 0f && (box.borderColor ushr 24) != 0
    if (!stroke && box.radius <= 0f) return this
    val shape: Shape = if (box.radius > 0f) RoundedCornerShape(box.radius.dp) else RectangleShape
    var m = this
    if (stroke) m = m.border(box.borderWidth.dp, Color(Rgba.toArgb(box.borderColor)), shape)
    if (box.radius > 0f) m = m.clip(shape)
    return m
}

/**
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.progress`: mounts Material3
 * [LinearProgressIndicator] (determinate, `countsDown`, indeterminate, and live 1 Hz
 * timer-interval), honors `tint` / inherited `nv.typography` color and `nv.visual.background`
 * track overrides, and defers cleanly to an unstyled Taffy-exact [Box] when visual children exist.
 */
@Stable
class NvProgressComposeComponent internal constructor(
    private val nowEpochMillis: () -> Long,
    private val liveClock: Boolean,
) : NvComposeNativeViewComponent {
    /** Creates a component reading the system wall clock with a 1 Hz live update driver. */
    constructor() : this({ System.currentTimeMillis() }, liveClock = true)

    /** Creates a component using an injectable epoch-seconds clock for deterministic rendering. */
    constructor(nowEpochSeconds: () -> Long) : this({ nowEpochSeconds() * 1000L }, liveClock = false)

    override val tableKey: Key64 = NvProgressTables.Progress.KEY

    override val sizedLike = io.github.nativeview.modules.progress.NvProgressAndroidComponent()

    override val watchesTypography: Boolean = true

    override val watchesChildren: Boolean = true

    override val ownsBoxAndClick: Boolean = true

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot? {
        val model = ProgressModel.decode(scene, table, nodeIndex) ?: return null
        val inheritedColor = SceneSemantics.resolveInheritedColor(
            scene,
            scene.findTable(NvTables.Typography.KEY),
            nodeIndex,
        )
        val hasVisual = ProgressCanvasPainter.hasVisualChildren(
            scene,
            nodeIndex,
            scene.findTable(NvTables.Layout.KEY),
        )
        return NvProgressSnapshot(
            value = model.value(),
            total = model.total(),
            indeterminate = model.isIndeterminate(),
            countsDown = model.countsDown(),
            timerStartS = model.timerStartS(),
            timerEndS = model.timerEndS(),
            hasTint = model.hasTint(),
            tintRgba = model.tintRgba(),
            inheritedColorRgba = inheritedColor,
            hasVisualChildren = hasVisual,
        )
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
        val snap = snapshot as? NvProgressSnapshot ?: return
        val clickMod = if (visible && !node.pointerEventsNone && node.pressable && !node.semantics.disabled) {
            Modifier.clickable {
                controller.clickFromNative(node.id, node.width * 0.5f, node.height * 0.5f)
            }
        } else {
            Modifier
        }

        if (snap.hasVisualChildren) {
            Box(modifier.applyNvVisualBox(node.box).then(clickMod)) { children() }
            return
        }

        val ticker = remember(nowEpochMillis, liveClock) {
            NvComposeSecondTicker(nowEpochMillis, liveClock)
        }
        val nowS = Math.floorDiv(nowEpochMillis(), 1000L)
        val wantsLiveTick = visible && snap.isTimeVarying && nowS < snap.timerEndS
        ticker.sync(wantsLiveTick)
        val evalNowS = if (wantsLiveTick) {
            ticker.tickState.longValue
            Math.floorDiv(nowEpochMillis(), 1000L)
        } else {
            nowS
        }

        val fgRgba = if (snap.hasTint) snap.tintRgba else snap.inheritedColorRgba
        val fgArgb = Rgba.toArgb(fgRgba)
        val color = Color(fgArgb)
        val trackColor = if ((node.box.background ushr 24) != 0) {
            Color(Rgba.toArgb(node.box.background))
        } else {
            val bgAlpha = maxOf(24, ((fgRgba ushr 24) * 51 + 127) / 255)
            Color((bgAlpha shl 24) or (fgArgb and 0x00FF_FFFF))
        }
        val barH = if (node.height in 0.1f..12f) node.height else 8f

        val clampedFraction: Float? = if (snap.indeterminate) {
            null
        } else {
            val frac = ProgressModel.computeFractionOrNaN(
                snap.value,
                snap.total,
                false,
                snap.countsDown,
                snap.timerStartS,
                snap.timerEndS,
                evalNowS,
            )
            if (frac.isNaN()) 0f else frac.coerceIn(0f, 1f)
        }
        val rangeInfo = if (clampedFraction == null) {
            ProgressBarRangeInfo.Indeterminate
        } else {
            ProgressBarRangeInfo(clampedFraction, 0f..1f)
        }

        Box(
            modifier = modifier
                .applyNvBorderAndRadius(node.box)
                .semantics(mergeDescendants = true) {
                    progressBarRangeInfo = rangeInfo
                }
                .then(clickMod),
            contentAlignment = Alignment.Center,
        ) {
            val barMod = Modifier.fillMaxWidth().height(barH.dp).clearAndSetSemantics {}
            if (clampedFraction == null) {
                LinearProgressIndicator(
                    modifier = barMod,
                    color = color,
                    trackColor = trackColor,
                    strokeCap = StrokeCap.Round,
                )
            } else {
                LinearProgressIndicator(
                    progress = { clampedFraction },
                    modifier = barMod,
                    color = color,
                    trackColor = trackColor,
                    strokeCap = StrokeCap.Round,
                )
            }
        }
    }

    companion object {
        /** Creates a component pinned to [epochSeconds] for deterministic rendering and tests. */
        fun withFixedNow(epochSeconds: Long): NvProgressComposeComponent =
            NvProgressComposeComponent { epochSeconds }
    }
}
