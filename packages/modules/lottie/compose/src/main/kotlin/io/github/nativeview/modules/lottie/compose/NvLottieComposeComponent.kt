package io.github.nativeview.modules.lottie.compose

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Modifier
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.modules.lottie.LottiePlayback
import io.github.nativeview.modules.lottie.LottieProps
import io.github.nativeview.modules.lottie.generated.NvLottieTables

@Immutable
data class NvLottieSnapshot(
    val nodeId: Int,
    val props: LottieProps,
    val words: IntArray?,
) : NvComponentSnapshot {
    override val resourceId: Int get() = props.assetId

    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is NvLottieSnapshot) return false
        return nodeId == other.nodeId && props == other.props && words.contentEquals(other.words)
    }

    override fun hashCode(): Int {
        var r = nodeId
        r = 31 * r + props.hashCode()
        r = 31 * r + (words?.contentHashCode() ?: 0)
        return r
    }
}

/**
 * Thin Jetpack Compose scene adapter for `nv.lottie` delegating to [NvLottie].
 */
class NvLottieComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 get() = NvLottieTables.Lottie.KEY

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
        val props = LottieProps.decode(table, row)
        val prevSnap = prev as? NvLottieSnapshot
        val words = if (props.assetId == 0) {
            null
        } else if (prevSnap != null && prevSnap.props.assetId == props.assetId && prevSnap.words != null && reusable(props.assetId)) {
            prevSnap.words
        } else {
            val res = resources.resource(props.assetId)
            if (res != null && res.kind == NvLottieTables.Lottie.ASSET_RESOURCE_KIND) {
                LottiePlayback.decodeWords(res.bytes)
            } else {
                null
            }
        }
        return NvLottieSnapshot(scene.nodeId(nodeIndex), props, words)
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
        val snap = snapshot as? NvLottieSnapshot
        NvLottieContent(
            words = snap?.words,
            props = snap?.props ?: LottieProps.DEFAULTS,
            modifier = modifier,
            visible = visible,
            playbackKey = snap?.nodeId ?: node.id,
            onComplete = {
                controller.sendTableEvent(
                    tableKey = NvLottieTables.Lottie.KEY,
                    eventId = NvLottieTables.Lottie.Event.COMPLETE,
                    nodeId = node.id,
                )
            },
            children = children,
        )
    }
}
