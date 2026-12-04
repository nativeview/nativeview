package io.github.nativeview.modules.datetext.compose

import androidx.compose.runtime.Immutable
import androidx.compose.runtime.RememberObserver
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeComponentPainter
import io.github.nativeview.compose.NvComposePaintComponent
import io.github.nativeview.compose.NvComposePaintLayer
import io.github.nativeview.compose.NvComposeSecondTicker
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
) : NvComponentSnapshot {
    val isTimeVarying: Boolean
        get() = DateTextModel.isTimeVarying(startEpochS, targetEpochS, mode, fallback)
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
        )
    }

    override fun createPainter(): NvComposeComponentPainter = LiveDateTextPainter()

    internal inner class LiveDateTextPainter : NvComposeComponentPainter, RememberObserver {
        private val painter = DateTextCanvasPainter()
        private val ticker = NvComposeSecondTicker(nowEpochMillis, liveClock)
        internal val tickState get() = ticker.tickState
        internal val scheduled get() = ticker.scheduled

        override fun onRemembered() = ticker.onRemembered()
        override fun onForgotten() = ticker.onForgotten()
        override fun onAbandoned() = ticker.onAbandoned()

        override fun draw(scope: DrawScope, snapshot: NvComponentSnapshot) {
            val dt = snapshot as? NvDateTextSnapshot ?: return
            ticker.sync(dt.isTimeVarying)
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
    }

    companion object {
        /** Creates a component pinned to [epochSeconds] for deterministic rendering and tests. */
        fun withFixedNow(epochSeconds: Long): NvDateTextComposeComponent =
            NvDateTextComposeComponent { epochSeconds }
    }
}
