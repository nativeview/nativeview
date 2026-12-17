package io.github.nativeview.modules.time_picker.compose

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimePicker
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.role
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
import io.github.nativeview.host.Key64
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.time_picker.TimePickerModel
import io.github.nativeview.modules.time_picker.generated.NvTimePickerPolicy
import io.github.nativeview.modules.time_picker.generated.NvTimePickerTables

/** Compose-immutable snapshot of an `nv.time_picker` node captured during `NvSceneCapture`. */
@Immutable
data class NvTimePickerSnapshot(
    val value: Int = TimePickerModel.TIME_NONE,
    val min: Int = TimePickerModel.TIME_NONE,
    val max: Int = TimePickerModel.TIME_NONE,
    val stepSeconds: Int = TimePickerModel.DEFAULT_STEP_SECONDS,
    val use24h: Boolean = false,
    val disabled: Boolean = false,
    val placeholder: String = "",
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

@Composable
private fun ClockGlyph(color: Color, modifier: Modifier = Modifier) {
    Canvas(modifier = modifier) {
        val sz = minOf(size.width, size.height)
        if (sz <= 0f) return@Canvas
        val cx = size.width * 0.5f
        val cy = size.height * 0.5f
        val radius = maxOf(sz * 0.5f, 2f)
        val strokeW = (sz * 0.095f).coerceIn(1.dp.toPx(), 2.dp.toPx())
        drawCircle(
            color = color,
            radius = maxOf(radius - strokeW * 0.5f, 1f),
            center = Offset(cx, cy),
            style = Stroke(width = strokeW, cap = StrokeCap.Round),
        )
        drawLine(
            color = color,
            start = Offset(cx, cy),
            end = Offset(cx, cy - radius * 0.52f),
            strokeWidth = strokeW,
            cap = StrokeCap.Round,
        )
        drawLine(
            color = color,
            start = Offset(cx, cy),
            end = Offset(cx + radius * 0.36f, cy),
            strokeWidth = strokeW,
            cap = StrokeCap.Round,
        )
    }
}

/**
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.time_picker`: mounts a
 * trigger displaying formatted 12h/24h time (or placeholder) + clock glyph that opens a Material3
 * [TimePicker] inside an [AlertDialog], clamps to `[min, max]`, dispatches `TimePickerEvent.CHANGE`,
 * honors light/dark `color_scheme` inheritance, RTL, `pointerEventsNone`, and defers to [Box]
 * when visual children exist.
 */
@Stable
class NvTimePickerComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvTimePickerTables.TimePicker.KEY

    override val sizedLike = io.github.nativeview.modules.time_picker.NvTimePickerAndroidComponent()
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
        val model = TimePickerModel.decode(scene, table, nodeIndex) ?: return null
        val hasVisual = TimePickerModel.hasVisualChildren(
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
                hasExplicitZeroRadius = TimePickerModel.isExplicitZeroRadius(
                    visual, vr, Rgba.a(bg) > 0, bw > 0f, hasExplicitOpacity,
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
        return NvTimePickerSnapshot(
            value = model.value(),
            min = model.min(),
            max = model.max(),
            stepSeconds = model.stepSeconds(),
            use24h = model.use24h(),
            disabled = model.disabled(),
            placeholder = model.placeholder(),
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
        val snap = snapshot as? NvTimePickerSnapshot ?: return
        val effectiveDisabled = snap.disabled || node.semantics.disabled
        val enabled = visible && !effectiveDisabled
        val interactive = enabled && !node.pointerEventsNone
        val alphaMod = if (!snap.hasExplicitOpacity && effectiveDisabled) {
            modifier.alpha(TimePickerModel.DISABLED_OPACITY)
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

        var dialogInitialTime by remember(node.id) { mutableStateOf<Pair<Int, Int>?>(null) }
        if (!interactive && dialogInitialTime != null) dialogInitialTime = null

        val isRtl = node.layoutDirection == NvRuntimeAbi.LAYOUT_DIR_RTL
        val layoutDir = if (isRtl) LayoutDirection.Rtl else LayoutDirection.Ltr
        val showSecs = TimePickerModel.showsSeconds(snap.stepSeconds)
        val formatted = TimePickerModel.formatDisplayTime(snap.value, snap.use24h, showSecs)
        val displayText = formatted ?: snap.placeholder
        val isDark = when (snap.colorScheme) {
            NvTables.Values.ColorSchemeHint.DARK -> true
            NvTables.Values.ColorSchemeHint.LIGHT -> false
            else -> isSystemInDarkTheme()
        }
        val hasVisBg = (node.box.background ushr 24) != 0
        val bgColor = if (hasVisBg) {
            Color(Rgba.toArgb(node.box.background))
        } else {
            Color(Rgba.toArgb(TimePickerModel.surfaceRgba(isDark)))
        }
        val hasExplicitBorder = node.box.borderWidth > 0f && (node.box.borderColor ushr 24) != 0
        val borderColor = if (hasExplicitBorder) {
            Color(Rgba.toArgb(node.box.borderColor))
        } else {
            Color(Rgba.toArgb(TimePickerModel.borderRgba(snap.hasTint, snap.tintRgba, isDark)))
        }
        val borderWidth = if (hasExplicitBorder) {
            node.box.borderWidth.dp
        } else {
            NvTimePickerPolicy.TIME_PICKER_BORDER_WIDTH_PX.dp
        }
        val radiusDp = when {
            node.box.radius > 0f -> node.box.radius
            snap.hasExplicitZeroRadius -> 0f
            else -> NvTimePickerPolicy.TIME_PICKER_CORNER_RADIUS_PX.toFloat()
        }
        val shape: Shape = if (radiusDp > 0f) RoundedCornerShape(radiusDp.dp) else RectangleShape
        val hasInheritedText = hasVisBg &&
            node.textStyle.color != SceneSemantics.DEFAULT_COLOR &&
            Rgba.a(node.textStyle.color) > 0
        val hasCustomColor = (snap.hasExplicitTextColor && Rgba.a(node.textStyle.color) > 0) || hasInheritedText
        val resolvedTextColor = if (hasCustomColor) {
            Color(Rgba.toArgb(node.textStyle.color))
        } else {
            Color(Rgba.toArgb(TimePickerModel.textRgba(isDark)))
        }
        val textColor = if (formatted != null) {
            resolvedTextColor
        } else {
            Color(Rgba.toArgb(TimePickerModel.placeholderRgba(isDark)))
        }
        val fontSizeSp = if (
            (snap.hasExplicitFontSize || node.textStyle.fontSize != SceneSemantics.DEFAULT_FONT_SIZE) &&
            node.textStyle.fontSize.isFinite() &&
            node.textStyle.fontSize > 0f
        ) {
            node.textStyle.fontSize.sp
        } else {
            14.sp
        }
        val fontWeight = if (
            (snap.hasExplicitFontWeight || node.textStyle.fontWeight != SceneSemantics.DEFAULT_FONT_WEIGHT) &&
            node.textStyle.fontWeight in 1..1000
        ) {
            FontWeight(node.textStyle.fontWeight)
        } else {
            FontWeight.Normal
        }
        val iconColor = if (snap.hasTint) {
            Color(Rgba.toArgb(snap.tintRgba))
        } else {
            Color(Rgba.toArgb(TimePickerModel.iconRgba(isDark)))
        }
        val padX = NvTimePickerPolicy.TIME_PICKER_PADDING_X_PX.dp
        val iconSz = NvTimePickerPolicy.TIME_PICKER_ICON_SIZE_PX.dp

        val triggerMod = alphaMod
            .background(bgColor, shape)
            .border(borderWidth, borderColor, shape)
            .clip(shape)
            .semantics(mergeDescendants = true) {
                role = Role.Button
                if (effectiveDisabled) disabled()
                if (node.semantics.label.isEmpty() && snap.label.isNotEmpty()) {
                    contentDescription = snap.label
                }
            }
            .then(
                if (interactive) {
                    Modifier.clickable(role = Role.Button) {
                        val initial = TimePickerModel.initialDialogTime(snap.value, snap.min, snap.max)
                        val hms = TimePickerModel.unpackTime(initial)
                        dialogInitialTime = Pair(hms?.get(0) ?: 0, hms?.get(1) ?: 0)
                    }
                } else {
                    Modifier
                },
            )
            .padding(horizontal = padX)

        CompositionLocalProvider(LocalLayoutDirection provides layoutDir) {
            Row(
                modifier = triggerMod,
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    text = displayText,
                    color = textColor,
                    fontSize = fontSizeSp,
                    fontWeight = fontWeight,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                ClockGlyph(color = iconColor, modifier = Modifier.size(iconSz))
            }
        }

        val initHm = dialogInitialTime
        if (initHm != null && interactive) {
            val baseScheme = if (isDark) darkColorScheme() else lightColorScheme()
            val dialogScheme = if (snap.hasTint) {
                baseScheme.copy(primary = Color(Rgba.toArgb(snap.tintRgba)))
            } else {
                baseScheme
            }
            key(initHm.first, initHm.second, snap.use24h) {
                val state = rememberTimePickerState(
                    initialHour = initHm.first,
                    initialMinute = initHm.second,
                    is24Hour = snap.use24h,
                )
                MaterialTheme(colorScheme = dialogScheme) {
                    AlertDialog(
                        onDismissRequest = { dialogInitialTime = null },
                        confirmButton = {
                            TextButton(
                                onClick = {
                                    dialogInitialTime = null
                                    val raw = TimePickerModel.packTime(state.hour, state.minute, 0)
                                    val clamped = TimePickerModel.clampTime(raw, snap.min, snap.max)
                                    if (TimePickerModel.isValidTime(clamped) && clamped != snap.value) {
                                        controller.sendTableEvent(
                                            tableKey = NvTimePickerTables.TimePicker.KEY,
                                            eventId = NvTimePickerTables.TimePicker.Event.CHANGE,
                                            nodeId = node.id,
                                            p0 = TimePickerModel.encodeTimePayload(clamped),
                                        )
                                    }
                                },
                            ) { Text("OK") }
                        },
                        dismissButton = {
                            TextButton(onClick = { dialogInitialTime = null }) { Text("Cancel") }
                        },
                        text = { TimePicker(state = state) },
                    )
                }
            }
        }
    }
}
