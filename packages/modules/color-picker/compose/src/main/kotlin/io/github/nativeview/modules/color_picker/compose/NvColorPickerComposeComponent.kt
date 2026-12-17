package io.github.nativeview.modules.color_picker.compose

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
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
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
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
import io.github.nativeview.modules.color_picker.ColorPickerModel
import io.github.nativeview.modules.color_picker.generated.NvColorPickerPolicy
import io.github.nativeview.modules.color_picker.generated.NvColorPickerTables
import kotlin.math.ceil
import kotlin.math.roundToInt
import kotlin.math.sqrt

/** Compose-immutable snapshot of an `nv.color_picker` node captured during `NvSceneCapture`. */
@Immutable
data class NvColorPickerSnapshot(
    val valueRgba: Int = 0xFF000000.toInt(),
    val supportsAlpha: Boolean = false,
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

@Composable
private fun ColorSwatchCanvas(
    colorRgba: Int,
    radiusDp: Float,
    checkerSizeDp: Float,
    checkerLight: Color,
    checkerDark: Color,
    innerBorder: Color,
    modifier: Modifier = Modifier,
) {
    val shape: Shape = if (radiusDp > 0f) RoundedCornerShape(radiusDp.dp) else RectangleShape
    Canvas(modifier = modifier.clip(shape)) {
        val w = size.width
        val h = size.height
        if (w <= 0f || h <= 0f) return@Canvas
        val r = (radiusDp.dp.toPx()).coerceAtMost(minOf(w, h) * 0.5f)
        val alpha = Rgba.a(colorRgba)
        if (alpha < 255) {
            drawRect(color = checkerLight)
            val areaTile = sqrt((w * h) / 1024f)
            val spanTile = maxOf(w, h) / 1024f
            val tile = maxOf(checkerSizeDp.dp.toPx(), 2f, areaTile, spanTile)
            val cols = ceil(w / tile).toInt()
            val rows = ceil(h / tile).toInt()
            for (row in 0 until rows) {
                val y = row * tile
                for (col in 0 until cols) {
                    if (((row + col) and 1) == 1) {
                        drawRect(
                            color = checkerDark,
                            topLeft = Offset(col * tile, y),
                            size = Size(tile, tile),
                        )
                    }
                }
            }
        }
        if (alpha > 0) {
            drawRoundRect(
                color = Color(Rgba.toArgb(colorRgba)),
                cornerRadius = CornerRadius(r, r),
            )
        }
        drawRoundRect(
            color = innerBorder.copy(alpha = 120f / 255f),
            topLeft = Offset(0.5f, 0.5f),
            size = Size((w - 1f).coerceAtLeast(0f), (h - 1f).coerceAtLeast(0f)),
            cornerRadius = CornerRadius((r - 0.5f).coerceAtLeast(0f), (r - 0.5f).coerceAtLeast(0f)),
            style = Stroke(width = 1f),
        )
    }
}

/**
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.color_picker`: renders a
 * rounded swatch + alpha checkerboard trigger opening a Material3 [AlertDialog] with preset
 * swatches + RGB(A) [Slider]s (`supportsAlpha`), dark/light `effectiveColorScheme` contrast,
 * emitting `Change` on live edits and `Commit` on OK.
 */
@Stable
class NvColorPickerComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvColorPickerTables.ColorPicker.KEY

    override val sizedLike = io.github.nativeview.modules.color_picker.NvColorPickerAndroidComponent()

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
        val model = ColorPickerModel.decode(scene, table, nodeIndex) ?: return null
        val hasVisual = ColorPickerModel.hasVisualChildren(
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
                hasExplicitZeroRadius = ColorPickerModel.isExplicitZeroRadius(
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
        return NvColorPickerSnapshot(
            valueRgba = model.valueRgba(),
            supportsAlpha = model.supportsAlpha(),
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

    @OptIn(ExperimentalLayoutApi::class)
    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        controller: NvSurfaceController,
        visible: Boolean,
        children: @Composable () -> Unit,
    ) {
        val snap = snapshot as? NvColorPickerSnapshot ?: return
        val effectiveDisabled = snap.disabled || node.semantics.disabled
        val enabled = visible && !effectiveDisabled
        val interactive = enabled && !node.pointerEventsNone
        val alphaMod = if (!snap.hasExplicitOpacity && effectiveDisabled) {
            modifier.alpha(ColorPickerModel.DISABLED_OPACITY)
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

        val isDark = when (snap.colorScheme) {
            NvTables.Values.ColorSchemeHint.DARK -> true
            NvTables.Values.ColorSchemeHint.LIGHT -> false
            else -> isSystemInDarkTheme()
        }
        val effectiveColor = ColorPickerModel.normalizeAlpha(snap.valueRgba, snap.supportsAlpha)
        val hex = ColorPickerModel.formatPickerHex(effectiveColor, snap.supportsAlpha)
        val hasVisBg = (node.box.background ushr 24) != 0
        val surfaceColor = if (hasVisBg) {
            Color(Rgba.toArgb(node.box.background))
        } else {
            Color(Rgba.toArgb(ColorPickerModel.surfaceRgba(isDark)))
        }
        val hasExplicitBorder = node.box.borderWidth > 0f && (node.box.borderColor ushr 24) != 0
        val borderColor = if (hasExplicitBorder) {
            Color(Rgba.toArgb(node.box.borderColor))
        } else {
            Color(Rgba.toArgb(ColorPickerModel.borderRgba(snap.hasTint, snap.tintRgba, isDark)))
        }
        val borderWidth = if (hasExplicitBorder) {
            node.box.borderWidth.dp
        } else {
            NvColorPickerPolicy.COLOR_PICKER_BORDER_WIDTH_PX.dp
        }
        val radiusDp = when {
            node.box.radius > 0f -> node.box.radius
            snap.hasExplicitZeroRadius -> 0f
            else -> NvColorPickerPolicy.COLOR_PICKER_CORNER_RADIUS_PX.toFloat()
        }
        val shape: Shape = if (radiusDp > 0f) RoundedCornerShape(radiusDp.dp) else RectangleShape
        val swatchRadiusDp = if (radiusDp == 0f) 0f else maxOf(2f, radiusDp - 2f)
        val checkerLight = Color(Rgba.toArgb(ColorPickerModel.checkerLightRgba(isDark)))
        val checkerDark = Color(Rgba.toArgb(ColorPickerModel.checkerDarkRgba(isDark)))
        val checkerSizeDp = NvColorPickerPolicy.COLOR_PICKER_CHECKER_SIZE_PX.toFloat()
        val textColor = if (snap.hasExplicitTextColor && Rgba.a(node.textStyle.color) > 0) {
            Color(Rgba.toArgb(node.textStyle.color))
        } else {
            Color(Rgba.toArgb(ColorPickerModel.textRgba(isDark)))
        }
        val fontSizeSp = if (
            snap.hasExplicitFontSize &&
            node.textStyle.fontSize.isFinite() &&
            node.textStyle.fontSize > 0f
        ) {
            node.textStyle.fontSize.sp
        } else {
            12.sp
        }
        val isRtl = node.layoutDirection == NvRuntimeAbi.LAYOUT_DIR_RTL
        val layoutDir = if (isRtl) LayoutDirection.Rtl else LayoutDirection.Ltr
        val showHex = node.width >= ColorPickerModel.HEX_LABEL_MIN_WIDTH_DP

        val fallbackDesc = if (snap.label.isEmpty()) hex else "${snap.label} $hex"
        val triggerMod = alphaMod
            .background(surfaceColor, shape)
            .border(borderWidth, borderColor, shape)
            .clip(shape)
            .semantics(mergeDescendants = true) {
                role = Role.Button
                if (effectiveDisabled) disabled()
                if (node.semantics.label.isEmpty()) {
                    contentDescription = fallbackDesc
                }
            }
            .then(
                if (interactive) {
                    Modifier.clickable(role = Role.Button) { dialogOpen = true }
                } else {
                    Modifier
                },
            )
            .padding(3.dp)

        CompositionLocalProvider(LocalLayoutDirection provides layoutDir) {
            if (showHex) {
                Row(
                    modifier = triggerMod,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    ColorSwatchCanvas(
                        colorRgba = effectiveColor,
                        radiusDp = swatchRadiusDp,
                        checkerSizeDp = checkerSizeDp,
                        checkerLight = checkerLight,
                        checkerDark = checkerDark,
                        innerBorder = borderColor,
                        modifier = Modifier.size(22.dp),
                    )
                    Spacer(Modifier.width(8.dp))
                    Text(
                        text = hex,
                        color = textColor,
                        fontSize = fontSizeSp,
                        fontFamily = FontFamily.Monospace,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            } else {
                Box(modifier = triggerMod) {
                    ColorSwatchCanvas(
                        colorRgba = effectiveColor,
                        radiusDp = swatchRadiusDp,
                        checkerSizeDp = checkerSizeDp,
                        checkerLight = checkerLight,
                        checkerDark = checkerDark,
                        innerBorder = borderColor,
                        modifier = Modifier.fillMaxSize(),
                    )
                }
            }
            if (dialogOpen && interactive) {
                var draft by remember(node.id, dialogOpen) { mutableIntStateOf(effectiveColor) }
                LaunchedEffect(effectiveColor, snap.supportsAlpha) {
                    draft = effectiveColor
                }

                fun updateDraft(next: Int) {
                    val normalized = ColorPickerModel.normalizeAlpha(next, snap.supportsAlpha)
                    if (normalized == draft) return
                    draft = normalized
                    controller.sendTableEvent(
                        tableKey = NvColorPickerTables.ColorPicker.KEY,
                        eventId = NvColorPickerTables.ColorPicker.Event.CHANGE,
                        nodeId = node.id,
                        p0 = ColorPickerModel.encodeColorPayload(normalized, snap.supportsAlpha),
                    )
                }

                val dialogBg = Color(Rgba.toArgb(ColorPickerModel.surfaceRgba(isDark)))
                val dialogText = Color(Rgba.toArgb(ColorPickerModel.textRgba(isDark)))
                val r = Rgba.r(draft)
                val g = Rgba.g(draft)
                val b = Rgba.b(draft)
                val a = Rgba.a(draft)
                val draftHex = ColorPickerModel.formatPickerHex(draft, snap.supportsAlpha)

                AlertDialog(
                    onDismissRequest = { dialogOpen = false },
                    containerColor = dialogBg,
                    titleContentColor = dialogText,
                    textContentColor = dialogText,
                    title = {
                        CompositionLocalProvider(LocalLayoutDirection provides layoutDir) {
                            Text(if (snap.label.isNotEmpty()) snap.label else "Color", color = dialogText)
                        }
                    },
                    text = {
                        CompositionLocalProvider(LocalLayoutDirection provides layoutDir) {
                            Column(modifier = Modifier.fillMaxWidth()) {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    ColorSwatchCanvas(
                                        colorRgba = draft,
                                        radiusDp = 6f,
                                        checkerSizeDp = checkerSizeDp,
                                        checkerLight = checkerLight,
                                        checkerDark = checkerDark,
                                        innerBorder = borderColor,
                                        modifier = Modifier.size(48.dp, 36.dp),
                                    )
                                    Spacer(Modifier.width(12.dp))
                                    Text(
                                        text = draftHex,
                                        color = dialogText,
                                        fontFamily = FontFamily.Monospace,
                                        fontWeight = FontWeight.SemiBold,
                                        fontSize = 14.sp,
                                    )
                                }
                                Spacer(Modifier.height(12.dp))
                                FlowRow(
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                    verticalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    ColorPickerModel.PRESET_SWATCHES.forEachIndexed { i, swatch ->
                                        val swatchHex = ColorPickerModel.formatHexRgb(swatch)
                                        ColorSwatchCanvas(
                                            colorRgba = swatch,
                                            radiusDp = 4f,
                                            checkerSizeDp = checkerSizeDp,
                                            checkerLight = checkerLight,
                                            checkerDark = checkerDark,
                                            innerBorder = borderColor,
                                            modifier = Modifier
                                                .size(28.dp)
                                                .testTag("cp-preset-$i")
                                                .semantics {
                                                    contentDescription = swatchHex
                                                    role = Role.Button
                                                }
                                                .clickable(role = Role.Button) {
                                                    updateDraft(
                                                        ColorPickerModel.packRgba(
                                                            Rgba.r(swatch),
                                                            Rgba.g(swatch),
                                                            Rgba.b(swatch),
                                                            if (snap.supportsAlpha) a else 255,
                                                        ),
                                                    )
                                                },
                                        )
                                    }
                                }
                                Spacer(Modifier.height(12.dp))
                                ChannelSliderRow("R", r, "cp-slider-R", dialogText) { v ->
                                    updateDraft(ColorPickerModel.packRgba(v, g, b, a))
                                }
                                ChannelSliderRow("G", g, "cp-slider-G", dialogText) { v ->
                                    updateDraft(ColorPickerModel.packRgba(r, v, b, a))
                                }
                                ChannelSliderRow("B", b, "cp-slider-B", dialogText) { v ->
                                    updateDraft(ColorPickerModel.packRgba(r, g, v, a))
                                }
                                if (snap.supportsAlpha) {
                                    ChannelSliderRow("A", a, "cp-slider-A", dialogText) { v ->
                                        updateDraft(ColorPickerModel.packRgba(r, g, b, v))
                                    }
                                }
                            }
                        }
                    },
                    confirmButton = {
                        TextButton(
                            onClick = {
                                dialogOpen = false
                                controller.sendTableEvent(
                                    tableKey = NvColorPickerTables.ColorPicker.KEY,
                                    eventId = NvColorPickerTables.ColorPicker.Event.COMMIT,
                                    nodeId = node.id,
                                    p0 = ColorPickerModel.encodeColorPayload(draft, snap.supportsAlpha),
                                )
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
                )
            }
        }
    }
}

@Composable
private fun ChannelSliderRow(
    channel: String,
    value: Int,
    tag: String,
    textColor: Color,
    onValueChange: (Int) -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text = channel, color = textColor, modifier = Modifier.width(20.dp))
        Slider(
            value = value.toFloat(),
            onValueChange = { v -> onValueChange(v.roundToInt().coerceIn(0, 255)) },
            valueRange = 0f..255f,
            modifier = Modifier
                .weight(1f)
                .testTag(tag),
        )
        Text(text = value.toString(), color = textColor, modifier = Modifier.width(32.dp))
    }
}
