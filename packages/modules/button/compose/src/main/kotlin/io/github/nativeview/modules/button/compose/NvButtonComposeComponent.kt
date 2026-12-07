package io.github.nativeview.modules.button.compose

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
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
import io.github.nativeview.modules.button.NvButtonStyle
import io.github.nativeview.modules.button.generated.NvButtonTables
import io.github.nativeview.modules.button.generated.NvButtonValues.ButtonRole
import io.github.nativeview.modules.button.generated.NvButtonValues.ButtonSize
import io.github.nativeview.modules.button.generated.NvButtonValues.ButtonVariant

/** Compose-immutable snapshot of an `nv.button` node captured during `NvSceneCapture`. */
@Immutable
data class NvButtonSnapshot(
    val label: String,
    val variant: Int = ButtonVariant.PRIMARY,
    val size: Int = ButtonSize.MD,
    val role: Int = ButtonRole.BUTTON,
    val disabled: Boolean = false,
    val loading: Boolean = false,
    val hasTint: Boolean = false,
    val tintRgba: Int = 0,
    val hasExplicitOpacity: Boolean = false,
    val hasExplicitColor: Boolean = false,
    val explicitColorRgba: Int = 0,
    val hasExplicitFontSize: Boolean = false,
    val explicitFontSizeDp: Float = 0f,
    val hasExplicitFontWeight: Boolean = false,
    val explicitFontWeight: Int = 0,
    val hasVisualChildren: Boolean = false,
) : NvComponentSnapshot

/**
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.button`: mounts Material3
 * [Button] (`Primary`/`Destructive`), [FilledTonalButton] (`Secondary`), [OutlinedButton]
 * (`Outline`), or [TextButton] (`Ghost`), resolves single-source `NvButtonPolicy` defaults
 * merged with `nv.visual`/`nv.typography` overrides, shows [CircularProgressIndicator] when
 * loading, and dispatches presses via [NvSurfaceController.press].
 */
@Stable
class NvButtonComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvButtonTables.Button.KEY

    override val watchesTypography: Boolean = true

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
        val row = scene.rowOf(table, nodeIndex)
        if (row < 0) return null

        val hasTint = table.isPresent(row, NvButtonTables.Button.TINT)
        val tintRgba = if (hasTint) table.color(row, NvButtonTables.Button.TINT) else 0

        var hasExplicitOpacity = false
        val visual = scene.findTable(NvTables.Visual.KEY)
        if (visual != null) {
            val vr = scene.rowOf(visual, nodeIndex)
            if (vr >= 0) {
                val rawOp = SceneSemantics.finite(visual.f32(vr, NvTables.Visual.OPACITY), 1f)
                hasExplicitOpacity = rawOp >= 0f && rawOp < 1f
            }
        }

        var hasExplicitColor = false
        var explicitColorRgba = 0
        var hasExplicitFontSize = false
        var explicitFontSizeDp = 0f
        var hasExplicitFontWeight = false
        var explicitFontWeight = 0
        val typo = scene.findTable(NvTables.Typography.KEY)
        if (typo != null) {
            val tr = scene.rowOf(typo, nodeIndex)
            if (tr >= 0) {
                if (NvButtonStyle.hasExplicitTypoColor(typo, tr)) {
                    hasExplicitColor = true
                    explicitColorRgba = typo.color(tr, NvTables.Typography.COLOR)
                }
                if (NvButtonStyle.hasExplicitTypoFontSize(typo, tr)) {
                    hasExplicitFontSize = true
                    explicitFontSizeDp = typo.f32(tr, NvTables.Typography.FONT_SIZE)
                }
                if (NvButtonStyle.hasExplicitTypoFontWeight(typo, tr)) {
                    hasExplicitFontWeight = true
                    explicitFontWeight = typo.u32(tr, NvTables.Typography.FONT_WEIGHT)
                }
            }
        }

        return NvButtonSnapshot(
            label = scene.text(table, row, NvButtonTables.Button.LABEL),
            variant = table.u32(row, NvButtonTables.Button.VARIANT),
            size = table.u32(row, NvButtonTables.Button.SIZE),
            role = table.u32(row, NvButtonTables.Button.ROLE),
            disabled = table.bool(row, NvButtonTables.Button.DISABLED),
            loading = table.bool(row, NvButtonTables.Button.LOADING),
            hasTint = hasTint,
            tintRgba = tintRgba,
            hasExplicitOpacity = hasExplicitOpacity,
            hasExplicitColor = hasExplicitColor,
            explicitColorRgba = explicitColorRgba,
            hasExplicitFontSize = hasExplicitFontSize,
            explicitFontSizeDp = explicitFontSizeDp,
            hasExplicitFontWeight = hasExplicitFontWeight,
            explicitFontWeight = explicitFontWeight,
            hasVisualChildren = NvButtonStyle.hasVisualChildren(scene, nodeIndex),
        )
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        children: @Composable () -> Unit,
    ) {
        Box(modifier)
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
        val snap = snapshot as? NvButtonSnapshot ?: return
        val style = NvButtonStyle.resolve(
            NvButtonStyle(),
            snap.variant,
            snap.size,
            snap.disabled,
            snap.loading,
            node.semantics.disabled,
            snap.hasTint,
            snap.tintRgba,
            node.box.background,
            node.box.borderColor,
            node.box.borderWidth,
            node.box.radius,
            snap.hasExplicitOpacity,
            node.box.opacity,
            snap.hasExplicitColor,
            snap.explicitColorRgba,
            snap.hasExplicitFontSize,
            snap.explicitFontSizeDp,
            snap.hasExplicitFontWeight,
            snap.explicitFontWeight,
        )

        val enabled = visible && !style.effectiveDisabled
        val containerColor = Color(Rgba.toArgb(style.fillRgba))
        val contentColor = Color(Rgba.toArgb(style.fgRgba))
        val shape = RoundedCornerShape(style.radiusDp.dp)
        val border = if (style.borderWidthDp > 0f && Rgba.a(style.borderRgba) > 0) {
            BorderStroke(style.borderWidthDp.dp, Color(Rgba.toArgb(style.borderRgba)))
        } else {
            null
        }
        val vPad = if (node.height > 0f) {
            minOf(style.padYDp, maxOf(0f, (node.height - style.fontSizeDp) * 0.25f))
        } else {
            style.padYDp
        }
        val contentPadding = PaddingValues(horizontal = style.padXDp.dp, vertical = vPad.dp)
        // `NvSurface` already applies explicit `node.box.opacity`; add disabled alpha when no explicit opacity was set.
        val effectiveModifier = if (!snap.hasExplicitOpacity && style.effectiveDisabled) {
            modifier.alpha(style.opacity)
        } else {
            modifier
        }
        val onClick: () -> Unit = {
            if (enabled) {
                controller.press(node.id, node.width * 0.5f, node.height * 0.5f)
            }
        }

        val density = LocalDensity.current
        val fontSizeSp = with(density) { style.fontSizeDp.dp.toSp() }
        val fontWeight = FontWeight(style.fontWeight.coerceIn(1, 1000))
        val content: @Composable RowScope.() -> Unit = {
            when {
                snap.hasVisualChildren -> children()
                snap.loading -> CircularProgressIndicator(
                    modifier = Modifier
                        .size((style.fontSizeDp * 1.15f).dp)
                        .semantics {
                            if (snap.label.isNotEmpty()) contentDescription = snap.label
                        },
                    strokeWidth = 2.dp,
                    color = contentColor,
                )
                else -> Text(
                    text = snap.label,
                    color = contentColor,
                    fontSize = fontSizeSp,
                    fontWeight = fontWeight,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }

        when (NvButtonStyle.clampVariant(snap.variant)) {
            ButtonVariant.SECONDARY -> FilledTonalButton(
                onClick = onClick,
                modifier = effectiveModifier,
                enabled = enabled,
                shape = shape,
                colors = ButtonDefaults.filledTonalButtonColors(
                    containerColor = containerColor,
                    contentColor = contentColor,
                    disabledContainerColor = containerColor,
                    disabledContentColor = contentColor,
                ),
                border = border,
                contentPadding = contentPadding,
                content = content,
            )
            ButtonVariant.OUTLINE -> OutlinedButton(
                onClick = onClick,
                modifier = effectiveModifier,
                enabled = enabled,
                shape = shape,
                colors = ButtonDefaults.outlinedButtonColors(
                    containerColor = containerColor,
                    contentColor = contentColor,
                    disabledContainerColor = containerColor,
                    disabledContentColor = contentColor,
                ),
                border = border,
                contentPadding = contentPadding,
                content = content,
            )
            ButtonVariant.GHOST -> TextButton(
                onClick = onClick,
                modifier = effectiveModifier,
                enabled = enabled,
                shape = shape,
                colors = ButtonDefaults.textButtonColors(
                    containerColor = containerColor,
                    contentColor = contentColor,
                    disabledContainerColor = containerColor,
                    disabledContentColor = contentColor,
                ),
                border = border,
                contentPadding = contentPadding,
                content = content,
            )
            else -> Button(
                onClick = onClick,
                modifier = effectiveModifier,
                enabled = enabled,
                shape = shape,
                colors = ButtonDefaults.buttonColors(
                    containerColor = containerColor,
                    contentColor = contentColor,
                    disabledContainerColor = containerColor,
                    disabledContentColor = contentColor,
                ),
                border = border,
                contentPadding = contentPadding,
                content = content,
            )
        }
    }
}
