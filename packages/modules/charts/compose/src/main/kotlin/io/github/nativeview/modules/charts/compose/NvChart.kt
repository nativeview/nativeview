package io.github.nativeview.modules.charts.compose

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import io.github.nativeview.modules.charts.ChartLayout
import io.github.nativeview.modules.charts.ChartModel
import io.github.nativeview.modules.charts.ChartPainter
import kotlin.math.hypot

/** Shared Compose draw helper used by both standalone [NvChart] and [NvChartsComposeComponent]. */
internal fun drawNvChart(scope: DrawScope, painter: ChartPainter, model: ChartModel) {
    scope.drawIntoCanvas { canvas ->
        painter.draw(
            canvas.nativeCanvas,
            model,
            scope.size.width,
            scope.size.height,
            scope.density,
        )
    }
}

/** Resolves a tap at `(x, y)` inside `(width, height)` for selectable chart kinds. */
internal fun resolveNvChartTap(
    model: ChartModel,
    width: Float,
    height: Float,
    x: Float,
    y: Float,
    density: Float,
): ChartModel.Selection? {
    val kind = model.spec.kind
    if (kind != ChartModel.Kind.TREEMAP && kind != ChartModel.Kind.HEATMAP) return null
    if (width <= 0f || height <= 0f) return null
    return ChartLayout.hitTestChart(model.spec, width, height, x, y, density)
}

internal fun resolvedChartDescription(model: ChartModel): String =
    when {
        model.ariaLabel.isNotEmpty() -> model.ariaLabel
        model.title.isNotEmpty() -> model.title
        else -> "${model.spec.kind.name} chart"
    }

/**
 * Standalone Jetpack Compose chart composable backed by the shared [ChartPainter].
 * Requires zero `NvSceneState` or `NvComposePaintComponent`.
 */
@Composable
fun NvChart(
    model: ChartModel,
    modifier: Modifier = Modifier,
    onSelect: ((ChartModel.Selection) -> Unit)? = null,
) {
    val painter = remember { ChartPainter() }
    val desc = remember(model) { resolvedChartDescription(model) }
    val tapModifier = if (onSelect != null && (model.spec.kind == ChartModel.Kind.TREEMAP || model.spec.kind == ChartModel.Kind.HEATMAP)) {
        Modifier.pointerInput(model, onSelect) {
            awaitPointerEventScope {
                while (true) {
                    val downEvent = awaitPointerEvent()
                    if (downEvent.type != PointerEventType.Press) continue
                    val downChange = downEvent.changes.firstOrNull { it.pressed } ?: continue
                    val downPos = downChange.position
                    val slop = viewConfiguration.touchSlop
                    var cancelled = false
                    while (true) {
                        val next = awaitPointerEvent()
                        val change = next.changes.firstOrNull { it.id == downChange.id } ?: break
                        if (hypot(change.position.x - downPos.x, change.position.y - downPos.y) > slop) {
                            cancelled = true
                        }
                        if (!change.pressed) {
                            if (!cancelled && next.type == PointerEventType.Release) {
                                val hit = resolveNvChartTap(
                                    model,
                                    size.width.toFloat(),
                                    size.height.toFloat(),
                                    change.position.x,
                                    change.position.y,
                                    density,
                                )
                                if (hit != null) {
                                    change.consume()
                                    onSelect(hit)
                                }
                            }
                            break
                        }
                    }
                }
            }
        }
    } else {
        Modifier
    }

    Layout(
        modifier = modifier
            .semantics { contentDescription = desc }
            .then(tapModifier)
            .drawBehind { drawNvChart(this, painter, model) },
    ) { _, constraints ->
        val w = if (constraints.hasFixedWidth) constraints.maxWidth else constraints.minWidth
        val h = if (constraints.hasFixedHeight) constraints.maxHeight else constraints.minHeight
        layout(w.coerceAtLeast(0), h.coerceAtLeast(0)) {}
    }
}

/** Standalone Jetpack Compose chart composable taking a decoded [ChartModel.Spec]. */
@Composable
fun NvChart(
    spec: ChartModel.Spec,
    modifier: Modifier = Modifier,
    palette: ChartModel.Palette = ChartModel.Palette.DEFAULT_DARK,
    title: String = "",
    ariaLabel: String = "",
    selected: ChartModel.Selection? = null,
    onSelect: ((ChartModel.Selection) -> Unit)? = null,
) {
    val model = remember(spec, palette, title, ariaLabel, selected) {
        ChartModel(spec, palette, title, ariaLabel, selected)
    }
    NvChart(model = model, modifier = modifier, onSelect = onSelect)
}

/** Standalone Jetpack Compose chart composable decoding flat binary `ChartSpec` bytes. */
@Composable
fun NvChart(
    specBytes: ByteArray,
    modifier: Modifier = Modifier,
    palette: ChartModel.Palette = ChartModel.Palette.DEFAULT_DARK,
    title: String = "",
    ariaLabel: String = "",
    selected: ChartModel.Selection? = null,
    onSelect: ((ChartModel.Selection) -> Unit)? = null,
) {
    val decoded = remember(specBytes) {
        if (specBytes.isEmpty()) null else ChartModel.Spec.decode(specBytes)
    }
    if (decoded != null) {
        NvChart(
            spec = decoded,
            modifier = modifier,
            palette = palette,
            title = title,
            ariaLabel = ariaLabel,
            selected = selected,
            onSelect = onSelect,
        )
    } else {
        Layout(modifier = modifier) { _, constraints ->
            val w = if (constraints.hasFixedWidth) constraints.maxWidth else constraints.minWidth
            val h = if (constraints.hasFixedHeight) constraints.maxHeight else constraints.minHeight
            layout(w.coerceAtLeast(0), h.coerceAtLeast(0)) {}
        }
    }
}
