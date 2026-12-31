package io.github.nativeview.modules.button.compose

import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.modules.button.generated.NvButtonTables
import io.github.nativeview.modules.button.generated.NvButtonValues.ButtonRole

/** Compose-immutable snapshot of an `nv.pressable` node captured during `NvSceneCapture`. */
@Immutable
data class NvPressableSnapshot(
    val role: Int = ButtonRole.BUTTON,
    val disabled: Boolean = false,
    val loading: Boolean = false,
) : NvComponentSnapshot

/**
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.pressable`: delegates full
 * `nvBox` chrome (`backgroundFill`, `clipPath`, `continuousCorners`, `clipsOverflow`), ARIA
 * semantics, and `nvClickable` (`visible && !pointerEventsNone && pressable`) to `NvSurface`
 * (`ownsBoxAndClick = false`), layering default `Role.Button` only when `node.semantics.role` is
 * unset plus `Pressable.disabled || loading` semantics.
 */
@Stable
class NvPressableComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvButtonTables.Pressable.KEY

    override val ownsBoxAndClick: Boolean = false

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
        return NvPressableSnapshot(
            role = table.u32(row, NvButtonTables.Pressable.ROLE),
            disabled = table.bool(row, NvButtonTables.Pressable.DISABLED),
            loading = table.bool(row, NvButtonTables.Pressable.LOADING),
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
        val snap = snapshot as? NvPressableSnapshot ?: return
        val blocked = snap.disabled || snap.loading || node.semantics.disabled
        val needsDefaultRole = node.semantics.role == null && !node.pressable
        val pressMod = if (needsDefaultRole || blocked || snap.loading) {
            modifier.semantics {
                if (needsDefaultRole) role = Role.Button
                if (blocked) disabled()
                if (snap.loading) stateDescription = "Loading"
            }
        } else {
            modifier
        }
        Box(pressMod) { children() }
    }
}
