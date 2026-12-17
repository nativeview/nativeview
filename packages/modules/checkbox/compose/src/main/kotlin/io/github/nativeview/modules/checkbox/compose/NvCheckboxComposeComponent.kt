package io.github.nativeview.modules.checkbox.compose

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.selection.triStateToggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.TriStateCheckbox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.unit.dp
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
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.checkbox.CheckboxModel
import io.github.nativeview.modules.checkbox.generated.NvCheckboxPolicy
import io.github.nativeview.modules.checkbox.generated.NvCheckboxTables
import io.github.nativeview.modules.checkbox.generated.NvCheckboxValues.CheckboxState

/** Compose-immutable snapshot of an `nv.checkbox` node captured during `NvSceneCapture`. */
@Immutable
data class NvCheckboxSnapshot(
    val state: Int,
    val disabled: Boolean,
    val label: String = "",
    val hasTint: Boolean = false,
    val tintRgba: Int = 0,
    val hasExplicitOpacity: Boolean = false,
    val hasVisualChildren: Boolean = false,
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
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.checkbox`: mounts a real
 * Material3 [TriStateCheckbox] when standalone, defers to an unstyled Taffy-exact [Box] when
 * visual children exist, honors single-source `NvCheckboxPolicy`, `tint`, `pointerEventsNone`, and
 * `nv.visual` overrides, and dispatches clicks via [NvSurfaceController.clickFromNative].
 */
@Stable
class NvCheckboxComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvCheckboxTables.Checkbox.KEY

    override val sizedLike = io.github.nativeview.modules.checkbox.NvCheckboxAndroidComponent()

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
        val model = CheckboxModel.decode(scene, table, nodeIndex) ?: return null
        val hasVisual = CheckboxModel.hasVisualChildren(
            scene,
            nodeIndex,
            scene.findTable(NvTables.Layout.KEY),
        )
        var hasExplicitOpacity = false
        val visual = scene.findTable(NvTables.Visual.KEY)
        if (visual != null) {
            val vr = scene.rowOf(visual, nodeIndex)
            if (vr >= 0) {
                val rawOp = SceneSemantics.finite(visual.f32(vr, NvTables.Visual.OPACITY), 1f)
                hasExplicitOpacity = rawOp.coerceIn(0f, 1f) < 1f
            }
        }
        return NvCheckboxSnapshot(
            state = model.state(),
            disabled = model.disabled(),
            label = model.label(),
            hasTint = model.hasTint(),
            tintRgba = model.tintRgba(),
            hasExplicitOpacity = hasExplicitOpacity,
            hasVisualChildren = hasVisual,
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
        val snap = snapshot as? NvCheckboxSnapshot ?: return
        val effectiveDisabled = snap.disabled || node.semantics.disabled
        val enabled = visible && !effectiveDisabled
        val interactive = enabled && !node.pointerEventsNone
        val toggleState = when (snap.state) {
            CheckboxState.CHECKED -> ToggleableState.On
            CheckboxState.INDETERMINATE -> ToggleableState.Indeterminate
            else -> ToggleableState.Off
        }
        val alphaMod = if (!snap.hasExplicitOpacity && effectiveDisabled) {
            modifier.alpha(CheckboxModel.DISABLED_OPACITY)
        } else {
            modifier
        }

        if (snap.hasVisualChildren) {
            val boxMod = alphaMod
                .applyNvVisualBox(node.box)
                .semantics(mergeDescendants = true) {
                    role = Role.Checkbox
                    toggleableState = toggleState
                    if (effectiveDisabled) disabled()
                    if (node.semantics.label.isEmpty() && snap.label.isNotEmpty()) {
                        contentDescription = snap.label
                    }
                }
                .then(
                    if (interactive) {
                        Modifier.clickable {
                            controller.clickFromNative(node.id, node.width * 0.5f, node.height * 0.5f)
                        }
                    } else {
                        Modifier
                    },
                )
            Box(boxMod) { children() }
            return
        }

        val checkedColor = Color(Rgba.toArgb(CheckboxModel.accentRgba(snap.hasTint, snap.tintRgba)))
        val uncheckedColor = if (node.box.borderWidth > 0f && (node.box.borderColor ushr 24) != 0) {
            Color(Rgba.toArgb(node.box.borderColor))
        } else {
            Color(Rgba.toArgb(NvCheckboxPolicy.CHECKBOX_BORDER_RGBA.toInt()))
        }
        val checkmarkColor = Color(Rgba.toArgb(NvCheckboxPolicy.CHECKBOX_CHECK_RGBA.toInt()))

        val containerMod = alphaMod
            .applyNvVisualBox(node.box)
            .clipToBounds()
            .then(
                if (node.pointerEventsNone) {
                    Modifier.semantics(mergeDescendants = true) {
                        role = Role.Checkbox
                        toggleableState = toggleState
                        if (effectiveDisabled) disabled()
                        if (node.semantics.label.isEmpty() && snap.label.isNotEmpty()) {
                            contentDescription = snap.label
                        }
                    }
                } else {
                    Modifier
                        .semantics(mergeDescendants = true) {
                            if (node.semantics.label.isEmpty() && snap.label.isNotEmpty()) {
                                contentDescription = snap.label
                            }
                        }
                        .triStateToggleable(
                            state = toggleState,
                            enabled = enabled,
                            role = Role.Checkbox,
                            onClick = {
                                if (enabled) {
                                    controller.clickFromNative(node.id, node.width * 0.5f, node.height * 0.5f)
                                }
                            },
                        )
                },
            )
        val innerMod = (
            if (node.width > 0f && node.height > 0f && (node.width < 24f || node.height < 24f)) {
                Modifier
                    .requiredSize(24.dp)
                    .scale(minOf(node.width / 24f, node.height / 24f).coerceIn(0.1f, 1f))
            } else {
                Modifier
            }
        ).clearAndSetSemantics {}

        Box(modifier = containerMod, contentAlignment = Alignment.Center) {
            TriStateCheckbox(
                state = toggleState,
                onClick = null,
                modifier = innerMod,
                enabled = enabled,
                colors = CheckboxDefaults.colors(
                    checkedColor = checkedColor,
                    uncheckedColor = uncheckedColor,
                    checkmarkColor = checkmarkColor,
                    disabledCheckedColor = checkedColor,
                    disabledUncheckedColor = uncheckedColor,
                    disabledIndeterminateColor = checkedColor,
                ),
            )
        }
    }
}
