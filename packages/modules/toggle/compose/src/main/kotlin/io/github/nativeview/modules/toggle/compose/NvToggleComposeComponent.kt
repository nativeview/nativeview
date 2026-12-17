package io.github.nativeview.modules.toggle.compose

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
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
import io.github.nativeview.modules.toggle.ToggleCanvasPainter
import io.github.nativeview.modules.toggle.ToggleModel
import io.github.nativeview.modules.toggle.generated.NvToggleTables

/** Compose-immutable snapshot of an `nv.toggle` node captured during `NvSceneCapture`. */
@Immutable
data class NvToggleSnapshot(
    val checked: Boolean,
    val disabled: Boolean,
    val label: String = "",
    val hasTint: Boolean = false,
    val tintRgba: Int = 0,
    val hasExplicitOpacity: Boolean = false,
    val hasVisualChildren: Boolean = false,
) : NvComponentSnapshot

private const val DISABLED_OPACITY = 0.5f
private val UNCHECKED_TRACK_COLOR = Color(0x608E8E93)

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
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.toggle`: mounts a real
 * Material3 [Switch] when standalone, defers to an unstyled Taffy-exact [Box] when visual children
 * exist, honors `tint` and `nv.visual` overrides, and dispatches toggles via
 * [NvSurfaceController.clickFromNative] so live raw-pointer taps never double-fire.
 */
@Stable
class NvToggleComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvToggleTables.Toggle.KEY

    override val sizedLike = io.github.nativeview.modules.toggle.NvToggleAndroidComponent()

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
        val model = ToggleModel.decode(scene, table, nodeIndex) ?: return null
        val hasVisual = ToggleCanvasPainter.hasVisualChildren(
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
                hasExplicitOpacity = rawOp >= 0f && rawOp < 1f
            }
        }
        return NvToggleSnapshot(
            checked = model.checked(),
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
        val snap = snapshot as? NvToggleSnapshot ?: return
        val effectiveDisabled = snap.disabled || node.semantics.disabled
        val enabled = visible && !effectiveDisabled
        val interactive = enabled && !node.pointerEventsNone
        val alphaMod = if (!snap.hasExplicitOpacity && effectiveDisabled) {
            modifier.alpha(DISABLED_OPACITY)
        } else {
            modifier
        }

        if (snap.hasVisualChildren) {
            val boxMod = alphaMod
                .applyNvVisualBox(node.box)
                .semantics {
                    role = Role.Switch
                    toggleableState = ToggleableState(snap.checked)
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

        val checkedTrackColor = Color(
            Rgba.toArgb(if (snap.hasTint) snap.tintRgba else ToggleCanvasPainter.DEFAULT_CHECKED_TINT_RGBA),
        )
        val uncheckedTrackColor = if ((node.box.background ushr 24) != 0) {
            Color(Rgba.toArgb(node.box.background))
        } else {
            UNCHECKED_TRACK_COLOR
        }
        val uncheckedBorderColor = if (node.box.borderWidth > 0f && (node.box.borderColor ushr 24) != 0) {
            Color(Rgba.toArgb(node.box.borderColor))
        } else {
            Color.Transparent
        }
        val switchContainerMod = alphaMod
            .clipToBounds()
            .then(
                if (node.pointerEventsNone) {
                    Modifier.semantics {
                        role = Role.Switch
                        toggleableState = ToggleableState(snap.checked)
                        if (effectiveDisabled) disabled()
                        if (node.semantics.label.isEmpty() && snap.label.isNotEmpty()) {
                            contentDescription = snap.label
                        }
                    }
                } else {
                    Modifier
                        .semantics {
                            if (node.semantics.label.isEmpty() && snap.label.isNotEmpty()) {
                                contentDescription = snap.label
                            }
                        }
                        .toggleable(
                            value = snap.checked,
                            enabled = enabled,
                            role = Role.Switch,
                            onValueChange = {
                                if (enabled) {
                                    controller.clickFromNative(node.id, node.width * 0.5f, node.height * 0.5f)
                                }
                            },
                        )
                },
            )
        val innerMod = (
            if (node.width > 0f && node.height > 0f && (node.width < 52f || node.height < 32f)) {
                Modifier.scale(minOf(node.width / 52f, node.height / 32f).coerceIn(0.1f, 1f))
            } else {
                Modifier
            }
        ).clearAndSetSemantics {}
        Box(modifier = switchContainerMod, contentAlignment = Alignment.Center) {
            Switch(
                checked = snap.checked,
                onCheckedChange = null,
                modifier = innerMod,
                enabled = enabled,
                colors = SwitchDefaults.colors(
                    checkedThumbColor = Color.White,
                    checkedTrackColor = checkedTrackColor,
                    checkedBorderColor = Color.Transparent,
                    uncheckedThumbColor = Color.White,
                    uncheckedTrackColor = uncheckedTrackColor,
                    uncheckedBorderColor = uncheckedBorderColor,
                    disabledCheckedThumbColor = Color.White,
                    disabledCheckedTrackColor = checkedTrackColor,
                    disabledCheckedBorderColor = Color.Transparent,
                    disabledUncheckedThumbColor = Color.White,
                    disabledUncheckedTrackColor = uncheckedTrackColor,
                    disabledUncheckedBorderColor = uncheckedBorderColor,
                ),
            )
        }
    }
}
