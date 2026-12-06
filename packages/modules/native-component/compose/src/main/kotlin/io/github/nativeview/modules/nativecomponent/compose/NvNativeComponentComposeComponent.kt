package io.github.nativeview.modules.nativecomponent.compose

import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.viewinterop.AndroidView
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.modules.nativecomponent.NvNativeComponentFactory
import io.github.nativeview.modules.nativecomponent.NvNativeComponentRegistry
import io.github.nativeview.modules.nativecomponent.NvNativeComponentSupport
import io.github.nativeview.modules.nativecomponent.generated.NvNativeComponentTables.NativeComponent

/** Compose-immutable snapshot of an `nv.native_component` node: component name and props bytes. */
@Immutable
class NvNativeComponentSnapshot(
    val name: String,
    /** `NvBinValue` map bytes (empty when absent, of another kind, or over the props cap). */
    val props: ByteArray,
    override val resourceId: Int,
) : NvComponentSnapshot {
    override fun equals(other: Any?): Boolean =
        other is NvNativeComponentSnapshot && other.name == name && other.resourceId == resourceId && other.props.contentEquals(props)

    override fun hashCode(): Int = (name.hashCode() * 31 + resourceId) * 31 + props.contentHashCode()
}

/**
 * Jetpack Compose `nv.native_component` leaf: hosts the Android `View` the node's component name
 * resolves to in [NvNativeComponentRegistry] (the same factories as the Android Views leaf) through
 * [AndroidView]. Props changes call [NvNativeComponentFactory.update], a name change recreates the
 * view, events reach the runtime as non-bubbling custom named events with payload, and
 * unregistered (or oversized) names show the shared placeholder with one diagnostic per name.
 */
@Stable
class NvNativeComponentComposeComponent(
    private val factories: NvNativeComponentRegistry = NvNativeComponentRegistry.shared(),
) : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NativeComponent.KEY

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
        val name = scene.text(table, row, NativeComponent.COMPONENT)
        val id = table.u32(row, NativeComponent.PROPS)
        val props = if (prev is NvNativeComponentSnapshot && prev.resourceId == id && reusable(id)) {
            prev.props
        } else {
            resources.resource(id)?.let { NvNativeComponentSupport.props(it.kind, it.bytes) } ?: ByteArray(0)
        }
        return NvNativeComponentSnapshot(name, props, id)
    }

    @Composable
    override fun Content(node: NvNode, snapshot: NvComponentSnapshot, modifier: Modifier, children: @Composable () -> Unit) {
        Box(modifier) { children() }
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
        val snap = snapshot as? NvNativeComponentSnapshot ?: return
        Box(modifier) {
            key(snap.name) { NativeView(node.id, snap, controller, Modifier.matchParentSize()) }
            children()
        }
    }

    @Composable
    private fun NativeView(nodeId: Int, snap: NvNativeComponentSnapshot, host: NvSurfaceController, modifier: Modifier) {
        val factory = remember(snap.name) { factories.find(snap.name) }
        if (factory == null) {
            val density = LocalDensity.current.density
            SideEffect { NvNativeComponentSupport.warnOnce(snap.name) }
            AndroidView(
                factory = { ctx -> NvNativeComponentSupport.create(ctx, NvNativeComponentSupport.label(snap.name), density) },
                modifier = modifier,
            )
            return
        }
        val bound = remember { Bound(nodeId) }
        bound.host = host
        AndroidView(
            factory = { ctx ->
                bound.props = snap.props
                factory.create(ctx, snap.props, bound)
            },
            modifier = modifier,
            update = { view ->
                if (!bound.props.contentEquals(snap.props)) {
                    bound.props = snap.props
                    bound.updating = true
                    try {
                        factory.update(view, snap.props)
                    } finally {
                        bound.updating = false
                    }
                }
            },
            onRelease = { view ->
                bound.live = false
                factory.release(view)
            },
        )
    }

    /** One live factory view: its last applied props and its [NvNativeComponentFactory.Emitter]. */
    private class Bound(private val nodeId: Int) : NvNativeComponentFactory.Emitter {
        var host: NvSurfaceController? = null
        var props: ByteArray = ByteArray(0)
        var live = true
        var updating = false

        override fun emit(name: String?, data: ByteArray?): Boolean {
            val h = host
            if (!live || updating || h == null || name.isNullOrEmpty()) return false
            return h.dispatchCustom(name, data, nodeId, NvAbi.EVENT_FLAG_NO_BUBBLE) == NvRuntimeAbi.STATUS_OK
        }
    }
}
