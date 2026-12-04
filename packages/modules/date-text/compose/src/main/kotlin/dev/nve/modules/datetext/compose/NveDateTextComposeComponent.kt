package dev.nve.modules.datetext.compose

import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.RememberObserver
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import dev.nve.compose.NveComponentSnapshot
import dev.nve.compose.NveComposeComponentPainter
import dev.nve.compose.NveComposePaintComponent
import dev.nve.compose.NveComposePaintLayer
import dev.nve.compose.NveResourceLookup
import dev.nve.host.Key64
import dev.nve.host.SceneReader
import dev.nve.host.SceneSemantics
import dev.nve.host.TableReader
import dev.nve.host.generated.NveTables
import dev.nve.modules.datetext.DateTextCanvasPainter
import dev.nve.modules.datetext.DateTextModel
import dev.nve.modules.datetext.generated.NveDateTextTables

/** Compose-immutable snapshot of an `nve.date_text` node captured during `NveSceneCapture`. */
@Immutable
data class NveDateTextSnapshot(
    val startEpochS: Long,
    val targetEpochS: Long,
    val mode: DateTextModel.Mode,
    val fallback: String,
    val colorRgba: Int,
    val fontSizeDp: Float,
    val fontWeight: Int,
    val italic: Boolean,
    val textAlign: Int,
    val letterSpacingDp: Float = 0f,
) : NveComponentSnapshot {
    val isTimeVarying: Boolean
        get() = DateTextModel.isTimeVarying(startEpochS, targetEpochS, mode, fallback)
}

/** Pluggable Jetpack Compose [NveComposePaintComponent] for `nve.date_text`. */
class NveDateTextComposeComponent internal constructor(
    private val nowEpochMillis: () -> Long,
    private val liveClock: Boolean,
) : NveComposePaintComponent {
    /** Creates a component reading the system wall clock with a 1 Hz live repaint driver. */
    constructor() : this({ System.currentTimeMillis() }, liveClock = true)

    /** Creates a component using an injectable epoch-seconds clock for deterministic rendering. */
    constructor(nowEpochSeconds: () -> Long) : this({ nowEpochSeconds() * 1000L }, liveClock = false)

    override val tableKey: Key64 = NveDateTextTables.DateText.KEY

    override val paintLayer: NveComposePaintLayer = NveComposePaintLayer.BEFORE_BORDERS

    override val watchesTypography: Boolean = true

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NveResourceLookup,
        prev: NveComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NveComponentSnapshot? {
        val model = DateTextModel.decode(scene, table, nodeIndex) ?: return null
        val style = SceneSemantics.TextStyle().resolve(scene, scene.findTable(NveTables.Typography.KEY), nodeIndex)
        return NveDateTextSnapshot(
            startEpochS = model.startEpochS(),
            targetEpochS = model.targetEpochS(),
            mode = model.mode(),
            fallback = model.fallback(),
            colorRgba = style.color,
            fontSizeDp = if (style.hasFontSize) style.fontSize else 0f,
            fontWeight = style.fontWeight,
            italic = style.italic,
            textAlign = style.align,
            letterSpacingDp = style.letterSpacing,
        )
    }

    override fun createPainter(): NveComposeComponentPainter = LiveDateTextPainter()

    internal inner class LiveDateTextPainter : NveComposeComponentPainter, RememberObserver {
        private val painter = DateTextCanvasPainter()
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

        override fun draw(scope: DrawScope, snapshot: NveComponentSnapshot) {
            val dt = snapshot as? NveDateTextSnapshot ?: return
            if (liveClock && dt.isTimeVarying) {
                tickState.longValue // subscribe draw phase to 1 Hz invalidation
                wantsTick = true
                if (remembered) scheduleNext()
            } else {
                wantsTick = false
                cancelTick()
            }
            val nowS = Math.floorDiv(nowEpochMillis(), 1000L)
            scope.drawIntoCanvas { canvas ->
                painter.draw(
                    canvas.nativeCanvas,
                    scope.size.width,
                    scope.size.height,
                    scope.density,
                    dt.startEpochS,
                    dt.targetEpochS,
                    dt.mode,
                    dt.fallback,
                    nowS,
                    dt.colorRgba,
                    dt.fontSizeDp,
                    dt.fontWeight,
                    dt.italic,
                    dt.textAlign,
                    dt.letterSpacingDp,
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
        fun withFixedNow(epochSeconds: Long): NveDateTextComposeComponent =
            NveDateTextComposeComponent { epochSeconds }
    }
}
