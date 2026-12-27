package io.github.nativeview.modules.datetext.compose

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
import io.github.nativeview.modules.datetext.DateTextCanvasPainter
import io.github.nativeview.modules.datetext.DateTextModel
import io.github.nativeview.modules.datetext.generated.NvDateTextTables

/** Compose-immutable snapshot of an `nv.date_text` node captured during `NvSceneCapture`. */
@Immutable
data class NvDateTextSnapshot(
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
    val relativeStyle: DateTextModel.RelativeStyle = DateTextModel.RelativeStyle.COMPACT,
    val timeZone: String = "",
    val locale: String = "",
) : NvComponentSnapshot {
    fun isTimeVaryingAt(nowMs: Long): Boolean =
        DateTextModel.nextChangeDelayMs(startEpochS, targetEpochS, mode, relativeStyle, timeZone, fallback, nowMs) >= 0L

    val isTimeVarying: Boolean
        get() = isTimeVaryingAt(System.currentTimeMillis())
}

/** Pluggable Jetpack Compose [NvComposePaintComponent] for `nv.date_text`. */
class NvDateTextComposeComponent internal constructor(
    private val nowEpochMillis: () -> Long,
    private val liveClock: Boolean,
) : NvComposePaintComponent {
    /** Creates a component reading the system wall clock with a 1 Hz live repaint driver. */
    constructor() : this({ System.currentTimeMillis() }, liveClock = true)

    /** Creates a component using an injectable epoch-seconds clock for deterministic rendering. */
    constructor(nowEpochSeconds: () -> Long) : this({ nowEpochSeconds() * 1000L }, liveClock = false)

    override val tableKey: Key64 = NvDateTextTables.DateText.KEY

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
        val model = DateTextModel.decode(scene, table, nodeIndex) ?: return null
        val style = SceneSemantics.TextStyle().resolve(scene, scene.findTable(NvTables.Typography.KEY), nodeIndex)
        return NvDateTextSnapshot(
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
            relativeStyle = model.relativeStyle(),
            timeZone = model.timeZone(),
            locale = model.locale(),
        )
    }

    override fun createPainter(): NvComposeComponentPainter = LiveDateTextPainter()

    internal inner class LiveDateTextPainter : NvComposeComponentPainter, RememberObserver {
        private val painter = DateTextCanvasPainter()
        internal val tickState = mutableLongStateOf(0L)
        internal var scheduled = false
            private set
        private var remembered = false
        private var handler: Handler? = null
        private var pendingDelayMs = -1L
        private val tickRunnable = Runnable { onTick() }

        override fun onRemembered() {
            remembered = true
            if (pendingDelayMs >= 0L) scheduleDelay(pendingDelayMs)
        }

        override fun onForgotten() = stop()
        override fun onAbandoned() = stop()

        private fun stop() {
            remembered = false
            pendingDelayMs = -1L
            cancelTick()
        }

        private fun cancelTick() {
            if (scheduled) {
                handler?.removeCallbacks(tickRunnable)
                scheduled = false
            }
        }

        private fun scheduleDelay(delayMs: Long) {
            if (!remembered || !liveClock || delayMs < 0L) {
                cancelTick()
                return
            }
            val h = handler ?: Looper.getMainLooper()?.let { Handler(it) }?.also { handler = it } ?: return
            cancelTick()
            scheduled = true
            h.postDelayed(tickRunnable, delayMs.coerceIn(16L, 86_400_000L))
        }

        private fun onTick() {
            scheduled = false
            if (!remembered || !liveClock) return
            // Incrementing tickState triggers draw(), which paints the new state and arms the next adaptive deadline.
            tickState.longValue = tickState.longValue + 1L
        }

        override fun draw(scope: DrawScope, snapshot: NvComponentSnapshot) {
            val dt = snapshot as? NvDateTextSnapshot ?: return
            val nowMs = nowEpochMillis()
            val delayMs = if (liveClock) {
                DateTextModel.nextChangeDelayMs(
                    dt.startEpochS, dt.targetEpochS, dt.mode, dt.relativeStyle, dt.timeZone, dt.fallback, nowMs,
                )
            } else {
                -1L
            }
            if (delayMs >= 0L) {
                tickState.longValue // subscribe draw phase to adaptive deadline wakeup
                pendingDelayMs = delayMs
                scheduleDelay(delayMs)
            } else {
                pendingDelayMs = -1L
                cancelTick()
            }
            val nowS = Math.floorDiv(nowMs, 1000L)
            scope.drawIntoCanvas { canvas ->
                painter.draw(
                    canvas.nativeCanvas,
                    scope.size.width,
                    scope.size.height,
                    scope.density,
                    dt.startEpochS,
                    dt.targetEpochS,
                    dt.mode,
                    dt.relativeStyle,
                    dt.timeZone,
                    dt.locale,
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
    }

    companion object {
        /** Creates a component pinned to [epochSeconds] for deterministic rendering and tests. */
        fun withFixedNow(epochSeconds: Long): NvDateTextComposeComponent =
            NvDateTextComposeComponent { epochSeconds }
    }
}
