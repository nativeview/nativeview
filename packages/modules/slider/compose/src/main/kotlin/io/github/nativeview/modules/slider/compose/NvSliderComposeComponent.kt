package io.github.nativeview.modules.slider.compose

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import io.github.nativeview.compose.NvBox
import io.github.nativeview.compose.nvControlBox
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.Key64
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.slider.SliderModel
import io.github.nativeview.modules.slider.generated.NvSliderPolicy
import io.github.nativeview.modules.slider.generated.NvSliderTables
import kotlin.math.abs
import kotlin.math.roundToInt

/** Compose-immutable snapshot of an `nv.slider` node captured during `NvSceneCapture`. */
@Immutable
data class NvSliderSnapshot(
    val value: Float,
    val min: Float = 0f,
    val max: Float = 100f,
    val step: Float = 0f,
    val disabled: Boolean = false,
    val vertical: Boolean = false,
    val label: String = "",
    val hasTint: Boolean = false,
    val tintRgba: Int = 0,
    val style: Int = NvSliderTables.Values.SliderStyle.DEFAULT,
    val hasNeutralValue: Boolean = false,
    val neutralValue: Float = 0f,
    val tickCount: Int = 0,
    val snapToTicks: Boolean = false,
    val hasExplicitOpacity: Boolean = false,
    val hasVisualChildren: Boolean = false,
    val colorScheme: Int = NvTables.Values.ColorSchemeHint.AUTO,
) : NvComponentSnapshot {
    val isFluid: Boolean get() = style == NvSliderTables.Values.SliderStyle.FLUID
}

private class SliderDragState(var lastEmitted: Float) {
    var hasPendingDrag: Boolean = false
}

/** Most stop ticks a track still shows; more steps keep snapping without the dots. */
private const val MAX_VISIBLE_TICKS = 10

private fun computeComposeSteps(
    lo: Float,
    hi: Float,
    step: Float,
    tickCount: Int,
    snapToTicks: Boolean,
): Int {
    if (snapToTicks && tickCount >= 2) {
        val capped = minOf(tickCount, NvSliderPolicy.SLIDER_MAX_RENDERED_TICKS)
        return (capped - 2).coerceAtLeast(0)
    }
    if (!step.isFinite() || step <= 0f || hi <= lo) return 0
    val span = hi.toDouble() - lo.toDouble()
    val rawDivs = span / step.toDouble()
    if (!rawDivs.isFinite() || rawDivs < 2.0 || rawDivs > 1000.0) return 0
    val rounded = rawDivs.roundToInt()
    if (abs(rawDivs - rounded.toDouble()) > 1e-4) return 0
    return (rounded - 1).coerceAtLeast(0)
}

/**
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.slider`: mounts a real
 * Material3 [Slider] (horizontal LTR/RTL or vertical forced-LTR), honors single-source
 * `NvSliderPolicy`, `tint`, `pointerEventsNone`, `step` quantization, and `nv.visual` overrides,
 * dispatches `SliderEvent.CHANGE` / `SliderEvent.COMMIT` via [NvSurfaceController.sendTableEvent],
 * and defers to an unstyled Taffy-exact [Box] when visual children exist.
 */
@Stable
class NvSliderComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvSliderTables.Slider.KEY

    override val sizedLike = io.github.nativeview.modules.slider.NvSliderAndroidComponent()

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
        val model = SliderModel.decode(scene, table, nodeIndex) ?: return null
        val hasVisual = SceneSemantics.hasVisualChildren(
            scene,
            nodeIndex,
            scene.findTable(NvTables.Layout.KEY),
        )
        val tables = SceneSemantics.Tables()
        tables.bind(scene)
        val colorScheme = SceneSemantics.effectiveColorScheme(scene, tables, nodeIndex)
        var hasExplicitOpacity = false
        val visual = tables.visual
        if (visual != null) {
            val vr = scene.rowOf(visual, nodeIndex)
            if (vr >= 0) {
                val rawOp = SceneSemantics.finite(visual.f32(vr, NvTables.Visual.OPACITY), 1f)
                hasExplicitOpacity = rawOp.coerceIn(0f, 1f) < 1f
            }
        }
        return NvSliderSnapshot(
            value = model.value(),
            min = model.min(),
            max = model.max(),
            step = model.step(),
            disabled = model.disabled(),
            vertical = model.vertical(),
            label = model.label(),
            hasTint = model.hasTint(),
            tintRgba = model.tintRgba(),
            style = model.style(),
            hasNeutralValue = model.hasNeutralValue(),
            neutralValue = model.neutralValue(),
            tickCount = model.tickCount(),
            snapToTicks = model.snapToTicks(),
            hasExplicitOpacity = hasExplicitOpacity,
            hasVisualChildren = hasVisual,
            colorScheme = colorScheme,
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
        val snap = snapshot as? NvSliderSnapshot ?: return
        val effectiveDisabled = snap.disabled || node.semantics.disabled
        val enabled = visible && !effectiveDisabled
        val interactive = enabled && !node.pointerEventsNone
        val lo = SliderModel.normalizeMin(snap.min, snap.max)
        val hi = SliderModel.normalizeMax(snap.min, snap.max)
        val hasRange = hi > lo
        val range = if (hasRange) lo..hi else 0f..1f
        val quantized = if (hasRange) {
            SliderModel.quantizeTicks(snap.value, lo, hi, snap.step, snap.tickCount, snap.snapToTicks)
        } else {
            0f
        }
        val steps = if (hasRange) {
            computeComposeSteps(lo, hi, snap.step, snap.tickCount, snap.snapToTicks)
        } else {
            0
        }
        val tickColor = if (steps in 1..MAX_VISIBLE_TICKS) Color.Unspecified else Color.Transparent
        val alphaMod = if (!snap.hasExplicitOpacity && effectiveDisabled) {
            modifier.alpha(SliderModel.DISABLED_OPACITY)
        } else {
            modifier
        }

        if (snap.hasVisualChildren) {
            val boxMod = alphaMod
                .nvControlBox(node.box)
                .semantics(mergeDescendants = true) {
                    progressBarRangeInfo = ProgressBarRangeInfo(quantized, range, steps)
                    if (effectiveDisabled) disabled()
                    if (node.semantics.label.isEmpty() && snap.label.isNotEmpty()) {
                        contentDescription = snap.label
                    }
                }
            Box(boxMod) { children() }
            return
        }

        val dragState = remember(node.id) { SliderDragState(quantized) }
        if (!dragState.hasPendingDrag) {
            dragState.lastEmitted = quantized
        }

        val isDark = when (snap.colorScheme) {
            NvTables.Values.ColorSchemeHint.DARK -> true
            NvTables.Values.ColorSchemeHint.LIGHT -> false
            else -> isSystemInDarkTheme()
        }
        val activeColor = Color(Rgba.toArgb(SliderModel.activeFillRgba(snap.hasTint, snap.tintRgba)))
        val inactiveColor = if ((node.box.background ushr 24) != 0) {
            Color(Rgba.toArgb(node.box.background))
        } else if (snap.isFluid && isDark) {
            Color(0x38FFFFFF)
        } else {
            Color(Rgba.toArgb(NvSliderPolicy.SLIDER_TRACK_RGBA.toInt()))
        }

        val baseContainerMod = alphaMod.nvControlBox(node.box, fill = false)
        val containerMod = (if (snap.isFluid) baseContainerMod else baseContainerMod.clipToBounds())
            .semantics(mergeDescendants = true) {
                progressBarRangeInfo = ProgressBarRangeInfo(quantized, range, steps)
                if (effectiveDisabled || !hasRange) disabled()
                if (node.semantics.label.isEmpty() && snap.label.isNotEmpty()) {
                    contentDescription = snap.label
                }
                if (interactive && hasRange) {
                    setProgress { target ->
                        val q = SliderModel.quantizeTicks(
                            target,
                            lo,
                            hi,
                            snap.step,
                            snap.tickCount,
                            snap.snapToTicks,
                        )
                        dragState.lastEmitted = q
                        dragState.hasPendingDrag = false
                        controller.sendTableEvent(
                            tableKey = NvSliderTables.Slider.KEY,
                            eventId = NvSliderTables.Slider.Event.CHANGE,
                            nodeId = node.id,
                            p0 = q.toRawBits(),
                        )
                        controller.sendTableEvent(
                            tableKey = NvSliderTables.Slider.KEY,
                            eventId = NvSliderTables.Slider.Event.COMMIT,
                            nodeId = node.id,
                            p0 = q.toRawBits(),
                        )
                        true
                    }
                }
            }

        val isRtl = node.layoutDirection == NvRuntimeAbi.LAYOUT_DIR_RTL

        if (snap.isFluid) {
            FluidSliderContent(
                nodeId = node.id,
                snap = snap,
                lo = lo,
                hi = hi,
                hasRange = hasRange,
                quantized = quantized,
                interactive = interactive,
                isRtl = isRtl,
                activeColor = activeColor,
                inactiveColor = inactiveColor,
                isDark = isDark,
                containerMod = containerMod,
                controller = controller,
            )
            return
        }

        // For vertical sliders, place `.layout` BEFORE `.graphicsLayer` and chain `.fillMaxWidth()`
        // after `.graphicsLayer` so the graphicsLayer coordinator owns landscape (height × width)
        // bounds during hitTest across 100% of the vertical span.
        var sliderMod: Modifier = if (snap.vertical) {
            Modifier
                .layout { measurable, constraints ->
                    val swapped = Constraints(
                        minWidth = constraints.minHeight,
                        maxWidth = constraints.maxHeight,
                        minHeight = constraints.minWidth,
                        maxHeight = constraints.maxWidth,
                    )
                    val placeable = measurable.measure(swapped)
                    layout(placeable.height, placeable.width) {
                        placeable.place(
                            x = (placeable.height - placeable.width) / 2,
                            y = (placeable.width - placeable.height) / 2,
                        )
                    }
                }
                .graphicsLayer {
                    rotationZ = -90f
                    transformOrigin = TransformOrigin(0.5f, 0.5f)
                }
                .fillMaxWidth()
        } else {
            Modifier.fillMaxWidth()
        }
        sliderMod = sliderMod.clearAndSetSemantics {}

        val effectiveDir = if (snap.vertical) {
            LayoutDirection.Ltr
        } else if (isRtl) {
            LayoutDirection.Rtl
        } else {
            LayoutDirection.Ltr
        }

        Box(modifier = containerMod, contentAlignment = Alignment.Center) {
            CompositionLocalProvider(LocalLayoutDirection provides effectiveDir) {
                Slider(
                    value = quantized,
                    onValueChange = { raw ->
                        if (interactive && hasRange) {
                            val q = SliderModel.quantizeTicks(
                                raw,
                                lo,
                                hi,
                                snap.step,
                                snap.tickCount,
                                snap.snapToTicks,
                            )
                            dragState.lastEmitted = q
                            dragState.hasPendingDrag = true
                            controller.sendTableEvent(
                                tableKey = NvSliderTables.Slider.KEY,
                                eventId = NvSliderTables.Slider.Event.CHANGE,
                                nodeId = node.id,
                                p0 = q.toRawBits(),
                            )
                        }
                    },
                    onValueChangeFinished = if (interactive && hasRange) {
                        {
                            val q = if (dragState.hasPendingDrag) dragState.lastEmitted else quantized
                            dragState.hasPendingDrag = false
                            controller.sendTableEvent(
                                tableKey = NvSliderTables.Slider.KEY,
                                eventId = NvSliderTables.Slider.Event.COMMIT,
                                nodeId = node.id,
                                p0 = q.toRawBits(),
                            )
                        }
                    } else {
                        null
                    },
                    modifier = sliderMod,
                    enabled = interactive && hasRange,
                    valueRange = range,
                    steps = steps,
                    colors = SliderDefaults.colors(
                        thumbColor = activeColor,
                        activeTrackColor = activeColor,
                        inactiveTrackColor = inactiveColor,
                        disabledThumbColor = activeColor,
                        disabledActiveTrackColor = activeColor,
                        disabledInactiveTrackColor = inactiveColor,
                        // Stop ticks only while they stay countable: dense steps (a 0..1000 range
                        // in tens) would draw a dotted bar instead of a track.
                        activeTickColor = tickColor,
                        inactiveTickColor = tickColor,
                        disabledActiveTickColor = tickColor,
                        disabledInactiveTickColor = tickColor,
                    ),
                )
            }
        }
    }
}
