package io.github.nativeview.video.compose

import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.key
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.video.AndroidVideoHost
import io.github.nativeview.video.VideoPlayerContainerView
import io.github.nativeview.video.VideoPlayerSpec
import io.github.nativeview.video.generated.NvVideoTables.VideoPlayer

@Immutable
internal data class VideoPlayerSnapshot(val spec: VideoPlayerSpec) : NvComponentSnapshot

/** Presents the player created by the surface's Direct video client in a Compose scene. */
class NvVideoComposeComponent(private val host: AndroidVideoHost) : NvComposeNativeViewComponent {
    override val tableKey = VideoPlayer.KEY

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot? = VideoPlayerSpec.capture(scene, table, nodeIndex)?.let(::VideoPlayerSnapshot)

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        controller: NvSurfaceController,
        visible: Boolean,
        children: @Composable () -> Unit,
    ) {
        if (visible) Content(node, snapshot, modifier, children)
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        children: @Composable () -> Unit,
    ) {
        val player = snapshot as? VideoPlayerSnapshot ?: return
        Box(modifier) {
            key(host, node.id) {
                AndroidView(
                    modifier = Modifier.matchParentSize(),
                    factory = { VideoPlayerContainerView(it, host) },
                    update = { it.present(player.spec) },
                    onRelease = { it.detachAndCleanup() },
                )
            }
            children()
        }
    }
}
