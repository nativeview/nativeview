package io.github.nativeview.modules.date_picker.compose

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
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
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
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
import io.github.nativeview.modules.date_picker.DatePickerModel
import io.github.nativeview.modules.date_picker.generated.NvDatePickerPolicy
import io.github.nativeview.modules.date_picker.generated.NvDatePickerTables

/** Compose-immutable snapshot of an `nv.date_picker` node captured during `NvSceneCapture`. */
@Immutable
data class NvDatePickerSnapshot(
    val value: Int = DatePickerModel.DATE_NONE,
    val min: Int = DatePickerModel.DATE_NONE,
    val max: Int = DatePickerModel.DATE_NONE,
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
private fun CalendarGlyph(color: Color, modifier: Modifier = Modifier) {
    Canvas(modifier = modifier) {
        val sz = minOf(size.width, size.height)
        if (sz <= 0f) return@Canvas
        val left = (size.width - sz) * 0.5f
        val top = (size.height - sz) * 0.5f + sz * 0.08f
        val bodyH = sz * 0.84f
        val strokeW = (sz * 0.09f).coerceIn(1f, 2f)
        val r = maxOf(sz * 0.14f, 1f)
        drawRoundRect(
            color = color,
            topLeft = Offset(left, top),
            size = Size(sz, bodyH),
            cornerRadius = CornerRadius(r, r),
            style = Stroke(width = strokeW, cap = StrokeCap.Round),
        )
        val barY = top + bodyH * 0.32f
        drawLine(
            color = color,
            start = Offset(left, barY),
            end = Offset(left + sz, barY),
            strokeWidth = strokeW,
            cap = StrokeCap.Round,
        )
        val ringTop = (size.height - sz) * 0.5f
        val ringBot = top + sz * 0.14f
        drawLine(
            color = color,
            start = Offset(left + sz * 0.28f, ringTop),
            end = Offset(left + sz * 0.28f, ringBot),
            strokeWidth = strokeW,
            cap = StrokeCap.Round,
        )
        drawLine(
            color = color,
            start = Offset(left + sz * 0.72f, ringTop),
            end = Offset(left + sz * 0.72f, ringBot),
            strokeWidth = strokeW,
            cap = StrokeCap.Round,
        )
    }
}

/**
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.date_picker`: mounts a
 * trigger button displaying formatted `YYYY-MM-DD` (or placeholder) that opens a real Material3
 * [DatePickerDialog] + [DatePicker] with UTC [SelectableDates] bounds enforcement, dispatches
 * `DatePickerEvent.CHANGE` via [NvSurfaceController.sendTableEvent] with packed `YYYYMMDD` in
 * `payload[0]`, honors RTL `LocalLayoutDirection`, `pointerEventsNone`, single-source
 * [NvDatePickerPolicy] / `node.box`, and defers to [Box] when visual children exist.
 */
@Stable
class NvDatePickerComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvDatePickerTables.DatePicker.KEY

    override val sizedLike = io.github.nativeview.modules.date_picker.NvDatePickerAndroidComponent()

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
        val model = DatePickerModel.decode(scene, table, nodeIndex) ?: return null
        val hasVisual = DatePickerModel.hasVisualChildren(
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
                hasExplicitZeroRadius = DatePickerModel.isExplicitZeroRadius(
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
        return NvDatePickerSnapshot(
            value = model.value(),
            min = model.min(),
            max = model.max(),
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
        val snap = snapshot as? NvDatePickerSnapshot ?: return
        val effectiveDisabled = snap.disabled || node.semantics.disabled
        val enabled = visible && !effectiveDisabled
        val interactive = enabled && !node.pointerEventsNone
        val alphaMod = if (!snap.hasExplicitOpacity && effectiveDisabled) {
            modifier.alpha(DatePickerModel.DISABLED_OPACITY)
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

        var dialogOpen by remember(node.id) { mutableStateOf(false) }
        if (!interactive && dialogOpen) {
            dialogOpen = false
        }

        val isRtl = node.layoutDirection == NvRuntimeAbi.LAYOUT_DIR_RTL
        val layoutDir = if (isRtl) LayoutDirection.Rtl else LayoutDirection.Ltr

        val iso = DatePickerModel.formatIsoDate(snap.value)
        val displayText = iso ?: snap.placeholder
        val isDark = when (snap.colorScheme) {
            NvTables.Values.ColorSchemeHint.DARK -> true
            NvTables.Values.ColorSchemeHint.LIGHT -> false
            else -> isSystemInDarkTheme()
        }
        val hasVisBg = (node.box.background ushr 24) != 0
        val bgColor = if (hasVisBg) {
            Color(Rgba.toArgb(node.box.background))
        } else {
            Color(Rgba.toArgb(DatePickerModel.defaultBgRgba(isDark)))
        }
        val hasExplicitBorder = node.box.borderWidth > 0f && (node.box.borderColor ushr 24) != 0
        val borderColor = if (hasExplicitBorder) {
            Color(Rgba.toArgb(node.box.borderColor))
        } else {
            Color(Rgba.toArgb(DatePickerModel.borderRgba(snap.hasTint, snap.tintRgba, isDark)))
        }
        val borderWidth = if (hasExplicitBorder) node.box.borderWidth.dp else 1.dp
        val radiusDp = when {
            node.box.radius > 0f -> node.box.radius
            snap.hasExplicitZeroRadius -> 0f
            else -> NvDatePickerPolicy.DATE_PICKER_CORNER_RADIUS_PX.toFloat()
        }
        val shape: Shape = if (radiusDp > 0f) RoundedCornerShape(radiusDp.dp) else RectangleShape
        val hasInheritedText = hasVisBg &&
            node.textStyle.color != SceneSemantics.DEFAULT_COLOR &&
            Rgba.a(node.textStyle.color) > 0
        val hasCustomColor = (snap.hasExplicitTextColor && Rgba.a(node.textStyle.color) > 0) || hasInheritedText
        val resolvedTextColor = if (hasCustomColor) {
            Color(Rgba.toArgb(node.textStyle.color))
        } else {
            Color(Rgba.toArgb(DatePickerModel.defaultTextRgba(isDark)))
        }
        val textColor = if (iso != null) {
            resolvedTextColor
        } else {
            Color(Rgba.toArgb(DatePickerModel.defaultPlaceholderRgba(isDark)))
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
            resolvedTextColor
        }
        val padX = NvDatePickerPolicy.DATE_PICKER_PADDING_X_PX.dp
        val iconSz = NvDatePickerPolicy.DATE_PICKER_ICON_SIZE_PX.dp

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
                    Modifier.clickable(role = Role.Button) { dialogOpen = true }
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
                CalendarGlyph(
                    color = iconColor,
                    modifier = Modifier.size(iconSz),
                )
            }
        }

        if (dialogOpen && interactive) {
            val bounds = remember(snap.min, snap.max) {
                DatePickerModel.normalizeBounds(snap.min, snap.max)
            }
            val lo = bounds[0]
            val hi = bounds[1]
            val initialPacked = DatePickerModel.initialDialogDate(snap.value, snap.min, snap.max)
            val initialMillis = DatePickerModel.toUtcEpochMillis(initialPacked)
                .takeIf { it != Long.MIN_VALUE }
            val loYear = if (lo != DatePickerModel.DATE_NONE) lo / 10_000 else 1900
            val hiYear = if (hi != DatePickerModel.DATE_NONE) hi / 10_000 else 2100
            val initYear = if (initialPacked != DatePickerModel.DATE_NONE) initialPacked / 10_000 else 2026
            val minYear = minOf(1900, loYear, hiYear, initYear)
                .coerceIn(DatePickerModel.MIN_YEAR, DatePickerModel.MAX_YEAR)
            val maxYear = maxOf(2100, loYear, hiYear, initYear)
                .coerceIn(minYear, DatePickerModel.MAX_YEAR)
            val yearRange = minYear..maxYear
            key(lo, hi, yearRange) {
                val selectableDates = remember(lo, hi) {
                    object : SelectableDates {
                        override fun isSelectableDate(utcTimeMillis: Long): Boolean {
                            val p = DatePickerModel.fromUtcEpochMillis(utcTimeMillis)
                            if (p == DatePickerModel.DATE_NONE) return false
                            if (lo != DatePickerModel.DATE_NONE && p < lo) return false
                            if (hi != DatePickerModel.DATE_NONE && p > hi) return false
                            return true
                        }

                        override fun isSelectableYear(year: Int): Boolean {
                            if (lo != DatePickerModel.DATE_NONE && year < lo / 10_000) return false
                            if (hi != DatePickerModel.DATE_NONE && year > hi / 10_000) return false
                            return true
                        }
                    }
                }
                val pickerState = rememberDatePickerState(
                    initialSelectedDateMillis = initialMillis,
                    yearRange = yearRange,
                    selectableDates = selectableDates,
                )
                DatePickerDialog(
                    onDismissRequest = { dialogOpen = false },
                    confirmButton = {
                        TextButton(
                            onClick = {
                                dialogOpen = false
                                val selectedMs = pickerState.selectedDateMillis
                                if (selectedMs != null) {
                                    val raw = DatePickerModel.fromUtcEpochMillis(selectedMs)
                                    val clamped = DatePickerModel.clampDate(raw, snap.min, snap.max)
                                    if (clamped != DatePickerModel.DATE_NONE) {
                                        controller.sendTableEvent(
                                            tableKey = NvDatePickerTables.DatePicker.KEY,
                                            eventId = NvDatePickerTables.DatePicker.Event.CHANGE,
                                            nodeId = node.id,
                                            p0 = DatePickerModel.encodeDatePayload(clamped),
                                        )
                                    }
                                }
                            },
                        ) {
                            Text("OK")
                        }
                    },
                    dismissButton = {
                        TextButton(onClick = { dialogOpen = false }) {
                            Text("Cancel")
                        }
                    },
                ) {
                    DatePicker(state = pickerState)
                }
            }
        }
    }
}
