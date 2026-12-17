package io.github.nativeview.modules.stepper.compose

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.nativeview.compose.NvBox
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
import io.github.nativeview.modules.stepper.StepperModel
import io.github.nativeview.modules.stepper.generated.NvStepperPolicy
import io.github.nativeview.modules.stepper.generated.NvStepperTables

/** Compose-immutable snapshot of an `nv.stepper` node captured during `NvSceneCapture`. */
@Immutable
data class NvStepperSnapshot(
    val value: Float = 0f,
    val min: Float = 0f,
    val max: Float = 100f,
    val step: Float = 1f,
    val wraps: Boolean = false,
    val disabled: Boolean = false,
    val label: String = "",
    val hasTint: Boolean = false,
    val tintRgba: Int = 0,
    val hasExplicitOpacity: Boolean = false,
    val hasExplicitZeroRadius: Boolean = false,
    val hasExplicitTextColor: Boolean = false,
    val hasExplicitFontSize: Boolean = false,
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
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.stepper`: mounts a horizontal
 * split `−` / `+` pill honoring light/dark `color_scheme` inheritance, `tint`, per-button boundary
 * enablement without double-dimming, RTL `LocalLayoutDirection`, `pointerEventsNone`, dispatching
 * `StepperEvent.CHANGE` + `StepperEvent.COMMIT`, and deferring to [Box] when visual children exist.
 */
@Stable
class NvStepperComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvStepperTables.Stepper.KEY

    override val sizedLike = io.github.nativeview.modules.stepper.NvStepperAndroidComponent()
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
        val model = StepperModel.decode(scene, table, nodeIndex) ?: return null
        val hasVisual = StepperModel.hasVisualChildren(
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
                hasExplicitZeroRadius = StepperModel.isExplicitZeroRadius(
                    visual, vr, Rgba.a(bg) > 0, bw > 0f, hasExplicitOpacity,
                )
            }
        }
        var hasExplicitTextColor = false
        var hasExplicitFontSize = false
        val typo = scene.findTable(NvTables.Typography.KEY)
        if (typo != null) {
            val tr = scene.rowOf(typo, nodeIndex)
            if (tr >= 0) {
                hasExplicitTextColor = typo.isExplicit(tr, NvTables.Typography.COLOR)
                hasExplicitFontSize = typo.isExplicit(tr, NvTables.Typography.FONT_SIZE)
            }
        }
        val tables = SceneSemantics.Tables().bind(scene)
        val colorScheme = SceneSemantics.effectiveColorScheme(scene, tables, nodeIndex)
        return NvStepperSnapshot(
            value = model.value(),
            min = model.min(),
            max = model.max(),
            step = model.step(),
            wraps = model.wraps(),
            disabled = model.disabled(),
            label = model.label(),
            hasTint = model.hasTint(),
            tintRgba = model.tintRgba(),
            hasExplicitOpacity = hasExplicitOpacity,
            hasExplicitZeroRadius = hasExplicitZeroRadius,
            hasExplicitTextColor = hasExplicitTextColor,
            hasExplicitFontSize = hasExplicitFontSize,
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
        val snap = snapshot as? NvStepperSnapshot ?: return
        val effectiveDisabled = snap.disabled || node.semantics.disabled
        val enabled = visible && !effectiveDisabled
        val interactive = enabled && !node.pointerEventsNone
        val alphaMod = if (!snap.hasExplicitOpacity && effectiveDisabled) {
            modifier.alpha(StepperModel.DISABLED_OPACITY)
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
        val surfaceColor = if (hasVisBg) {
            Color(Rgba.toArgb(node.box.background))
        } else {
            Color(Rgba.toArgb(StepperModel.surfaceRgba(isDark)))
        }
        val hasExplicitBorder = node.box.borderWidth > 0f && (node.box.borderColor ushr 24) != 0
        val borderColor = if (hasExplicitBorder) {
            Color(Rgba.toArgb(node.box.borderColor))
        } else {
            Color(Rgba.toArgb(StepperModel.borderRgba(isDark)))
        }
        val dividerColor = if (hasExplicitBorder) {
            Color(Rgba.toArgb(node.box.borderColor))
        } else {
            Color(Rgba.toArgb(StepperModel.dividerRgba(isDark)))
        }
        val borderWidth = if (hasExplicitBorder) {
            node.box.borderWidth.dp
        } else {
            NvStepperPolicy.STEPPER_BORDER_WIDTH_PX.dp
        }
        val radiusDp = when {
            node.box.radius > 0f -> node.box.radius
            snap.hasExplicitZeroRadius -> 0f
            else -> NvStepperPolicy.STEPPER_CORNER_RADIUS_PX.toFloat()
        }
        val shape: Shape = if (radiusDp > 0f) RoundedCornerShape(radiusDp.dp) else RectangleShape

        val hasInheritedText = hasVisBg &&
            node.textStyle.color != SceneSemantics.DEFAULT_COLOR &&
            Rgba.a(node.textStyle.color) > 0
        val hasCustomColor = (snap.hasExplicitTextColor && Rgba.a(node.textStyle.color) > 0) || hasInheritedText
        val baseGlyphColor = when {
            snap.hasTint -> Color(Rgba.toArgb(snap.tintRgba))
            hasCustomColor -> Color(Rgba.toArgb(node.textStyle.color))
            else -> Color(Rgba.toArgb(StepperModel.glyphRgba(isDark)))
        }
        val fontSizeSp = if (
            (snap.hasExplicitFontSize || node.textStyle.fontSize != SceneSemantics.DEFAULT_FONT_SIZE) &&
            node.textStyle.fontSize.isFinite() &&
            node.textStyle.fontSize > 0f
        ) {
            node.textStyle.fontSize.sp
        } else {
            16.sp
        }

        val canDec = StepperModel.canDecrement(snap.value, snap.min, snap.max, snap.wraps, effectiveDisabled)
        val canInc = StepperModel.canIncrement(snap.value, snap.min, snap.max, snap.wraps, effectiveDisabled)
        val decColor = if (!canDec && !effectiveDisabled) {
            baseGlyphColor.copy(alpha = baseGlyphColor.alpha * StepperModel.BOUNDARY_DISABLED_ALPHA)
        } else {
            baseGlyphColor
        }
        val incColor = if (!canInc && !effectiveDisabled) {
            baseGlyphColor.copy(alpha = baseGlyphColor.alpha * StepperModel.BOUNDARY_DISABLED_ALPHA)
        } else {
            baseGlyphColor
        }

        fun dispatchStep(delta: Int) {
            if (!interactive) return
            val next = StepperModel.stepValue(snap.value, snap.min, snap.max, snap.step, snap.wraps, delta) ?: return
            val bits = StepperModel.encodeStepperValue(next)
            controller.sendTableEventBatch { w, ts ->
                w.tableEvent(
                    NvStepperTables.Stepper.KEY,
                    NvStepperTables.Stepper.Event.CHANGE,
                    node.id, ts, 0, bits, 0, 0, 0, 0, 0, null,
                )
                w.tableEvent(
                    NvStepperTables.Stepper.KEY,
                    NvStepperTables.Stepper.Event.COMMIT,
                    node.id, ts, 0, bits, 0, 0, 0, 0, 0, null,
                )
            }
        }

        val isRtl = node.layoutDirection == NvRuntimeAbi.LAYOUT_DIR_RTL
        val layoutDir = if (isRtl) LayoutDirection.Rtl else LayoutDirection.Ltr
        val pillMod = alphaMod
            .background(surfaceColor, shape)
            .border(borderWidth, borderColor, shape)
            .clip(shape)
            .semantics(mergeDescendants = false) {
                if (effectiveDisabled) disabled()
                if (node.semantics.label.isEmpty() && snap.label.isNotEmpty()) {
                    contentDescription = snap.label
                }
            }

        CompositionLocalProvider(LocalLayoutDirection provides layoutDir) {
            Row(
                modifier = pillMod,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxHeight()
                        .semantics {
                            role = Role.Button
                            contentDescription = "Decrement"
                            if (!canDec) disabled()
                        }
                        .clickable(enabled = interactive && canDec, role = Role.Button) {
                            dispatchStep(-1)
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = "\u2212",
                        color = decColor,
                        fontSize = fontSizeSp,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
                Box(
                    modifier = Modifier
                        .width(borderWidth)
                        .fillMaxHeight()
                        .padding(vertical = 6.dp)
                        .background(dividerColor),
                )
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxHeight()
                        .semantics {
                            role = Role.Button
                            contentDescription = "Increment"
                            if (!canInc) disabled()
                        }
                        .clickable(enabled = interactive && canInc, role = Role.Button) {
                            dispatchStep(1)
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = "+",
                        color = incColor,
                        fontSize = fontSizeSp,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
            }
        }
    }
}
