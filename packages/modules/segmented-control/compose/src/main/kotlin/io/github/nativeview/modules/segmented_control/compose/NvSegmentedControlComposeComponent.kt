package io.github.nativeview.modules.segmented_control.compose

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.nativeview.compose.NvBox
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.compose.nvLeafMeasurer
import io.github.nativeview.host.Key64
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.segmented_control.SegmentedControlModel
import io.github.nativeview.modules.segmented_control.generated.NvSegmentedControlPolicy
import io.github.nativeview.modules.segmented_control.generated.NvSegmentedControlTables

/** Compose-immutable snapshot of an `nv.segmented_control` node captured during `NvSceneCapture`. */
@Immutable
data class NvSegmentedControlSnapshot(
    val options: List<SegmentedControlModel.Option>,
    override val resourceId: Int,
    val selectedIndex: Int = -1,
    val disabled: Boolean = false,
    val label: String = "",
    val hasTint: Boolean = false,
    val tintRgba: Int = 0,
    val hasExplicitOpacity: Boolean = false,
    val hasExplicitZeroRadius: Boolean = false,
    val hasExplicitTextColor: Boolean = false,
    val hasExplicitFontSize: Boolean = false,
    val hasExplicitFontWeight: Boolean = false,
    val hasVisualChildren: Boolean = false,
    val colorScheme: Int = NvTables.Values.ColorSchemeHint.AUTO,
) : NvComponentSnapshot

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

/**
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.segmented_control`: mounts
 * Material3 [SingleChoiceSegmentedButtonRow] + [SegmentedButton]s honoring `effectiveColorScheme`,
 * `isSystemInDarkTheme()` fallback, `tint`, per-segment `enabled`, RTL `LocalLayoutDirection`,
 * `pointerEventsNone`, and [Box] deferral when visual children exist.
 */
@Stable
class NvSegmentedControlComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvSegmentedControlTables.SegmentedControl.KEY

    /**
     * Equal segments fitting the widest `sizing_labels` line (the shared content measure) at the
     * height Material3 draws them: [SegmentedButton] and its row default to
     * [ButtonDefaults.MinHeight] tall.
     */
    override fun createLeafMeasurer(textMeasurer: () -> NativeRuntime.TextMeasurer?): NativeRuntime.LeafMeasurer =
        nvLeafMeasurer { input, outWh ->
            SegmentedControlModel.measureLeaf(textMeasurer(), input, ButtonDefaults.MinHeight.value, outWh)
        }

    override val watchesChildren: Boolean = true

    override val watchesTypography: Boolean = true

    override val ownsBoxAndClick: Boolean = true

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot? {
        val model = SegmentedControlModel.decode(scene, table, nodeIndex) ?: return null
        val prevSeg = prev as? NvSegmentedControlSnapshot
        val resId = model.optionsResourceId()
        val options = if (prevSeg != null && prevSeg.resourceId == resId && reusable(resId)) {
            prevSeg.options
        } else {
            decodeResourceOptions(resources, resId)
        }
        val hasVisual = SegmentedControlModel.hasVisualChildren(
            scene,
            nodeIndex,
            scene.findTable(NvTables.Layout.KEY),
        )
        var hasExplicitOpacity = false
        var hasExplicitZeroRadius = false
        val visual = scene.findTable(NvTables.Visual.KEY)
        if (visual != null) {
            val vr = scene.rowOf(visual, nodeIndex)
            if (vr >= 0) {
                val bg = visual.color(vr, NvTables.Visual.BACKGROUND)
                val bw = SceneSemantics.finite(visual.f32(vr, NvTables.Visual.BORDER_WIDTH), 0f)
                val rawOp = SceneSemantics.finite(visual.f32(vr, NvTables.Visual.OPACITY), 1f)
                hasExplicitOpacity = rawOp.coerceIn(0f, 1f) < 1f
                hasExplicitZeroRadius = SegmentedControlModel.isExplicitZeroRadius(
                    visual,
                    vr,
                    Rgba.a(bg) > 0,
                    bw > 0f,
                    hasExplicitOpacity,
                )
            }
        }
        var hasExplicitTextColor = false
        var hasExplicitFontSize = false
        var hasExplicitFontWeight = false
        val typo = scene.findTable(NvTables.Typography.KEY)
        if (typo != null) {
            val tr = scene.rowOf(typo, nodeIndex)
            if (tr >= 0) {
                hasExplicitTextColor = typo.isExplicit(tr, NvTables.Typography.COLOR)
                hasExplicitFontSize = typo.isExplicit(tr, NvTables.Typography.FONT_SIZE)
                hasExplicitFontWeight = typo.isExplicit(tr, NvTables.Typography.FONT_WEIGHT)
            }
        }
        val tables = SceneSemantics.Tables().bind(scene)
        val colorScheme = SceneSemantics.effectiveColorScheme(scene, tables, nodeIndex)
        return NvSegmentedControlSnapshot(
            options = options,
            resourceId = resId,
            selectedIndex = model.selectedIndex(),
            disabled = model.disabled(),
            label = model.label(),
            hasTint = model.hasTint(),
            tintRgba = model.tintRgba(),
            hasExplicitOpacity = hasExplicitOpacity,
            hasExplicitZeroRadius = hasExplicitZeroRadius,
            hasExplicitTextColor = hasExplicitTextColor,
            hasExplicitFontSize = hasExplicitFontSize,
            hasExplicitFontWeight = hasExplicitFontWeight,
            hasVisualChildren = hasVisual,
            colorScheme = colorScheme,
        )
    }

    @OptIn(ExperimentalMaterial3Api::class)
    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        controller: NvSurfaceController,
        visible: Boolean,
        children: @Composable () -> Unit,
    ) {
        val snap = snapshot as? NvSegmentedControlSnapshot ?: return
        val effectiveDisabled = snap.disabled || node.semantics.disabled
        val enabled = visible && !effectiveDisabled
        val interactive = enabled && !node.pointerEventsNone
        val alphaMod = if (!snap.hasExplicitOpacity && effectiveDisabled) {
            modifier.alpha(SegmentedControlModel.DISABLED_OPACITY)
        } else {
            modifier
        }

        if (snap.hasVisualChildren) {
            val boxMod = alphaMod
                .applyNvVisualBox(node.box)
                .semantics(mergeDescendants = true) {
                    if (effectiveDisabled) disabled()
                    if (node.semantics.label.isEmpty() && snap.label.isNotEmpty()) {
                        contentDescription = snap.label
                    }
                }
            Box(boxMod) { children() }
            return
        }

        val isDark = when (snap.colorScheme) {
            NvTables.Values.ColorSchemeHint.DARK -> true
            NvTables.Values.ColorSchemeHint.LIGHT -> false
            else -> isSystemInDarkTheme()
        }
        val hasVisBg = (node.box.background ushr 24) != 0
        val trackRgba = if (hasVisBg) node.box.background else SegmentedControlModel.trackRgba(isDark)
        val trackColor = Color(Rgba.toArgb(trackRgba))
        val pillColor = if (snap.hasTint) {
            Color(Rgba.toArgb(snap.tintRgba))
        } else {
            Color(Rgba.toArgb(SegmentedControlModel.pillRgba(isDark)))
        }
        val hasExplicitBorder = node.box.borderWidth > 0f && (node.box.borderColor ushr 24) != 0
        val borderColor = if (hasExplicitBorder) {
            Color(Rgba.toArgb(node.box.borderColor))
        } else {
            Color(Rgba.toArgb(SegmentedControlModel.borderRgba(isDark)))
        }
        val borderWidth = if (hasExplicitBorder) node.box.borderWidth.dp else 1.dp
        val radiusDp = when {
            node.box.radius > 0f -> node.box.radius
            snap.hasExplicitZeroRadius -> 0f
            else -> NvSegmentedControlPolicy.SEGMENTED_CONTROL_OUTER_RADIUS_PX.toFloat()
        }
        val outerShape: Shape = if (radiusDp > 0f) RoundedCornerShape(radiusDp.dp) else RectangleShape

        val hasInheritedText = hasVisBg &&
            node.textStyle.color != SceneSemantics.DEFAULT_COLOR &&
            Rgba.a(node.textStyle.color) > 0
        val hasCustomColor = (snap.hasExplicitTextColor && Rgba.a(node.textStyle.color) > 0) || hasInheritedText
        val baseTextColor = if (hasCustomColor) {
            Color(Rgba.toArgb(node.textStyle.color))
        } else {
            Color(Rgba.toArgb(SegmentedControlModel.textRgba(isDark)))
        }
        val activeTextColor = if (snap.hasTint) {
            Color(Rgba.toArgb(SegmentedControlModel.contrastingTextRgba(snap.tintRgba, trackRgba)))
        } else {
            baseTextColor
        }
        val fontSizeSp = if (
            (snap.hasExplicitFontSize || node.textStyle.fontSize != SceneSemantics.DEFAULT_FONT_SIZE) &&
            node.textStyle.fontSize.isFinite() &&
            node.textStyle.fontSize > 0f
        ) {
            node.textStyle.fontSize.sp
        } else {
            13.sp
        }
        val baseWeight = if (
            (snap.hasExplicitFontWeight || node.textStyle.fontWeight != SceneSemantics.DEFAULT_FONT_WEIGHT) &&
            node.textStyle.fontWeight in 1..1000
        ) {
            node.textStyle.fontWeight
        } else {
            500
        }

        val isRtl = node.layoutDirection == NvRuntimeAbi.LAYOUT_DIR_RTL
        val layoutDir = if (isRtl) LayoutDirection.Rtl else LayoutDirection.Ltr
        val count = minOf(snap.options.size, SegmentedControlModel.MAX_SEGMENTS)

        val rowMod = alphaMod.semantics(mergeDescendants = false) {
            if (effectiveDisabled) disabled()
            if (node.semantics.label.isEmpty() && snap.label.isNotEmpty()) {
                contentDescription = snap.label
            }
        }

        CompositionLocalProvider(LocalLayoutDirection provides layoutDir) {
            if (count == 0) {
                Box(
                    modifier = rowMod
                        .background(trackColor, outerShape)
                        .border(borderWidth, borderColor, outerShape)
                        .clip(outerShape),
                )
            } else {
                SingleChoiceSegmentedButtonRow(
                    modifier = rowMod,
                    space = borderWidth,
                ) {
                    val segDisabledAlpha = SegmentedControlModel.DISABLED_OPACITY
                    val colors = SegmentedButtonDefaults.colors(
                        activeContainerColor = pillColor,
                        activeContentColor = activeTextColor,
                        activeBorderColor = borderColor,
                        inactiveContainerColor = trackColor,
                        inactiveContentColor = baseTextColor,
                        inactiveBorderColor = borderColor,
                        disabledActiveContainerColor = pillColor,
                        disabledActiveContentColor = if (effectiveDisabled) {
                            activeTextColor
                        } else {
                            activeTextColor.copy(alpha = segDisabledAlpha)
                        },
                        disabledActiveBorderColor = borderColor,
                        disabledInactiveContainerColor = trackColor,
                        disabledInactiveContentColor = if (effectiveDisabled) {
                            baseTextColor
                        } else {
                            baseTextColor.copy(alpha = segDisabledAlpha)
                        },
                        disabledInactiveBorderColor = borderColor,
                    )
                    for (idx in 0 until count) {
                        val opt = snap.options[idx]
                        val selected = idx == snap.selectedIndex
                        val segEnabled = enabled && !opt.disabled()
                        val segShape = if (radiusDp > 0f) {
                            SegmentedButtonDefaults.itemShape(
                                index = idx,
                                count = count,
                                baseShape = RoundedCornerShape(radiusDp.dp),
                            )
                        } else {
                            RectangleShape
                        }
                        SegmentedButton(
                            selected = selected,
                            onClick = {
                                if (interactive && !opt.disabled() && idx != snap.selectedIndex) {
                                    controller.sendTableEvent(
                                        tableKey = NvSegmentedControlTables.SegmentedControl.KEY,
                                        eventId = NvSegmentedControlTables.SegmentedControl.Event.CHANGE,
                                        nodeId = node.id,
                                        p0 = SegmentedControlModel.encodeSegmentIndex(idx),
                                    )
                                }
                            },
                            shape = segShape,
                            modifier = Modifier.fillMaxHeight(),
                            enabled = segEnabled,
                            colors = colors,
                            border = BorderStroke(borderWidth, borderColor),
                            icon = {},
                            label = {
                                Text(
                                    text = opt.label(),
                                    fontSize = fontSizeSp,
                                    fontWeight = FontWeight(if (selected) maxOf(baseWeight, 600) else baseWeight),
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            },
                        )
                    }
                }
            }
        }
    }

    private companion object {
        fun decodeResourceOptions(
            resources: NvResourceLookup,
            resId: Int,
        ): List<SegmentedControlModel.Option> {
            if (resId == 0) return emptyList()
            val res = resources.resource(resId) ?: return emptyList()
            if (res.kind != NvSegmentedControlTables.SegmentedControl.OPTIONS_RESOURCE_KIND) return emptyList()
            return SegmentedControlModel.decodeOptions(res.bytes) ?: emptyList()
        }
    }
}
