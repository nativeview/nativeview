package io.github.nativeview.modules.context_menu.compose

import android.view.View
import androidx.compose.foundation.interaction.HoverInteraction
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import io.github.nativeview.android.NvScrubHaptics
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.EventSink
import io.github.nativeview.host.PointerScrub
import io.github.nativeview.host.generated.NvAbi

/**
 * Keeps the finger that opened the menu scrubbing over it. The gesture stays with the trigger, so
 * menu rows and accessories (each in a popup window of its own) register their live
 * [LayoutCoordinates] here and are hit-tested in screen pixels on every sample.
 */
@Stable
internal class MenuScrub(private val view: View) : PointerScrub.Menu {
    class Row(val token: Int) {
        val interactions = MutableInteractionSource()
        var coordinates: LayoutCoordinates? = null
        var enabled = false
        var onClick: () -> Unit = {}
        var hover: HoverInteraction.Enter? = null
    }

    class Accessory(val nodeId: Int, val scene: NvSceneState) {
        var coordinates: LayoutCoordinates? = null
    }

    private val scrub = PointerScrub(this)
    private val rows = ArrayList<Row>()
    private val accessories = ArrayList<Accessory>()
    private var nextToken = 1
    private var highlighted: Row? = null
    private var density = 1f

    fun addRow(): Row = Row(nextToken++).also(rows::add)

    fun remove(row: Row) {
        rows.remove(row)
    }

    fun add(accessory: Accessory) {
        accessories.add(accessory)
    }

    fun remove(accessory: Accessory) {
        accessories.remove(accessory)
    }

    fun begin(sink: EventSink, change: PointerInputChange, screen: Offset, density: Float) {
        this.density = density
        val type = when (change.type) {
            PointerType.Mouse -> NvAbi.POINTER_TYPE_MOUSE
            PointerType.Stylus, PointerType.Eraser -> NvAbi.POINTER_TYPE_PEN
            else -> NvAbi.POINTER_TYPE_TOUCH
        }
        scrub.begin(sink, change.id.value.toInt(), type, us(change), screen.x / density, screen.y / density)
    }

    fun move(change: PointerInputChange, screen: Offset) =
        scrub.move(us(change), screen.x / density, screen.y / density)

    fun up(change: PointerInputChange, screen: Offset) = scrub.up(us(change), screen.x / density, screen.y / density)

    fun secondPointer(change: PointerInputChange) = scrub.secondPointer(change.id.value.toInt(), us(change))

    fun cancel() = scrub.cancel()

    private fun us(change: PointerInputChange): Long = change.uptimeMillis * 1000L

    override fun hitTest(x: Float, y: Float, out: PointerScrub.Target) {
        val screen = Offset(x * density, y * density)
        for (i in accessories.indices.reversed()) {
            val a = accessories[i]
            val local = a.coordinates.localOf(screen) ?: continue
            val node = pressableAt(a.scene, a.nodeId, local.x / density, local.y / density, root = true)
            if (node != 0) {
                out.nodeId = node
                return
            }
        }
        for (i in rows.indices) {
            val r = rows[i]
            if (r.enabled && r.coordinates.localOf(screen) != null) {
                out.row = r.token
                return
            }
        }
    }

    /** [screen] in these coordinates, or `null` when it is outside of them. */
    private fun LayoutCoordinates?.localOf(screen: Offset): Offset? {
        if (this == null || !isAttached) return null
        val p = screenToLocal(screen)
        return p.takeIf { it.x >= 0f && it.y >= 0f && it.x < size.width && it.y < size.height }
    }

    /** The deepest enabled pressable node at ([x], [y]) dp in [id]'s parent space, topmost first. */
    private fun pressableAt(scene: NvSceneState, id: Int, x: Float, y: Float, root: Boolean = false): Int {
        val node = scene[id] ?: return 0
        if (!node.box.visible || node.ownDisabled || node.pointerEventsNone) return 0
        val lx = if (root) x else x - node.x
        val ly = if (root) y else y - node.y
        for (i in node.children.indices.reversed()) {
            val hit = pressableAt(scene, node.children[i], lx + node.scrollOffset.x, ly + node.scrollOffset.y)
            if (hit != 0) return hit
        }
        return if (node.pressable && lx >= 0f && ly >= 0f && lx < node.width && ly < node.height) id else 0
    }

    override fun highlightRow(row: Int) {
        highlighted?.run { hover?.let { interactions.tryEmit(HoverInteraction.Exit(it)) }; hover = null }
        highlighted = rows.firstOrNull { it.token == row }?.apply {
            hover = HoverInteraction.Enter().also(interactions::tryEmit)
        }
    }

    override fun activateRow(row: Int) {
        rows.firstOrNull { it.token == row }?.onClick?.invoke()
    }

    override fun selectionHaptic() {
        NvScrubHaptics.selection(view)
    }

    override fun impactHaptic() {
        NvScrubHaptics.impact(view)
    }
}

internal val LocalMenuScrub = staticCompositionLocalOf<MenuScrub?> { null }

/** The interactions and geometry that make a menu row a scrub target, highlighted like a hovered one. */
internal class ScrubRow(val interactions: MutableInteractionSource, val modifier: Modifier)

@Composable
internal fun rememberScrubRow(enabled: Boolean, onClick: () -> Unit): ScrubRow {
    val scrub = LocalMenuScrub.current
    val latestClick = rememberUpdatedState(onClick)
    val row = remember(scrub) { scrub?.addRow() ?: MenuScrub.Row(0) }
    row.enabled = enabled
    row.onClick = { latestClick.value() }
    DisposableEffect(scrub, row) { onDispose { scrub?.remove(row) } }
    return remember(row) { ScrubRow(row.interactions, Modifier.onGloballyPositioned { row.coordinates = it }) }
}

/** Makes the accessory painted under the returned modifier a scrub target. */
@Composable
internal fun rememberScrubAccessory(nodeId: Int, interactive: Boolean, controller: NvSurfaceController): Modifier {
    val scrub = LocalMenuScrub.current
    if (scrub == null || !interactive) return Modifier
    val accessory = remember(scrub, nodeId, controller) { MenuScrub.Accessory(nodeId, controller.scene) }
    DisposableEffect(accessory) {
        scrub.add(accessory)
        onDispose { scrub.remove(accessory) }
    }
    return remember(accessory) { Modifier.onGloballyPositioned { accessory.coordinates = it } }
}
