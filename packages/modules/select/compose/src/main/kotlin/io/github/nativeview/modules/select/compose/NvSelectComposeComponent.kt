package io.github.nativeview.modules.select.compose

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MenuAnchorType
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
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
import io.github.nativeview.modules.select.SelectModel
import io.github.nativeview.modules.select.generated.NvSelectPolicy
import io.github.nativeview.modules.select.generated.NvSelectTables

/** Compose-immutable snapshot of an `nv.select` node captured during `NvSceneCapture`. */
@Immutable
data class NvSelectSnapshot(
    val options: List<SelectModel.Option>,
    override val resourceId: Int,
    val selectedIndex: Int = -1,
    val placeholder: String = "",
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
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.select`: mounts a real
 * Material3 [ExposedDropdownMenuBox] + read-only trigger + [ExposedDropdownMenu] with
 * [DropdownMenuItem]s honoring `disabled` options, controlled `SelectEvent.CHANGE` dispatch via
 * [NvSurfaceController.sendTableEvent], RTL `LocalLayoutDirection`, `pointerEventsNone`,
 * single-source [NvSelectPolicy] / `node.box` chrome, and [Box] deferral when visual children exist.
 */
@Stable
class NvSelectComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvSelectTables.Select.KEY

    override val sizedLike = io.github.nativeview.modules.select.NvSelectAndroidComponent()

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
        val model = SelectModel.decode(scene, table, nodeIndex) ?: return null
        val prevSelect = prev as? NvSelectSnapshot
        val resId = model.optionsResourceId()
        val options = if (prevSelect != null && prevSelect.resourceId == resId && reusable(resId)) {
            prevSelect.options
        } else {
            decodeResourceOptions(resources, resId)
        }
        val hasVisual = SelectModel.hasVisualChildren(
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
                hasExplicitZeroRadius = SelectModel.isExplicitZeroRadius(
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
        return NvSelectSnapshot(
            options = options,
            resourceId = resId,
            selectedIndex = model.selectedIndex(),
            placeholder = model.placeholder(),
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
        val snap = snapshot as? NvSelectSnapshot ?: return
        val effectiveDisabled = snap.disabled || node.semantics.disabled
        val enabled = visible && !effectiveDisabled
        val interactive = enabled && !node.pointerEventsNone
        val alphaMod = if (!snap.hasExplicitOpacity && effectiveDisabled) {
            modifier.alpha(SelectModel.DISABLED_OPACITY)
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

        val canOpen = interactive && snap.options.isNotEmpty()
        var expanded by remember(node.id) { mutableStateOf(false) }
        if (!canOpen && expanded) {
            expanded = false
        }

        val isRtl = node.layoutDirection == NvRuntimeAbi.LAYOUT_DIR_RTL
        val layoutDir = if (isRtl) LayoutDirection.Rtl else LayoutDirection.Ltr

        val hasSelection = snap.selectedIndex in snap.options.indices
        val displayText = if (hasSelection) snap.options[snap.selectedIndex].label() else snap.placeholder
        val isDark = when (snap.colorScheme) {
            NvTables.Values.ColorSchemeHint.DARK -> true
            NvTables.Values.ColorSchemeHint.LIGHT -> false
            else -> isSystemInDarkTheme()
        }
        val hasVisBg = (node.box.background ushr 24) != 0
        val bgColor = if (hasVisBg) {
            Color(Rgba.toArgb(node.box.background))
        } else {
            Color(Rgba.toArgb(SelectModel.defaultBgRgba(isDark)))
        }
        val hasExplicitBorder = node.box.borderWidth > 0f && (node.box.borderColor ushr 24) != 0
        val borderColor = if (hasExplicitBorder) {
            Color(Rgba.toArgb(node.box.borderColor))
        } else {
            Color(Rgba.toArgb(SelectModel.borderRgba(snap.hasTint, snap.tintRgba, isDark)))
        }
        val borderWidth = if (hasExplicitBorder) node.box.borderWidth.dp else 1.dp
        val radiusDp = when {
            node.box.radius > 0f -> node.box.radius
            snap.hasExplicitZeroRadius -> 0f
            else -> NvSelectPolicy.SELECT_CORNER_RADIUS_PX.toFloat()
        }
        val shape: Shape = if (radiusDp > 0f) RoundedCornerShape(radiusDp.dp) else RectangleShape
        val hasInheritedText = hasVisBg &&
            node.textStyle.color != SceneSemantics.DEFAULT_COLOR &&
            Rgba.a(node.textStyle.color) > 0
        val hasCustomColor = (snap.hasExplicitTextColor && Rgba.a(node.textStyle.color) > 0) || hasInheritedText
        val resolvedTextRgba = if (hasCustomColor) {
            node.textStyle.color
        } else {
            SelectModel.defaultTextRgba(isDark)
        }
        val resolvedTextColor = Color(Rgba.toArgb(resolvedTextRgba))
        val textColor = if (hasSelection) {
            resolvedTextColor
        } else {
            Color(Rgba.toArgb(SelectModel.defaultPlaceholderRgba(isDark)))
        }
        val popupBgColor = Color(Rgba.toArgb(SelectModel.popupBgRgba(node.box.background, isDark, resolvedTextRgba)))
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
        val chevronColor = if (snap.hasTint) {
            Color(Rgba.toArgb(snap.tintRgba))
        } else {
            resolvedTextColor
        }
        val padX = NvSelectPolicy.SELECT_PADDING_X_PX.dp

        CompositionLocalProvider(LocalLayoutDirection provides layoutDir) {
            ExposedDropdownMenuBox(
                expanded = expanded && canOpen,
                onExpandedChange = { next ->
                    if (canOpen) {
                        expanded = next
                    }
                },
                modifier = alphaMod.semantics(mergeDescendants = true) {
                    role = Role.DropdownList
                    if (effectiveDisabled) disabled()
                    if (node.semantics.label.isEmpty() && snap.label.isNotEmpty()) {
                        contentDescription = snap.label
                    }
                },
            ) {
                val anchorMod = Modifier
                    .fillMaxSize()
                    .background(bgColor, shape)
                    .border(borderWidth, borderColor, shape)
                    .clip(shape)
                    .then(
                        if (!node.pointerEventsNone) {
                            Modifier.menuAnchor(MenuAnchorType.PrimaryNotEditable, enabled = canOpen)
                        } else {
                            Modifier
                        },
                    )
                    .padding(horizontal = padX)

                Row(
                    modifier = anchorMod,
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
                    CompositionLocalProvider(LocalContentColor provides chevronColor) {
                        ExposedDropdownMenuDefaults.TrailingIcon(expanded = expanded && canOpen)
                    }
                }

                ExposedDropdownMenu(
                    expanded = expanded && canOpen,
                    onDismissRequest = { expanded = false },
                    containerColor = popupBgColor,
                ) {
                    snap.options.forEachIndexed { idx, opt ->
                        val isSelected = idx == snap.selectedIndex
                        val itemColor = if (opt.disabled()) {
                            resolvedTextColor.copy(alpha = SelectModel.DISABLED_OPACITY)
                        } else {
                            resolvedTextColor
                        }
                        DropdownMenuItem(
                            text = {
                                Text(
                                    text = opt.label(),
                                    color = itemColor,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            },
                            enabled = !opt.disabled(),
                            trailingIcon = if (isSelected) {
                                { Text(text = "\u2713", color = itemColor, fontSize = 14.sp) }
                            } else {
                                null
                            },
                            onClick = {
                                expanded = false
                                if (interactive && !opt.disabled()) {
                                    controller.sendTableEvent(
                                        tableKey = NvSelectTables.Select.KEY,
                                        eventId = NvSelectTables.Select.Event.CHANGE,
                                        nodeId = node.id,
                                        p0 = SelectModel.encodeSelectIndex(idx),
                                    )
                                }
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
        ): List<SelectModel.Option> {
            if (resId == 0) return emptyList()
            val res = resources.resource(resId) ?: return emptyList()
            if (res.kind != NvSelectTables.Select.OPTIONS_RESOURCE_KIND) return emptyList()
            return SelectModel.decodeOptions(res.bytes) ?: emptyList()
        }
    }
}
