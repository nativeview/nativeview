package io.github.nativeview.modules.progress.compose

import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.RememberObserver
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeComponentPainter
import io.github.nativeview.compose.NvComposePaintComponent
import io.github.nativeview.compose.NvComposePaintLayer
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.host.Key64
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
) : NvComponentSnapshot {
    val isTimeVarying: Boolean
        get() = ProgressModel.isTimeVarying(indeterminate, timerStartS, timerEndS)
}

/** Pluggable Jetpack Compose [NvComposePaintComponent] for `nv.progress`. */
class NvProgressComposeComponent internal constructor(
    private val nowEpochMillis: () -> Long,
    private val liveClock: Boolean,
) : NvComposePaintComponent {
    /** Creates a component reading the system wall clock with a 1 Hz live repaint driver. */
    constructor() : this({ System.currentTimeMillis() }, liveClock = true)

    /** Creates a component using an injectable epoch-seconds clock for deterministic rendering. */
    constructor(nowEpochSeconds: () -> Long) : this({ nowEpochSeconds() * 1000L }, liveClock = false)

    override val tableKey: Key64 = NvProgressTables.Progress.KEY

    override val paintLayer: NvComposePaintLayer = NvComposePaintLayer.BEFORE_BORDERS

    override val watchesTypography: Boolean = true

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
        )
    }

    override fun createPainter(): NvComposeComponentPainter = LiveProgressPainter()

    internal inner class LiveProgressPainter : NvComposeComponentPainter, RememberObserver {
        private val painter = ProgressCanvasPainter()
        internal val tickState = mutableLongStateOf(0L)
        private var remembered = false
        private var wantsTick = false
        internal var scheduled = false
            private set
        private var handler: Handler? = null
        private val tickRunnable = Runnable { onTick() }

        override fun onRemembered() {
            remembered = true
            if (wantsTick) scheduleNext()
        }

        override fun onForgotten() {
            remembered = false
            wantsTick = false
            cancelTick()
        }

        override fun onAbandoned() {
            remembered = false
            wantsTick = false
            cancelTick()
        }

        override fun draw(scope: DrawScope, snapshot: NvComponentSnapshot) {
            val progress = snapshot as? NvProgressSnapshot ?: return
            if (liveClock && progress.isTimeVarying) {
                tickState.longValue // subscribe draw phase to 1 Hz invalidation
                wantsTick = true
                if (remembered) scheduleNext()
            } else {
                wantsTick = false
                cancelTick()
            }
            val frac = ProgressModel.computeFractionOrNaN(
                progress.value,
                progress.total,
                progress.indeterminate,
                progress.countsDown,
                progress.timerStartS,
                progress.timerEndS,
                Math.floorDiv(nowEpochMillis(), 1000L),
            )
            scope.drawIntoCanvas { canvas ->
                painter.draw(
                    canvas.nativeCanvas,
                    scope.size.width,
                    scope.size.height,
                    scope.density,
                    frac,
                    progress.hasTint,
                    progress.tintRgba,
                    progress.inheritedColorRgba,
                )
            }
        }

        private fun scheduleNext() {
            if (scheduled || !remembered || !wantsTick || !liveClock) return
            val h = handler ?: Looper.getMainLooper()?.let { Handler(it) }?.also { handler = it } ?: return
            val nowMs = nowEpochMillis()
            var delayMs = 1000L - Math.floorMod(nowMs, 1000L)
            if (delayMs <= 0L || delayMs > 1000L) delayMs = 1000L
            scheduled = true
            h.postDelayed(tickRunnable, delayMs)
        }

        private fun onTick() {
            scheduled = false
            if (!remembered || !wantsTick || !liveClock) return
            tickState.longValue = tickState.longValue + 1L
            scheduleNext()
        }

        private fun cancelTick() {
            if (scheduled) {
                handler?.removeCallbacks(tickRunnable)
                scheduled = false
            }
        }
    }

    companion object {
        /** Creates a component pinned to [epochSeconds] for deterministic rendering and tests. */
        fun withFixedNow(epochSeconds: Long): NvProgressComposeComponent =
            NvProgressComposeComponent { epochSeconds }
    }
}
