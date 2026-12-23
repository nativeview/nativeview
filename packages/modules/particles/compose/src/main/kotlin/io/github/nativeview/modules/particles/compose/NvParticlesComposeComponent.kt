package io.github.nativeview.modules.particles.compose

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
import io.github.nativeview.modules.particles.ParticlesProps
import io.github.nativeview.modules.particles.generated.NvParticlesTables

@Immutable
data class NvParticlesSnapshot(
    val nodeId: Int,
    val props: ParticlesProps,
) : NvComponentSnapshot

/**
 * Thin Jetpack Compose Scene Adapter realizing `nv.particles` by delegating to standalone
 * [NvParticles].
 */
class NvParticlesComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 get() = NvParticlesTables.Particles.KEY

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
        return NvParticlesSnapshot(scene.nodeId(nodeIndex), ParticlesProps.decode(table, row))
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        children: @Composable () -> Unit,
    ) {
        val snap = snapshot as? NvParticlesSnapshot
        if (snap == null) {
            Box(modifier = modifier) { children() }
            return
        }
        Box(modifier = modifier) {
            children()
            NvParticles(
                props = snap.props,
                modifier = Modifier.matchParentSize(),
                salt = snap.nodeId,
            )
        }
    }
}
