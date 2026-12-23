package io.github.nativeview.modules.glass.compose

import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Modifier
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.glass.GlassProps
import io.github.nativeview.modules.glass.generated.NvGlassTables

/** Compose-immutable snapshot of an `nv.glass` node captured during `NvSceneCapture`. */
@Immutable
data class NvGlassSnapshot(
    val props: GlassProps,
) : NvComponentSnapshot

/**
 * Thin Jetpack Compose Scene Adapter for `nv.glass`: captures [GlassProps] from the scene table
 * and delegates rendering directly to standalone [NvGlass].
 */
class NvGlassComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 get() = NvGlassTables.Glass.KEY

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
        val visualTable = scene.findTable(NvTables.Visual.KEY)
        val visualRow = if (visualTable != null) scene.rowOf(visualTable, nodeIndex) else -1
        return NvGlassSnapshot(GlassProps.decode(table, row, visualTable, visualRow))
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        children: @Composable () -> Unit,
    ) {
        val snap = snapshot as? NvGlassSnapshot
        if (snap == null) {
            Box(modifier = modifier) { children() }
            return
        }
        NvGlass(props = snap.props, modifier = modifier) {
            children()
        }
    }
}
